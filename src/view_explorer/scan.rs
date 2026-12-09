use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::atomic::Ordering;

use crate::neko_dir;
use crate::fs::dir;
use crate::fs::mount::list_local_drives;
use super::*;

fn thumbnail_local_limit(
    max_configured: usize,
    cores: usize,
    since_input: std::time::Duration,
    since_folder_open: std::time::Duration,
) -> usize {
    let max_local = max_configured.min(cores).max(1);
    let input_cap = if since_input < std::time::Duration::from_secs(1) { max_local.min(2) } else { max_local };
    // フォルダを開いた直後は表示中デコード（可視セルの直接request）とバックグラウンド
    // 先読みが競合しやすいので、開いてからしばらくは先読み側の並列度を絞る。
    let warmup_cap = if since_folder_open < std::time::Duration::from_millis(300) {
        1
    } else if since_folder_open < std::time::Duration::from_millis(900) {
        max_local.min(2)
    } else {
        max_local
    };
    input_cap.min(warmup_cap)
}

fn take_allowed_thumbnail(
    queue: &mut std::collections::VecDeque<PathBuf>,
    queued: &HashSet<PathBuf>,
    missing: &HashSet<PathBuf>,
    only_missing: bool,
    allow_local: bool,
    allow_network: bool,
) -> Option<PathBuf> {
    let pos = queue.iter().position(|path| {
        if !queued.contains(path) { return false; }
        if only_missing && !missing.contains(path) { return false; }
        if crate::fs::dir::is_gvfs_path(path) { allow_network } else { allow_local }
    })?;
    queue.remove(pos)
}

/// 並び替え前のインデックス → 同じパスの並び替え後のインデックス（消えたパスは含まない）
pub(super) fn index_remap(before: &[PathBuf], after: &[PathBuf]) -> HashMap<usize, usize> {
    let new_index: HashMap<&PathBuf, usize> = after.iter().enumerate().map(|(i, p)| (p, i)).collect();
    before.iter().enumerate().filter_map(|(i, p)| Some((i, *new_index.get(p)?))).collect()
}

/// 下段フィルタの「重複」「サムネ類似」を通るか。ONのものどれかに当てはまれば通す（OR）。
/// どちらもOFFなら絞り込まない。文字列・評価のフィルタとは別にANDで重ねる。
/// `has_duplicate`・`has_similar` は、対応するフィルタがONのときだけ意味を持つ。
pub(super) fn marker_filter_passes(dup_on: bool, sim_on: bool, has_duplicate: bool, has_similar: bool) -> bool {
    if !dup_on && !sim_on {
        return true;
    }
    (dup_on && has_duplicate) || (sim_on && has_similar)
}

/// 重複ソート（リスト見出し「重複」のクリック）の段。大きいほど先頭に寄る。
/// 重複と類似の両方が付いたもの(3) > 重複のみ(2) > 類似（サムネ類似の「？」）のみ(1) > どちらも無い(0)。
pub(super) fn dup_sort_tier(has_duplicate: bool, has_similar: bool) -> u8 {
    match (has_duplicate, has_similar) {
        (true, true) => 3,
        (true, false) => 2,
        (false, true) => 1,
        (false, false) => 0,
    }
}

/// `sort_archives` が比較用に集めた1件ぶんの値
struct SortEntry {
    path: PathBuf,
    /// お気に入り登録済み（並びの先頭に固定する）
    fav: bool,
    /// 類似ファイル一覧の入口のファイル（何よりも先頭に固定する）
    pinned: bool,
    /// 重複ソートON時の段（`dup_sort_tier`。大きいものを先頭へ。OFFのときは全員0で従来の並び）
    dup_tier: u8,
    mtime: Option<std::time::SystemTime>,
    size: u64,
    rating_half: u8,
    visit_count: u32,
    /// ページ数（ビューアーを開いて記録された値。未取得・記録が古い場合は0）
    page_count: u32,
    /// 公開評価×100（記録が無い・古い・評価なしは0）
    source_rating: u32,
}

impl SortEntry {
    fn row(&self) -> crate::explorer_sort::SortRow<'_> {
        crate::explorer_sort::SortRow {
            name: self.path.file_name().and_then(|n| n.to_str()).unwrap_or(""),
            mtime: self.mtime,
            size: self.size,
            rating_half: self.rating_half,
            visit_count: self.visit_count,
            page_count: self.page_count,
            source_rating: self.source_rating,
        }
    }
}

impl NekoviewApp {
    /// 指定ディレクトリへ遷移する。
    /// お気に入りタブ表示中ならそれを解除し、現在地・監視先を更新してスキャンを開始する。
    pub(super) fn navigate_to(&mut self, path: PathBuf, source: DirectoryNavigationSource) {
        // 実ディレクトリへの移動は仮想ノード経由の表示を終わらせる（実表示に戻る）
        self.viewing_virtual_node = None;
        self.virtual_link_broken = false;
        self.real_dir_stash.clear();
        self.begin_dir_view(path.clone());
        match source {
            DirectoryNavigationSource::Tree => {
                // ツリーで選べるノードは既に可視なので、追従・アラインさせない。
                // 直前の別操作から残った要求も、後のフレームで発火しないよう破棄する。
                self.tree_autofocus = None;
                self.tree_autofocus_pending = None;
                self.tree_autofocus_scroll_pending = false;
            }
            DirectoryNavigationSource::ItemPane | DirectoryNavigationSource::System => {
                self.start_tree_autofocus(path);
            }
        }
        self.persist_state();
    }

    /// 中央グリッドを path の実ディレクトリ表示に切り替えてスキャンを始める
    /// （navigate_to と仮想ノード選択の共通部分。ツリー追従や永続化は呼び出し側が行う）。
    pub(super) fn begin_dir_view(&mut self, path: PathBuf) {
        self.deactivate_tag_main_edit();
        self.viewing_favorites = None;
        self.current_dir = path.clone();
        self.viewing_dir = Some(path);
        // サマリーはスキャン完了時（poll_scan）にスキャン結果から起動する
        self.cd_summary = None;
        self.cd_summary_rx = None;
        self.start_scan();
    }

    /// ディレクトリツリー側を現在地まで自動展開させる。root(tree_root) から target までの
    /// path component 列を計算し、1階層ずつ逐次展開する TreeAutoFocus 状態をセットする。
    /// target が tree_root 配下でない場合（別ドライブ切替直後の競合等）は何もしない。
    pub(super) fn start_tree_autofocus(&mut self, target: PathBuf) {
        self.tree_autofocus_pending = None;
        self.tree_autofocus_notify_abort = false;
        let Some(remaining) = tree_autofocus_components(&self.tree_root, &target) else {
            // target が tree_root 配下でない（別ドライブ切替直後の競合等）→ 何もしない
            self.tree_autofocus = None;
            return;
        };
        if remaining.is_empty() {
            // target 自体が tree_root（ルート直下を見ている）
            self.tree_cursor = Some(target);
            self.tree_autofocus = None;
            self.tree_autofocus_scroll_pending = true;
            return;
        }
        self.tree_autofocus = Some(TreeAutoFocus {
            target,
            remaining,
            current: self.tree_root.clone(),
        });
    }

    /// フレームごとにツリー自動追従を1階層分だけ進める。
    /// 兄弟ディレクトリの中身には踏み込まず、常に一本道の経路だけを辿る。
    pub(super) fn poll_tree_autofocus(&mut self) {
        // 自動追従専用レーンのロード結果を受信する
        if let Some(pending) = &self.tree_autofocus_pending {
            match pending.rx.try_recv() {
                Ok(subdirs) => {
                    self.insert_tree_children(pending.path.clone(), subdirs);
                    self.tree_autofocus_pending = None;
                }
                Err(_) => return, // まだロード中
            }
        }

        // tree_children に既にキャッシュ済みの階層は非同期を挟まず同一フレーム内で
        // 連鎖処理する（イベント駆動の repaint に頼らず一気に進める。ロードが要る
        // 階層に当たった時だけ抜けて次フレームへ持ち越す）。
        loop {
            let Some(af) = self.tree_autofocus.as_ref() else { return };

            let Some(component) = af.remaining.front().cloned() else {
                // 全階層展開完了 → カーソルを合わせて終了
                let target = af.target.clone();
                self.tree_cursor = Some(target);
                self.tree_autofocus = None;
                self.tree_autofocus_scroll_pending = true;
                return;
            };

            let current = af.current.clone();
            let found = match self.tree_children.get(&current) {
                Some(children) => {
                    // direct child directory の中から component 名と一致するものだけを探す
                    // （兄弟ディレクトリの内部へは踏み込まない）
                    children.iter().find(|c| c.file_name() == Some(component.as_os_str())).cloned()
                }
                None => {
                    // 未ロードならこの階層だけロードして次フレームへ持ち越す
                    self.tree_autofocus_pending = Some(TreeScanPending {
                        path: current.clone(),
                        rx: dir::spawn_scan_subdirs(current, {
                            let c = self.egui_ctx.clone();
                            move || c.request_repaint()
                        }),
                    });
                    return;
                }
            };

            match found {
                Some(child) => {
                    self.tree_expanded.insert(current);
                    let af = self.tree_autofocus.as_mut().expect("checked above");
                    af.remaining.pop_front();
                    af.current = child;
                }
                None => {
                    // 対象パスがツリー上に存在しない（隠しディレクトリ等）→ ここまでで打ち切り
                    self.tree_autofocus = None;
                    // 仮想タブの「実ツリーと同期」から始めた追従だけ、打ち切りをトーストで知らせる
                    if std::mem::take(&mut self.tree_autofocus_notify_abort) {
                        self.set_toast(i18n::t().virtual_tree_path_not_found());
                    }
                    return;
                }
            }
        }
    }

    /// 指定ドライブへ切り替える（ドライブ一覧のクリック・キーボードEnter共通処理）。
    /// ツリーのルート自体をそのドライブへ差し替え、展開状態をリセットする。
    pub(super) fn navigate_to_drive(&mut self, path: PathBuf) {
        self.deactivate_tag_main_edit();
        self.viewing_virtual_node = None;
        self.virtual_link_broken = false;
        self.real_dir_stash.clear();
        self.current_dir = path.clone();
        self.start_scan();
        self.reset_tree_root(path);
        self.viewing_dir = None;
        self.cd_summary = None;
        self.cd_summary_rx = None;
        self.persist_state();
    }

    /// 実ツリーのルートを差し替える（展開・子フォルダ・カーソル・追従は捨て、新しいルート直下を読み直す）。
    /// 表示中のフォルダ（`current_dir` / `viewing_dir`）には触れない。ドライブ切替と、
    /// 仮想タブの「実ツリーと同期」（表示はそのままツリーだけ別ドライブへ移す）の共通部分。
    pub(super) fn reset_tree_root(&mut self, path: PathBuf) {
        self.tree_root = path.clone();
        self.tree_expanded.clear();
        self.tree_children.clear();
        self.clear_tree_mtimes();
        self.tree_cursor = None;
        self.tree_autofocus = None;
        self.tree_autofocus_pending = None;
        self.tree_scan_pending = Some(TreeScanPending {
            path: path.clone(),
            rx: dir::spawn_scan_subdirs(path, {
                let c = self.egui_ctx.clone();
                move || c.request_repaint()
            }),
        });
    }

    /// リロードボタンから呼ばれる。ドライブ一覧・現在CD位置・ツリーを再スキャンする。
    pub(super) fn reload_current(&mut self) {
        // 類似ファイル一覧の間は、一覧を閉じずに集め直す。
        if self.viewing_similar.is_some() {
            self.refresh_similar_view();
            return;
        }
        // お気に入り一覧表示中は実ディレクトリの概念が無く、start_scan()を呼ぶと
        // enter_favorite_view が差し替えた self.archives を実フォルダの中身で
        // 上書きしてしまう（exit_favorite_view相当が意図せず起きる）ため、実フォルダの
        // 再スキャン・退避移動は行わない。代わりに同じ選択で一覧を組み直し、
        // 後からマウントされた領域の項目が thumb_failed（赤×）のまま残らないようにする。
        let favorites_selection = self.viewing_favorites;

        // ドライブ一覧の再取得（同期・軽量なローカル列挙のみ、ネットワークI/Oは行わない）。
        // GVFS切断（電源off等）は gvfsd がマウントエントリを即座に消さないため、
        // readdir だけでは検知できない。到達可否はバックグラウンドで別途確認し、
        // 不通と判明した時点で network_unreachable_mounts に記録される。
        // 既に不通判定済みのマウントは、復活が確認できるまで一覧に出さない
        // （出してしまうと次のリロードごとに表示→非表示を繰り返すため）。
        //
        // gvfs のマウント一覧はバックグラウンドで取り直し（トップレベルの readdir も FUSE 経由で
        // 止まりうるため）、届くまでは直前に取得済みの gvfs_mount_entries を使い回す。
        let mut drives = list_local_drives();
        self.start_gvfs_list();
        drives.extend(
            self.gvfs_mount_entries
                .iter()
                .filter(|m| !self.network_unreachable_mounts.contains(&m.path))
                .cloned(),
        );
        self.drives = drives;
        let home = self.drives.first().map(|d| d.path.clone());

        if let Some(selection) = favorites_selection {
            self.enter_favorite_view(selection);
            self.reload_tree();
            return;
        }

        // ツリールート自体が消えたマウント配下だった場合、安全にホームドライブへ退避する。
        // ネットワークマウント配下は同期 exists() を使わず、バックグラウンドで確認済みの
        // 到達可否（network_unreachable_mounts）を参照する
        // （不通の GVFS マウント配下で exists() を呼ぶと CIFS タイムアウトまで
        // メインスレッドがブロックされ、リロード操作でUIごと固まってしまうため）。
        if !self.path_reachable(&self.tree_root.clone()) {
            if let Some(home) = home {
                self.navigate_to_drive(home);
            }
            return;
        }

        // ツリールートは無事だが、CD位置だけが消えたマウント配下だった場合はホームへ移動する。
        if let Some(viewing) = self.viewing_dir.clone() {
            if !self.path_reachable(&viewing) {
                if let Some(home) = home {
                    self.navigate_to(home, DirectoryNavigationSource::System);
                }
                return;
            }
        }

        // 仮想ノード経由の表示中は、DBから読み直して同じノードを開き直す
        // （`/` やリンク切れの表示中に current_dir を実スキャンしてしまわないため）。
        self.reload_virtual_or_scan();

        self.reload_tree();
    }

    /// ツリー: ルート + 展開済み全ノードをスレッド1本でまとめて再取得する。
    /// 個別ノードの遅延展開（tree_scan_pending）が進行中でも衝突はしない
    /// （どちらが後から書き込んでも tree_children の内容は同じソースから来るため実害なし）。
    fn reload_tree(&mut self) {
        self.clear_tree_mtimes();
        let mut targets: Vec<PathBuf> = vec![self.tree_root.clone()];
        targets.extend(self.tree_expanded.iter().cloned());
        self.tree_reload_pending = Some(TreeReloadPending {
            rx: dir::spawn_scan_subdirs_many(targets, {
                let c = self.egui_ctx.clone();
                move || c.request_repaint()
            }),
        });
    }

    /// path の到達可否を判定する。ネットワークマウント配下は同期I/Oを行わず、
    /// バックグラウンドで確認済みの network_unreachable_mounts を参照する
    /// （未確認の場合は楽観的に到達可能とみなす）。それ以外は通常の exists()。
    pub(super) fn path_reachable(&self, path: &std::path::Path) -> bool {
        match self.network_mount_root_cached(path) {
            Some(root) => !self.network_unreachable_mounts.contains(&root),
            None => path.exists(),
        }
    }

    /// バックグラウンドスキャンを起動する（UIをブロックしない）
    pub(super) fn start_scan(&mut self) {
        // フォルダを開き直すたびに、ページ数・詳細有無の記録を読み直す。
        self.archive_info.clear();
        // タグ検索タブの中央は走査結果で埋める。実フォルダの読み込みで上書きしない
        // （タブを出るときは、折りたたんだ後に改めて呼ばれる）。
        if self.folder_pane_tab == FolderPaneTab::TagSearch {
            return;
        }
        // 実フォルダを読み込み直すなら、類似ファイル一覧は閉じる扱い（archives が置き換わるため）。
        self.close_similar_view_state();
        self.return_anchor = None;
        self.on_marker_dir_scan();
        self.thumb_session.fetch_add(1, Ordering::AcqRel);
        // ネットワークマウント配下ではサブフォルダの更新日時を取らない（日付ソートでは末尾になる）
        let with_mtimes = self.network_mount_root_cached(&self.current_dir).is_none();
        let rx = dir::spawn_scan(self.current_dir.clone(), with_mtimes, {
            let c = self.egui_ctx.clone();
            move || c.request_repaint()
        });
        self.scan_state = ScanState::Loading {
            dir: self.current_dir.clone(),
            rx,
            started_at: std::time::Instant::now(),
        };
        self.clear_dir_listing();
        // リンク切れ表示中のマウント配下へ入る場合は到達可否を再確認する（回復検知の入口）
        if let Some(root) = self.network_unreachable_mounts.iter()
            .find(|r| self.current_dir.starts_with(r))
            .cloned()
        {
            self.spawn_mount_check_if_needed(root);
        }
        // DBは既存の場合のみ開く。新規作成は対象ファイルの存在が確定してから
        // （poll_scan）行い、通過しただけのフォルダに空DBを作らない。
        self.cache_neko_dir = neko_dir::neko_dir_for(&self.current_dir, &self.config);
        self.cache_db = self.cache_neko_dir.as_deref()
            .and_then(|p| neko_dir::open_cache_db_if_exists(p, &self.current_dir));
        self.refresh_thumbnail_generation_state();
        self.reset_thumbs_and_selection();
    }

    /// 実ディレクトリの一覧（フォルダ・ファイル）を空にする。start_scan と show_empty_listing の共通部分。
    pub(super) fn clear_dir_listing(&mut self) {
        self.subdirs.clear();
        self.subdir_mtimes.clear();
        self.archives.clear();
        self.filtered_indices.clear();
        self.raw_image_files.clear();
        self.invalid_archives.clear();
        // PWD再入場は明示的な再試行契機なので、同一滞在中の失敗抑制を解除する。
        self.thumb_failed.clear();
    }

    /// サムネイル生成状態・選択・スクロール位置を初期化する。start_scan と show_empty_listing の共通部分。
    fn reset_thumbs_and_selection(&mut self) {
        self.thumbnails.clear();
        self.thumb_stale_textures.clear();
        self.thumb_display_requested.clear();
        self.thumb_pending.clear();
        self.thumb_queue.clear();
        self.thumb_priority_queue.clear();
        self.thumb_queued.clear();
        self.thumb_missing_queued.clear();
        self.thumb_priority_queued.clear();
        self.pending_loads.lock().unwrap().clear();
        self.selected_archive_index = None;
        self.multi_selected.clear();
        self.select_anchor = None;
        self.explorer_scroll_offset = 0.0;
    }

    /// 実ファイルの一覧を持たない表示（仮想ルート `/`、リンク切れノード）に切り替える。
    /// 実スキャンとサムネ生成を止め、一覧を空にする（お気に入り横断表示の入室と同じ考え方）。
    pub(super) fn show_empty_listing(&mut self) {
        self.thumb_session.fetch_add(1, Ordering::AcqRel);
        self.scan_state = ScanState::Done;
        self.viewing_favorites = None;
        self.close_similar_view_state();
        self.viewing_dir = None;
        self.cd_summary = None;
        self.cd_summary_rx = None;
        self.clear_dir_listing();
        self.cache_db = None;
        self.cache_neko_dir = None;
        self.refresh_thumbnail_generation_state();
        self.reset_thumbs_and_selection();
        self.grid_cursor = None;
        self.selected_archive_meta = None;
        if let Some(first) = self.grid_entries().first().cloned() {
            self.set_grid_cursor(first);
        }
    }

    /// フレームごとにスキャン結果をポーリングして反映する
    /// 実ディレクトリのスキャン結果を受け取る表示か（`poll_scan` が結果を処理する条件）。
    /// 検索・お気に入り・タグ検索・類似の横断表示や、それらのタブでは受け取らない（結果は届いたまま保留される）。
    pub(super) fn scan_result_is_polled(&self) -> bool {
        self.folder_pane_tab.shows_real_dir()
            && self.viewing_favorites.is_none()
            && self.viewing_search.is_none()
            && self.viewing_similar.is_none()
    }

    /// 中央に「読み込み中...」を出すか。受け取らない表示（検索タブなど）では、スキャンが保留のまま
    /// 「読み込み中」に見えてしまうので出さない。短いアクセスのチラツキ防止に、0.5秒経ってから出す。
    pub(super) fn scan_loading_visible(&self) -> bool {
        self.scan_result_is_polled()
            && matches!(&self.scan_state, ScanState::Loading { started_at, .. } if started_at.elapsed().as_secs_f32() > 0.5)
    }

    pub(super) fn poll_scan(&mut self) {
        // お気に入り/検索結果の横断表示中はarchives/subdirsを差し替えているため、
        // 入室時に開始していた実ディレクトリの背後スキャン結果が遅れて届くと
        // 無条件の上書きで表示が壊れる（検索完了直後にサブフォルダが復活する等）。
        // 表示を抜けるとき（exit_favorite_view/exit_search_view、switch_folder_tab経由で
        // 必ず呼ばれる）に改めてstart_scan()されるため、ここでは単に無視すればよい。
        // folder_pane_tab とOptionフラグの二重チェック（タブ状態を唯一の一次判定にしつつ、
        // フラグの取りこぼしがあっても安全側に倒す）。
        if !self.scan_result_is_polled() {
            return;
        }
        let result = match self.scan_state {
            ScanState::Loading { ref dir, ref rx, .. } => {
                // 移動先が変わっていたら古い結果を捨てる
                if *dir != self.current_dir {
                    self.scan_state = ScanState::Idle;
                    return;
                }
                rx.try_recv().ok()
            }
            _ => return,
        };

        if let Some(dir::DirScan { subdirs, archives, raw_images, subdir_mtimes }) = result {
            // 「フォルダ本アクセス」判定用（archives/raw_imagesは以降で消費されるため先に控える）。
            let folder_book_access_eligible = archives.is_empty() && !raw_images.is_empty();
            let existing_filenames: Vec<String> = archives.iter().chain(raw_images.iter())
                .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
                .collect();
            // 対象ファイルが存在するフォルダに限りDBを新規作成する
            if self.cache_db.is_none() && !(archives.is_empty() && raw_images.is_empty()) {
                self.cache_db = self.cache_neko_dir.as_deref()
                    .and_then(|p| neko_dir::open_cache_db(p, &self.current_dir));
            }
            self.refresh_thumbnail_generation_state();
            // 仮想ノード経由の表示ではフォルダカードは仮想ツリーが正（実サブフォルダは出さない）
            // 仮想ノード経由の表示では実サブフォルダは出さないので、更新日時も持たない
            let show_real_subdirs = self.viewing_virtual_node.is_none();
            self.subdirs = if show_real_subdirs { subdirs } else { Vec::new() };
            self.subdir_mtimes = if show_real_subdirs { subdir_mtimes } else { HashMap::new() };
            self.archives = archives.into_iter()
                .filter(|p| {
                    let filename = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    self.cache_db.as_ref()
                        .map_or(true, |db| !neko_dir::is_invalid_and_current(db, filename, p))
                })
                .collect();
            for img in raw_images {
                self.raw_image_files.insert(img.clone());
                self.archives.push(img);
            }
            // archives の顔ぶれが変わったので、カード情報帯のメタデータキャッシュを捨てる
            // （消失・更新・別フォルダ移動の反映）。可視カードぶんは描画時に再充填される。
            self.archive_meta_cache.clear();
            self.archive_rating_cache.clear();
            if let Some(db) = self.spread_db.clone() {
                // 見開き・ソート・お気に入り・評価・しおりは、フォルダから消えた行をGCしない。
                // ファイルが移動・リネームされても旧v1行は遅延移行の橋渡しとして残し、ID化済みの
                // データは新しいパスへ追従する（フォルダから消えたこと＝不要、とは限らない）。
                // 前回の訪問で表示領域に入った移動マーカーは、開き直した今、役目を終えて消える。
                crate::duplicate_marker::purge_seen_moved(&db, &self.current_dir);
                self.reload_dir_state_maps();
                // 評価帯・フィルタ用に、このフォルダの評価・訪問を一括ロード（不在は None＝NEW）
                let ratings: std::collections::HashMap<String, crate::spread_state::ArchiveRating> =
                    crate::spread_state::list_dir_archive_ratings(&db, &self.current_dir)
                        .into_iter()
                        .collect();
                for p in &self.archives {
                    let rating = p.file_name()
                        .and_then(|n| n.to_str())
                        .and_then(|n| ratings.get(n).copied());
                    self.archive_rating_cache.insert(p.clone(), rating);
                }
            } else {
                self.spread_states.clear();
                self.archive_sort_states.clear();
                self.favorite_states.clear();
                self.dir_markers.clear();
            }
            self.saved_archive_settings = self.spread_db.as_ref()
                .map(|db| crate::spread_state::saved_settings_for_paths(db, &self.archives))
                .unwrap_or_default();
            if let Some(db) = &self.cache_db {
                let _ = neko_dir::sync_thumbnail_records(
                    db,
                    &self.archive_filenames(),
                    &existing_filenames,
                );
                // 消えたファイルのサムネ行は、そのパスを持つファイルIDが残っていない時だけ消す
                // （IDが残る間は、移動・リネームの追従でサムネを引っ越せる）。ID層が止まっている間は何もしない。
                if crate::file_identity::is_enabled() {
                    if let Some(spread) = self.spread_db.clone() {
                        let dir = self.current_dir.clone();
                        neko_dir::purge_orphan_thumbnail_rows(db, &existing_filenames, &|name| {
                            crate::file_identity::lookup(&spread, &crate::spread_state::make_key(&dir, name)).is_some()
                        });
                    }
                }
            }
            self.rebuild_thumbnail_queue();
            self.scan_state = ScanState::Done;
            self.sort_archives();
            // 表示順（画面上部から）にファイルIDを解決する。移動・リネームされたファイルは、
            // 解決後に評価・しおりの表示が付き替わる（poll_identity_results）。
            self.start_identity_resolution();
            // グリッドの統一カーソルを新しいディレクトリの先頭（↑があればそれ）へ即座に
            // 合わせる。矢印キーを押すまで何もカーソルが出ない空白期間を作らないため。
            let entries = self.grid_entries();
            if let Some(first) = entries.first() {
                self.set_grid_cursor(first.clone());
            } else {
                self.grid_cursor = None;
                self.selected_archive_index = None;
                self.selected_archive_meta = None;
            }
            self.multi_selected.clear();
            self.select_anchor = None;
            // 類似ファイル一覧から戻ったときは、入口にしていたファイルへ選択とスクロールを合わせる。
            self.restore_similar_return();
            // サマリーはスキャン済みリストを使い回して起動する（ネットワークの再列挙を避ける）
            if self.viewing_dir.as_ref() == Some(&self.current_dir) {
                self.cd_summary_rx = Some(spawn_summary_worker(
                    self.current_dir.clone(),
                    self.archive_filenames(),
                    self.cache_db.clone(),
                    self.config.thumb_size,
                    self.config.thumb_filter.thumbnail_cache_id(),
                    HashSet::new(),
                    self.egui_ctx.clone(),
                ));
            }
            // CLIでファイル指定起動された場合の自動オープン。初回スキャン結果でのみ試行し、
            // 成否に関わらず一度きりで消費する（以降このディレクトリへ戻っても再発火しない）。
            if let Some(target) = self.pending_open_target.take() {
                self.try_open_pending_target(target);
            }
            // 「フォルダ本アクセス」: トグルON かつ アーカイブファイルを含まず生画像が
            // 1枚以上あるフォルダなら、通常の一覧表示に加えて仮想アーカイブとして
            // 自動的にビューアーを開く（サブフォルダの有無は判定・走査に無関係）。
            if self.folder_book_access_enabled
                && folder_book_access_eligible
                && self.pending_open.is_none()
                && self.network_gate(&self.current_dir.clone())
            {
                self.start_archive_open(self.current_dir.clone());
            }
        }
    }

    /// 起動時オープン対象を、ダブルクリックで開くのと同じ手順で開く。
    /// 対象がスキャン結果に見当たらない・破損等で開けない場合は何もしない
    /// （＝現在表示中の親DIRのままに留める＝要件の「開けなければDIRに留める」を満たす）。
    fn try_open_pending_target(&mut self, target: PathBuf) {
        let Some(real_idx) = self.archives.iter().position(|p| p == &target) else { return; };
        self.selected_archive_index = Some(real_idx);
        self.selected_archive_meta = None;
        self.grid_cursor = Some(GridEntry::Archive(real_idx));

        if self.raw_image_files.contains(&target) {
            if self.network_gate(&target) {
                self.open_viewer(ViewerState::new_raw(target.clone(), self.viewer_slots, self.config.default_slot));
            }
            return;
        }
        if self.invalid_archives.contains(&target) { return; }
        if !self.network_gate(&target) { return; }
        // メモリ見積もりゲート・ViewerState構築は非同期化済み
        // （進捗オーバーレイ経由。完了後の後始末は poll_pending_open が行う）。
        self.start_archive_open(target);
    }

    /// 現PWDの既存JPEG群とGUI設定サイズを照合し、キャッシュプローブ後の生成可否を更新する。
    pub(crate) fn refresh_thumbnail_generation_state(&mut self) {
        let requested_edge_changed =
            self.thumb_generation_state.requested_edge != self.config.thumb_size
                || self.thumb_generation_state.requested_filter != self.config.thumb_filter.thumbnail_cache_id();
        self.thumb_generation_state = self.cache_db.as_ref().map_or(
            neko_dir::ThumbnailGenerationState {
                requested_edge: self.config.thumb_size,
                requested_filter: self.config.thumb_filter.thumbnail_cache_id(),
            },
            |db| neko_dir::thumbnail_generation_state(
                db,
                self.config.thumb_size,
                self.config.thumb_filter.thumbnail_cache_id(),
            ),
        );
        if requested_edge_changed {
            // 表示中のテクスチャは旧形式になる。旧サムネは見せたまま、新形式で作り直して差し替える（可視セルの再要求・
            // 先読み・手すき生成の対象にする）。手すき生成は、終わっていても最初からやり直す。
            self.thumb_stale_textures = self.thumbnails.keys().cloned().collect();
            self.idle_thumb.force_restart();
            self.thumb_session.fetch_add(1, Ordering::AcqRel);
            if let Some(db) = &self.cache_db {
                let _ = neko_dir::invalidate_processing_for_profile(
                    db,
                    self.config.thumb_size,
                    self.config.thumb_filter.thumbnail_cache_id(),
                );
            }
            self.thumb_pending.clear();
            self.thumb_failed.clear();
            self.rebuild_thumbnail_queue();
            if self.viewing_dir.as_ref() == Some(&self.current_dir) {
                self.cd_summary_rx = Some(spawn_summary_worker(
                    self.current_dir.clone(),
                    self.archive_filenames(),
                    self.cache_db.clone(),
                    self.config.thumb_size,
                    self.config.thumb_filter.thumbnail_cache_id(),
                    HashSet::new(),
                    self.egui_ctx.clone(),
                ));
            }
        }
    }

    /// 現在の archives（生画像含む）のファイル名一覧。サマリー計算用。
    pub(super) fn archive_filenames(&self) -> Vec<String> {
        self.archives.iter()
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
            .collect()
    }

    /// 現設定の完成品として表示できるテクスチャがあるか。設定変更で旧形式になったテクスチャは含めない。
    pub(super) fn has_current_thumb_texture(&self, path: &PathBuf) -> bool {
        self.thumbnails.contains_key(path) && !self.thumb_stale_textures.contains(path)
    }

    /// 現設定のサムネとして作り直す必要があるか（未生成・旧形式・生成条件の不一致）。手すき生成が対象を選ぶのに使う。
    pub(super) fn thumb_needs_generation(&self, path: &PathBuf) -> bool {
        path.file_name().and_then(|n| n.to_str())
            .and_then(|name| self.cache_db.as_ref().map(|db| neko_dir::thumbnail_needs_regeneration(
                db,
                name,
                self.config.thumb_size,
                self.config.thumb_filter.thumbnail_cache_id(),
            )))
            .unwrap_or(true)
    }

    /// 画面に見えているセルのサムネを、直接リクエストする（キューを通らない優先経路）。
    /// 生成中・失敗済み・先読みで待機中・ID解決待ち（検証中）のものは出さない。
    pub(super) fn request_visible_thumbnail(&mut self, path: &PathBuf) {
        // ファイルID解決待ち（検証中）のファイルは、移動したファイルのサムネを
        // 引っ越せるよう、解決が済むまで生成を始めない。
        if self.thumb_pending.contains(path)
            || self.thumb_failed.contains(path)
            || self.thumb_queued.contains(path)
            || self.identity_verifying.contains(path)
        {
            return;
        }
        // キャッシュDBは表示中フォルダのもの。別フォルダのファイル（横断一覧・「消した組」ウィンドウ）に渡すと、
        // サムネを間違ったフォルダのDBへ保存してしまうので、その場合はDBなしで生成する。
        let same_dir_db = (self.folder_pane_tab.shows_real_dir() && path.parent() == Some(self.current_dir.as_path()))
            .then(|| self.cache_db.clone())
            .flatten();
        if self.thumb_req_tx.try_send(ThumbRequest {
            archive_path: path.clone(),
            db: same_dir_db,
            is_raw_file: self.raw_image_files.contains(path),
            requested_edge: self.config.thumb_size,
            requested_filter: self.config.thumb_filter,
            generation_token: None,
            session_id: self.thumb_session.load(std::sync::atomic::Ordering::Acquire),
            is_tag_preview: false,
            thumbnail_selection: path.parent().and_then(|dir| {
                let filename = path.file_name()?.to_str()?;
                self.spread_db.as_ref().and_then(|db| {
                    crate::spread_state::read_thumbnail_selection(db, dir, filename)
                })
            }),
        }).is_ok() {
            // 計測（perf ログ ON のときだけ）: 画面に見えているセルの直接リクエスト（キューを通らない優先経路）。
            let (active, limit) = (self.thumb_pending.len(), self.config.resolved_decode_threads());
            let (since_input, since_open) = (self.thumb_last_user_activity.elapsed(), self.thumb_queue_built_at.elapsed());
            self.trace_thumb_sent(path, "可視", active, limit, since_input, since_open);
            self.thumb_pending.insert(path.clone());
        }
    }

    pub(super) fn is_thumb_missing(&self, path: &PathBuf) -> bool {
        path.file_name().and_then(|n| n.to_str())
            .and_then(|name| self.cache_db.as_ref()
                .and_then(|db| neko_dir::read_thumbnail_state(db, name)))
            .is_none_or(|state| state.status == neko_dir::ThumbnailStatus::Missing)
    }

    /// バックグラウンド先読みキューを作り直す（フォルダ再入場・フィルタ変更時）。
    /// 全件を積むのではなく空にするだけ：実際の投入は毎フレーム
    /// [[update_thumbnail_lookahead]] が可視範囲＋進行方向1画面ぶんだけ行う。
    pub(super) fn rebuild_thumbnail_queue(&mut self) {
        self.thumb_queue.clear();
        self.thumb_priority_queue.clear();
        self.thumb_queued.clear();
        self.thumb_missing_queued.clear();
        self.thumb_priority_queued.clear();
        self.thumb_visible_order_range = None;
        self.thumb_queue_built_at = std::time::Instant::now();
    }

    pub(super) fn prioritize_thumbnail_path(&mut self, path: &PathBuf) {
        if self.thumb_queued.contains(path) && self.thumb_priority_queued.insert(path.clone()) {
            self.thumb_priority_queue.push_back(path.clone());
            self.egui_ctx.request_repaint();
        }
    }

    /// 毎フレーム、グリッドの可視範囲（`filtered_indices`内のposition `lo..=hi`）を受け取り、
    /// バックグラウンド先読みキューをその場所に追従させる。
    /// 可視セル自体は描画ループが直接requestするので、ここではスクロールの
    /// 進行方向へ1画面ぶんだけ先読みを足し、逆側にはみ出た未送信ぶんは捨てる。
    pub(super) fn update_thumbnail_lookahead(&mut self, lo: usize, hi: usize) {
        let total = self.filtered_indices.len();
        // 見えている「検証中」のファイルは、ID解決を先頭からの順に先立って依頼する（サムネ生成が解決待ちで止まるため）。
        self.prioritize_identity_for_visible(lo, hi);
        // 計測フィクスチャーの全件サムネ生成中は、窓の外のキューを捨てない（perf_fixture_ui.rs）。
        if self.perf_fixture_all_thumbs_active() {
            return;
        }
        if !self.folder_pane_tab.shows_real_dir()
            || self.viewing_favorites.is_some()
            || self.viewing_search.is_some()
            || self.viewing_similar.is_some()
            || total == 0
        {
            return;
        }
        let screen_len = hi - lo + 1;
        let prev = self.thumb_visible_order_range;
        self.thumb_visible_order_range = Some((lo, hi));
        let forward = match prev {
            Some((prev_lo, _)) if lo > prev_lo => true,
            Some((prev_lo, _)) if lo < prev_lo => false,
            // 初回・スクロールなしは方向不明。先読みウィンドウは前回のまま動かさない。
            _ => return,
        };
        let want_range = if forward {
            let want_lo = hi + 1;
            if want_lo >= total { None } else {
                Some((want_lo, (want_lo + screen_len - 1).min(total - 1)))
            }
        } else if lo == 0 {
            None
        } else {
            let want_hi = lo - 1;
            Some((want_hi.saturating_sub(screen_len - 1), want_hi))
        };
        let Some((want_lo, want_hi)) = want_range else {
            // これ以上先読みする方向がない（末尾/先頭）: 既存の先読みぶんを全部捨てる
            self.thumb_queue.clear();
            self.thumb_priority_queue.clear();
            self.thumb_queued.clear();
            self.thumb_missing_queued.clear();
            self.thumb_priority_queued.clear();
            return;
        };
        // 先読みの窓ぶんのパスだけを取り出す（全件は触らない）
        let window: Vec<PathBuf> =
            self.filtered_indices[want_lo..=want_hi].iter().map(|&i| self.archives[i].clone()).collect();
        let desired: HashSet<&PathBuf> = window.iter().collect();
        // ウィンドウ外へ外れた未送信ぶんはキャンセルする（送信済み＝thumb_pendingは対象外）。
        self.thumb_queue.retain(|p| desired.contains(p));
        self.thumb_priority_queue.retain(|p| desired.contains(p));
        self.thumb_queued.retain(|p| desired.contains(p));
        self.thumb_missing_queued.retain(|p| desired.contains(p));
        self.thumb_priority_queued.retain(|p| desired.contains(p));
        for path in &window {
            if self.has_current_thumb_texture(path)
                || self.thumb_pending.contains(path)
                || self.thumb_failed.contains(path)
                || self.thumb_queued.contains(path)
                // ファイルID解決待ち（検証中）は、サムネの引っ越しが済むまで先読みもしない。
                || self.identity_verifying.contains(path)
            {
                continue;
            }
            if self.is_thumb_missing(path) {
                self.thumb_missing_queued.insert(path.clone());
            }
            self.thumb_queued.insert(path.clone());
            self.thumb_queue.push_back(path.clone());
        }
        if !self.thumb_queue.is_empty() {
            self.egui_ctx.request_repaint();
        }
    }

    fn next_queued_thumbnail(&mut self, allow_local: bool, allow_network: bool) -> Option<PathBuf> {
        take_allowed_thumbnail(
            &mut self.thumb_priority_queue, &self.thumb_queued, &self.thumb_missing_queued,
            true, allow_local, allow_network,
        ).or_else(|| take_allowed_thumbnail(
            &mut self.thumb_priority_queue, &self.thumb_queued, &self.thumb_missing_queued,
            false, allow_local, allow_network,
        )).or_else(|| take_allowed_thumbnail(
            &mut self.thumb_queue, &self.thumb_queued, &self.thumb_missing_queued,
            true, allow_local, allow_network,
        ).or_else(|| take_allowed_thumbnail(
            &mut self.thumb_queue, &self.thumb_queued, &self.thumb_missing_queued,
            false, allow_local, allow_network,
        )))
    }

    /// サムネ要求を送った時刻と種類を覚える（perf ログがONのときだけ）。`[perf/thumb-wait]` の「送信」行を出す。
    pub(super) fn trace_thumb_sent(
        &mut self,
        path: &std::path::Path,
        kind: &'static str,
        active: usize,
        limit: usize,
        since_input: std::time::Duration,
        since_folder_open: std::time::Duration,
    ) {
        if !crate::config::log().perf {
            return;
        }
        let now = std::time::Instant::now();
        self.thumb_trace.insert(path.to_path_buf(), (now, kind));
        self.thumb_trace_first_sent.get_or_insert(now);
        crate::log_perf!(
            "[perf/thumb-wait] 送信 {} 種別={} 並列={}/{} フォルダを開いてから={:.0}ms 入力から={:.0}ms ビューアー={}",
            crate::config::short_log_name(path.file_name().and_then(|n| n.to_str()).unwrap_or("?")),
            kind,
            active,
            limit,
            since_folder_open.as_secs_f64() * 1000.0,
            since_input.as_secs_f64() * 1000.0,
            if self.viewer_is_open() { "開" } else { "閉" },
        );
    }

    /// 結果が返ったときに、送信→結果の時間を出して集計に足す。
    pub(super) fn trace_thumb_done(&mut self, path: &std::path::Path) {
        let Some((sent, kind)) = self.thumb_trace.remove(path) else { return };
        let ms = sent.elapsed().as_secs_f64() * 1000.0;
        self.thumb_trace_count += 1;
        self.thumb_trace_sum_ms += ms;
        self.thumb_trace_max_ms = self.thumb_trace_max_ms.max(ms);
        crate::log_perf!(
            "[perf/thumb-wait] 結果 {} 種別={} 送信→結果={:.0}ms",
            crate::config::short_log_name(path.file_name().and_then(|n| n.to_str()).unwrap_or("?")),
            kind,
            ms,
        );
    }

    /// フォルダのサムネ生成が済んだ時に、件数・平均・最大・最初の送信からの経過を出して、集計を戻す。
    pub(super) fn trace_thumb_summary(&mut self) {
        if self.thumb_trace_count == 0 {
            return;
        }
        let total_ms = self.thumb_trace_first_sent.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
        crate::log_perf!(
            "[perf/thumb-wait] 要約 {}件 送信→結果 平均={:.0}ms 最大={:.0}ms 最初の送信から全完了まで={:.0}ms ビューアー={}",
            self.thumb_trace_count,
            self.thumb_trace_sum_ms / self.thumb_trace_count as f64,
            self.thumb_trace_max_ms,
            total_ms,
            if self.viewer_is_open() { "開" } else { "閉" },
        );
        self.thumb_trace_count = 0;
        self.thumb_trace_sum_ms = 0.0;
        self.thumb_trace_max_ms = 0.0;
        self.thumb_trace_first_sent = None;
    }

    pub(super) fn pump_thumbnail_queue(&mut self, ctx: &egui::Context) {
        if !self.folder_pane_tab.shows_real_dir()
            || self.viewing_favorites.is_some()
            || self.viewing_search.is_some()
            || self.viewing_similar.is_some()
        {
            return;
        }
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
        let since_input = self.thumb_last_user_activity.elapsed();
        let since_folder_open = self.thumb_queue_built_at.elapsed();
        let local_limit = thumbnail_local_limit(
            self.config.resolved_decode_threads(), cores, since_input, since_folder_open,
        );
        let mut active_local = self.thumb_pending.iter()
            .filter(|path| !crate::fs::dir::is_gvfs_path(path)).count();
        let mut active_network = self.thumb_pending.iter()
            .filter(|path| crate::fs::dir::is_gvfs_path(path)).count();
        loop {
            let allow_local = active_local < local_limit;
            let allow_network = active_network < 2;
            if !allow_local && !allow_network { break; }
            let Some(path) = self.next_queued_thumbnail(allow_local, allow_network) else { break };
            let is_network = crate::fs::dir::is_gvfs_path(&path);
            let kind = if self.thumb_priority_queued.contains(&path) { "優先" } else { "通常" };
            let selection = path.parent().and_then(|dir| {
                let filename = path.file_name()?.to_str()?;
                self.spread_db.as_ref().and_then(|db| {
                    crate::spread_state::read_thumbnail_selection(db, dir, filename)
                })
            });
            let request = ThumbRequest {
                archive_path: path.clone(),
                db: self.cache_db.clone(),
                is_raw_file: self.raw_image_files.contains(&path),
                thumbnail_selection: selection,
                requested_edge: self.config.thumb_size,
                requested_filter: self.config.thumb_filter,
                generation_token: None,
                session_id: self.thumb_session.load(Ordering::Acquire),
                is_tag_preview: false,
            };
            if self.thumb_req_tx.try_send(request).is_err() {
                self.thumb_queue.push_front(path);
                break;
            }
            self.thumb_queued.remove(&path);
            self.thumb_missing_queued.remove(&path);
            self.thumb_priority_queued.remove(&path);
            self.trace_thumb_sent(&path, kind, active_local, local_limit, since_input, since_folder_open);
            self.thumb_pending.insert(path);
            if is_network { active_network += 1; } else { active_local += 1; }
        }
        if !self.thumb_queued.is_empty() {
            let delay = std::time::Duration::from_secs(1).saturating_sub(since_input);
            ctx.request_repaint_after(delay.max(std::time::Duration::from_millis(16)));
        }
    }

    /// フレームごとにツリー展開スキャン結果をポーリングして反映する
    pub(super) fn poll_tree_scan(&mut self) {
        let result = if let Some(ref pending) = self.tree_scan_pending {
            pending.rx.try_recv().ok().map(|subdirs| (pending.path.clone(), subdirs))
        } else {
            return;
        };

        if let Some((path, subdirs)) = result {
            self.insert_tree_children(path.clone(), subdirs);
            // ルートの場合は展開済みにする
            if path == self.tree_root {
                self.tree_expanded.insert(path);
            }
            self.tree_scan_pending = None;
        }
    }

    /// フレームごとにツリー一括リロードの結果をポーリングして反映する。
    /// 取得前に tree_children をクリアしないため、更新中に子が消えて見えるチラつきは無い。
    pub(super) fn poll_tree_reload(&mut self) {
        let Some(ref pending) = self.tree_reload_pending else { return };
        let Ok(results) = pending.rx.try_recv() else { return };
        for (path, children) in results {
            self.insert_tree_children(path, children);
        }
        self.tree_reload_pending = None;
    }

    /// 現在の2セット分のソート条件
    pub(super) fn explorer_sort(&self) -> crate::explorer_sort::ExplorerSort {
        crate::explorer_sort::ExplorerSort {
            key: self.sort_key,
            ascending: self.sort_ascending,
            rating: self.rating_sort,
        }
    }

    /// archives のうち評価キャッシュに無いものを、ディレクトリ単位でまとめて DB から取り込む。
    /// 横断一覧（お気に入り・検索結果）を評価で並べるとき、1件ずつ引かずに済ませる。
    /// レコード不在は None（＝未評価・未訪問）としてキャッシュする。
    fn preload_archive_ratings(&mut self) {
        let Some(db) = self.spread_db.clone() else { return };
        let mut missing: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
        for p in &self.archives {
            if self.archive_rating_cache.contains_key(p) { continue }
            if let Some(dir) = p.parent() {
                missing.entry(dir.to_path_buf()).or_default().push(p.clone());
            }
        }
        for (dir, paths) in missing {
            let ratings: HashMap<String, crate::spread_state::ArchiveRating> =
                crate::spread_state::list_dir_archive_ratings(&db, &dir).into_iter().collect();
            for p in paths {
                let rating = p.file_name().and_then(|n| n.to_str()).and_then(|n| ratings.get(n).copied());
                self.archive_rating_cache.insert(p, rating);
            }
        }
    }

    pub(super) fn sort_archives(&mut self) {
        self.sort_archives_only();
        self.recompute_filter();
    }

    /// 現在のフォルダの「見開き・ソート・お気に入り」の保存状態を、DBから読み直す。
    /// スキャン時と、ID解決でファイルの設定が付き替わった時（移動・リネーム直後）に呼ぶ。
    pub(super) fn reload_dir_state_maps(&mut self) {
        // 類似ファイル一覧・タグ検索は複数フォルダにまたがるので、今のフォルダ前提の状態は読み直さない。
        if self.viewing_similar.is_some() || self.folder_pane_tab == FolderPaneTab::TagSearch {
            return;
        }
        let Some(db) = self.spread_db.clone() else {
            self.spread_states.clear();
            self.archive_sort_states.clear();
            self.favorite_states.clear();
            self.dir_markers.clear();
            return;
        };
        self.spread_states = crate::spread_state::list_dir_entries(&db, &self.current_dir)
            .into_iter()
            .map(|(name, mode, offset)| (name, (mode, offset)))
            .collect();
        self.archive_sort_states = crate::spread_state::list_dir_archive_sorts(&db, &self.current_dir)
            .into_iter()
            .map(|(name, key, ascending)| (name, (key, ascending)))
            .collect();
        self.favorite_states = crate::favorites::list_dir_favorites(&db, &self.current_dir)
            .into_iter()
            .collect();
        self.dir_markers = crate::duplicate_marker::load_dir(&db, &self.current_dir);
        // マーカーの顔ぶれが変わったら、「重複」絞り込みの結果も作り直す。
        self.request_marker_probe();
        if self.dup_filter {
            self.keeping_return_anchor(Self::recompute_filter);
        }
    }

    /// 評価・訪問が変わった後（ビューアーを閉じた直後など）の再ソート。スコア／訪問回数が
    /// 主軸のときだけ並びを作り直し、選択・複数選択・グリッドカーソルは同じファイルを指し直す
    /// （ビューア表示中に並べ替えると、選択枠や前後ファイル移動がずれるためここまで待つ）。
    pub(super) fn resort_keeping_selection(&mut self) {
        if !self.explorer_sort().needs_rating() {
            return;
        }
        self.resort_keeping_selection_always();
    }

    /// 並び順の軸に関わらず、並びとフィルタを作り直す（お気に入りの先頭固定など、評価以外の
    /// 保存状態が変わった時用）。選択・複数選択・グリッドカーソルは同じファイルを指し直す。
    pub(super) fn resort_keeping_selection_always(&mut self) {
        let before = self.archives.clone();
        self.sort_archives_only();

        let remap = index_remap(&before, &self.archives);
        let moved = |i: usize| remap.get(&i).copied();
        self.selected_archive_index = self.selected_archive_index.and_then(moved);
        self.select_anchor = self.select_anchor.and_then(moved);
        self.multi_selected = self.multi_selected.iter().filter_map(|&i| moved(i)).collect();
        if let Some(GridEntry::Archive(i)) = self.grid_cursor {
            self.grid_cursor = moved(i).map(GridEntry::Archive);
        }
        // 選択インデックスを付け直した後にフィルタを作り直す（先にやると古いインデックスで選択が飛ぶ）
        self.recompute_filter();
    }

    /// archives をソート条件どおりに並べ替える（フィルタの作り直しは呼び出し側）。
    fn sort_archives_only(&mut self) {
        let sort = self.explorer_sort();
        if sort.needs_rating() {
            self.preload_archive_ratings();
        }
        // お気に入り一覧表示中は favorite_states が実ディレクトリ用の古いデータのままで
        // 信頼できないため、スティッキー判定は通常のディレクトリ表示中のみ行う。
        let sticky_favorites = self.viewing_favorites.is_none()
            && self.viewing_similar.is_none()
            && self.folder_pane_tab != FolderPaneTab::TagSearch;
        // 比較中に stat・DB を引かないよう、ソートに使う値を先に集める（使わない軸は集めない）
        let mut entries: Vec<SortEntry> = self.archives.iter().map(|p| {
            let fav = sticky_favorites
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|name| self.favorite_states.contains_key(name));
            let meta = (sort.needs_mtime() || sort.needs_size() || sort.needs_pages() || sort.needs_source_rating())
                .then(|| std::fs::metadata(p).ok())
                .flatten();
            let page_count = if sort.needs_pages() {
                meta.as_ref().map_or(0, |m| self.fresh_page_count(p, m.modified().ok(), m.len()))
            } else {
                0
            };
            let source_rating = if sort.needs_source_rating() {
                meta.as_ref().map_or(0, |m| self.fresh_source_rating(p, m.modified().ok(), m.len()))
            } else {
                0
            };
            let rating = if sort.needs_rating() {
                self.archive_rating_cache.get(p).copied().flatten()
            } else {
                None
            };
            let dup_tier = if self.dup_sort {
                let name = p.file_name().and_then(|n| n.to_str());
                dup_sort_tier(
                    name.and_then(|n| self.active_marker_detected_at(n)).is_some(),
                    name.and_then(|n| self.sim_pct(n)).is_some(),
                )
            } else {
                0
            };
            SortEntry {
                path: p.clone(),
                pinned: self.viewing_similar.as_ref().is_some_and(|v| v.entry_path == *p),
                fav,
                dup_tier,
                mtime: meta.as_ref().and_then(|m| m.modified().ok()),
                size: meta.as_ref().map_or(0, |m| m.len()),
                rating_half: rating.map_or(0, |r| r.rating_half),
                visit_count: rating.map_or(0, |r| r.visit_count),
                page_count,
                source_rating,
            }
        }).collect();
        // 重複ソートONの段（両方 > 重複のみ > 類似のみ > なし）は、お気に入りの先頭固定よりさらに前。
        // 段の中は、お気に入りの先頭固定と通常のソート条件に従う。
        entries.sort_by(|a, b| {
            b.pinned.cmp(&a.pinned).then(b.dup_tier.cmp(&a.dup_tier)).then(b.fav.cmp(&a.fav)).then_with(|| sort.compare(&a.row(), &b.row()))
        });
        self.archives = entries.into_iter().map(|e| e.path).collect();
    }

    /// フィルタ文字列・ON/OFF・archives の並び替えのいずれかが変わった時に呼び、
    /// 表示・選択・キー操作の対象となる `filtered_indices` を作り直す。
    pub(super) fn recompute_filter(&mut self) {
        let text_active = self.filter_enabled && !self.filter_text.trim().is_empty();
        let rating_active = self.rating_filter.enabled;
        let dup_active = self.dup_filter && self.marker_view_active();
        let sim_active = self.sim_filter && self.marker_view_active();
        if text_active || rating_active || dup_active || sim_active {
            let text = self.filter_text.clone();
            // 評価は横断一覧でもキャッシュ経由で引く（未取得ぶんはここで遅延ロードされる）
            let ratings: Vec<Option<u8>> = if rating_active {
                let paths = self.archives.clone();
                paths.iter().map(|p| self.archive_rating_of(p).map(|r| r.rating_half)).collect()
            } else {
                Vec::new()
            };
            self.filtered_indices = self.archives.iter().enumerate()
                .filter(|(i, p)| {
                    if text_active {
                        let Some(name) = p.file_name().and_then(|n| n.to_str()) else { return false };
                        if !dir::name_matches(&text, name) {
                            return false;
                        }
                    }
                    if dup_active || sim_active {
                        let name = p.file_name().and_then(|n| n.to_str());
                        let has_duplicate = dup_active
                            && name.is_some_and(|n| self.active_marker_detected_at(n).is_some());
                        let has_similar = sim_active && name.is_some_and(|n| self.sim_pct(n).is_some());
                        if !marker_filter_passes(dup_active, sim_active, has_duplicate, has_similar) {
                            return false;
                        }
                    }
                    !rating_active || self.rating_filter.matches(ratings[*i])
                })
                .map(|(i, _)| i)
                .collect();
        } else {
            self.filtered_indices = (0..self.archives.len()).collect();
        }

        // 選択中の項目がフィルタで除外されたら先頭に付け直す
        if let Some(idx) = self.selected_archive_index {
            if !self.filtered_indices.contains(&idx) {
                self.selected_archive_index = self.filtered_indices.first().copied();
            }
        }
        // 複数選択もフィルタで隠れた分は外す（表示外の項目を選択集合に残さない）
        let filtered_set: std::collections::HashSet<usize> = self.filtered_indices.iter().copied().collect();
        self.multi_selected.retain(|idx| filtered_set.contains(idx));
    }
}

/// cd_summary の計算をバックグラウンドスレッドで行い、受信チャンネルを返す。
/// ディレクトリの再列挙はせず、スキャン済みのファイル名一覧を受け取って
/// ローカルDBのカウントだけを行う（ネットワークI/Oなし）。
pub(super) fn spawn_summary_worker(
    path: PathBuf,
    filenames: Vec<String>,
    db: Option<std::sync::Arc<std::sync::Mutex<redb::Database>>>,
    requested_edge: u32,
    requested_filter: u32,
    failed_filenames: HashSet<String>,
    ctx: egui::Context,
) -> mpsc::Receiver<(PathBuf, usize, usize, bool)> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let total = filenames.len();
        let progress = db.map(|db| {
            let progress_filenames: Vec<String> = filenames.iter()
                .filter(|name| !failed_filenames.contains(name.as_str()))
                .cloned()
                .collect();
            neko_dir::thumbnail_progress(&db, &progress_filenames, requested_edge, requested_filter)
        }).unwrap_or_default();
        let _ = tx.send((path, progress.current, total, progress.replacing_old));
        // ROOT を起こして poll_workers に結果を回収させる
        ctx.request_repaint();
    });
    rx
}

/// tree_root から target までに辿るべき子ディレクトリ名の並びを返す。
/// - `None`  : target が tree_root 配下でない（自動追従は不能）
/// - 空の並び: target が tree_root 自身（追従不要、その場でカーソル確定）
/// - 非空    : 先頭から 1 階層ずつ展開していく経路
pub(super) fn tree_autofocus_components(
    tree_root: &std::path::Path,
    target: &std::path::Path,
) -> Option<std::collections::VecDeque<std::ffi::OsString>> {
    let rel = target.strip_prefix(tree_root).ok()?;
    Some(
        rel.components()
            .filter_map(|c| match c {
                std::path::Component::Normal(s) => Some(s.to_os_string()),
                _ => None,
            })
            .collect(),
    )
}

#[cfg(test)]
mod tree_autofocus_tests {
    use super::tree_autofocus_components;
    use std::path::Path;

    #[test]
    fn returns_component_chain_for_descendant() {
        let got = tree_autofocus_components(Path::new("/mnt/photos"), Path::new("/mnt/photos/2024/summer"))
            .expect("descendant path resolves");
        let chain: Vec<_> = got.iter().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(chain, vec!["2024", "summer"]);
    }

    #[test]
    fn returns_empty_chain_when_target_is_root_itself() {
        let got = tree_autofocus_components(Path::new("/mnt/photos"), Path::new("/mnt/photos"))
            .expect("root == target resolves");
        assert!(got.is_empty(), "追従不要なので空の経路");
    }

    #[test]
    fn returns_none_when_target_outside_root() {
        assert!(
            tree_autofocus_components(Path::new("/mnt/photos"), Path::new("/home/user/pics")).is_none(),
            "tree_root 配下でなければ None（no-op）"
        );
    }
}

#[cfg(test)]
mod thumbnail_queue_tests {
    use super::{take_allowed_thumbnail, thumbnail_local_limit};
    use std::collections::{HashSet, VecDeque};
    use std::path::PathBuf;
    use std::time::Duration;

    #[test]
    fn local_parallelism_stays_small_until_one_second_idle() {
        let open = Duration::from_secs(10);
        assert_eq!(thumbnail_local_limit(8, 16, Duration::from_millis(999), open), 2);
        assert_eq!(thumbnail_local_limit(8, 16, Duration::from_secs(1), open), 8);
        assert_eq!(thumbnail_local_limit(32, 12, Duration::from_secs(2), open), 12);
        assert_eq!(thumbnail_local_limit(1, 12, Duration::ZERO, open), 1);
    }

    #[test]
    fn local_parallelism_warms_up_after_folder_open() {
        let idle_input = Duration::from_secs(5);
        assert_eq!(thumbnail_local_limit(8, 16, idle_input, Duration::from_millis(100)), 1);
        assert_eq!(thumbnail_local_limit(8, 16, idle_input, Duration::from_millis(500)), 2);
        assert_eq!(thumbnail_local_limit(8, 16, idle_input, Duration::from_secs(2)), 8);
    }

    #[test]
    fn queue_prefers_missing_and_respects_network_capacity() {
        let local_stale = PathBuf::from("/data/stale.zip");
        let network_missing = PathBuf::from("/run/user/1000/gvfs/share/missing.zip");
        let local_missing = PathBuf::from("/data/missing.zip");
        let mut queue = VecDeque::from([
            local_stale.clone(), network_missing.clone(), local_missing.clone(),
        ]);
        let queued = HashSet::from([
            local_stale.clone(), network_missing.clone(), local_missing.clone(),
        ]);
        let missing = HashSet::from([network_missing, local_missing.clone()]);
        assert_eq!(
            take_allowed_thumbnail(&mut queue, &queued, &missing, true, true, false),
            Some(local_missing),
        );
    }
}

#[cfg(test)]
mod index_remap_tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn indices_follow_the_same_path_after_reordering() {
        let remap = index_remap(&paths(&["a", "b", "c"]), &paths(&["c", "a", "b"]));
        assert_eq!(remap[&0], 1);
        assert_eq!(remap[&1], 2);
        assert_eq!(remap[&2], 0);
    }

    #[test]
    fn vanished_paths_are_dropped() {
        let remap = index_remap(&paths(&["a", "b"]), &paths(&["b"]));
        assert_eq!(remap.get(&0), None);
        assert_eq!(remap[&1], 0);
    }
}

#[cfg(test)]
mod dup_sort_tests {
    use super::{dup_sort_tier, marker_filter_passes};

    #[test]
    fn marker_filters_are_or_between_duplicate_and_similar() {
        // どちらもOFF: 絞り込まない。
        assert!(marker_filter_passes(false, false, false, false));
        assert!(marker_filter_passes(false, false, true, true));
        // 重複だけON: 従来どおり、重複が付いたものだけ。
        assert!(marker_filter_passes(true, false, true, false));
        assert!(!marker_filter_passes(true, false, false, true));
        // 類似だけON: 従来どおり、類似が付いたものだけ。
        assert!(marker_filter_passes(false, true, false, true));
        assert!(!marker_filter_passes(false, true, true, false));
        // 両方ON: どちらかが付いていれば通る（ANDではない）。
        assert!(marker_filter_passes(true, true, true, false));
        assert!(marker_filter_passes(true, true, false, true));
        assert!(marker_filter_passes(true, true, true, true));
        assert!(!marker_filter_passes(true, true, false, false));
    }

    #[test]
    fn tiers_are_both_then_duplicate_then_similar_then_none() {
        assert_eq!(dup_sort_tier(true, true), 3);
        assert_eq!(dup_sort_tier(true, false), 2);
        assert_eq!(dup_sort_tier(false, true), 1);
        assert_eq!(dup_sort_tier(false, false), 0);
    }

    #[test]
    fn sorting_by_tier_descending_keeps_the_original_order_inside_a_tier() {
        // (名前, 重複, 類似)。名前順に並んだ入力を、段の大きい順に安定ソートする。
        let mut files = [
            ("a", false, false),
            ("b", false, true),
            ("c", true, false),
            ("d", true, true),
            ("e", false, false),
            ("f", true, true),
            ("g", false, true),
        ];
        files.sort_by(|x, y| dup_sort_tier(y.1, y.2).cmp(&dup_sort_tier(x.1, x.2)));
        let names: Vec<_> = files.iter().map(|f| f.0).collect();
        assert_eq!(names, ["d", "f", "c", "b", "g", "a", "e"]);
    }
}

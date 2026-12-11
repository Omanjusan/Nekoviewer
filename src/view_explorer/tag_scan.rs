//! 「現フォルダ内タグ情報取得」の走査ワーカー。表示中の実フォルダ直下のアーカイブを背景スレッドで1件ずつ調べ、
//! 次の情報をメモリに集める（ディスクには何も書かない）。
//!
//! - 形式タグの元（拡張子。フォルダ本は「フォルダ」）
//! - info.txt の有無と、あればその項目（zip/cbz のみ。ほかの形式は「対象外」）
//! - いま付いているタグ（追加のみのマージと、新規タグ数の見積もりに使う）
//!
//! 進捗は件数、キャンセルは次の1件の前に効く。結果は `NekoviewApp::tag_scan_result` に置き、
//! 候補の生成・確認ウィンドウ・適用（後続の単位）がそこから読む。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use redb::Database;

use crate::i18n;
use crate::tag_confirm_text as ctext;
use crate::i18n::Lang;
use crate::tag_candidates::{build_candidates_full, CandidateInput, CandidateSet, Role};
use crate::tag_rules::TagRule;
use crate::tag_meta::ArchiveMeta;
use crate::tag_model::Model;
use crate::tag_similarity::MatchOptions;
use crate::tag_source::{format_tag_for, parse_info_txt, FormatTag, InfoTxt};
use crate::view_explorer::TagManagerCategoryUi;

use super::tag_scan_perf::{self, ScanPerf};
use super::NekoviewApp;

/// info.txt の調査結果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum InfoState {
    /// zip/cbz 以外（または zip として開けない）。info.txt は調べていない。
    NotApplicable,
    /// zip として開けたが info.txt が無い。
    Absent,
    /// info.txt があり、解析した。
    Found(InfoTxt),
}

/// 1ファイルぶんの取得結果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ScanItem {
    pub path: PathBuf,
    pub format: Option<FormatTag>,
    pub info: InfoState,
    /// アーカイブ内の「正の情報」（ComicInfo.xml・meta.json）。どちらも無い・読めないときは None。
    pub meta: Option<ArchiveMeta>,
    /// 走査時点で付いているタグ（tier_id）。
    pub existing_tags: Vec<u64>,
    /// 詳細ファイル（XML・JSON・TXT）の確認結果。リストの「詳細」列に反映する。
    pub detail: crate::neko_dir::DetailFlag,
    /// info.txt の `Rating:`（公開評価）。リストの「公開評価」列に反映する。
    pub rating: crate::neko_dir::SourceRating,
    /// zip で数えた画像の数。分からなければ None（設定でTXTもページに数えるときは、開いた時の数とずれるので None）。
    pub page_count: Option<usize>,
    /// 読む前のファイルの更新日時（秒）とサイズ。記録が現物と一致するかの判定に使う。
    pub mtime: i64,
    pub size: u64,
}

/// 走査の結果。
#[derive(Debug)]
pub(super) struct TagScanResult {
    /// 走査したフォルダ（実フォルダ）。
    pub dir: PathBuf,
    pub items: Vec<ScanItem>,
    /// 途中でキャンセルされた（`items` は処理済みの分だけ）。
    pub cancelled: bool,
    /// 対象の総数（キャンセル時に何件中かを出すため）。
    pub total: usize,
    /// 走査結果から作った候補（キャンセル時は None）。確認ウィンドウ・適用が読む。
    pub candidates: Option<CandidateSet>,
}

impl TagScanResult {
    /// （ComicInfo.xml あり, meta.json あり）の件数。
    pub(super) fn meta_counts(&self) -> (usize, usize) {
        let xml = self.items.iter().filter(|i| i.meta.as_ref().is_some_and(ArchiveMeta::has_xml)).count();
        let json = self.items.iter().filter(|i| i.meta.as_ref().is_some_and(ArchiveMeta::has_json)).count();
        (xml, json)
    }

    /// （info.txt あり, なし, 対象外）の件数。
    pub(super) fn info_counts(&self) -> (usize, usize, usize) {
        let mut c = (0, 0, 0);
        for i in &self.items {
            match i.info {
                InfoState::Found(_) => c.0 += 1,
                InfoState::Absent => c.1 += 1,
                InfoState::NotApplicable => c.2 += 1,
            }
        }
        c
    }
}

/// 1件を調べる。ファイルが読めなくても落とさず、対象外として返す。
/// 1ファイルの、ページ数・詳細列・公開評価だけを読む（タグは取らない）。「DBを一括更新」のページ数・詳細列の項目が使う。
/// 値の決め方は `scan_one_timed` と同じ（変えるときは両方そろえる）。
pub(super) fn read_archive_meta_write(path: &Path) -> Option<crate::neko_dir::ArchiveMetaWrite> {
    let filename = path.file_name()?.to_str()?.to_owned();
    let (mtime, size) = (crate::neko_dir::file_mtime(path), crate::neko_dir::file_size(path));
    let (bundle, _, _) = crate::fs::archive::meta::read_bundle_timed(path);
    let detail = crate::neko_dir::DetailFlag::from_read(
        bundle.as_ref().map(|b| &b.detail),
        bundle.is_none() && crate::fs::archive::meta::detail_supported(path),
    );
    let rating = crate::neko_dir::SourceRating::from_read(bundle.as_ref().map(|b| &b.detail));
    let page_count = bundle
        .as_ref()
        .map(|b| b.image_count)
        .filter(|_| !crate::fs::archive::text_page::options().count_in_pages);
    Some(crate::neko_dir::ArchiveMetaWrite { filename, mtime, size, page_count, detail, rating })
}

#[cfg(test)]
fn scan_one(path: &Path, db: Option<&Arc<Mutex<Database>>>) -> ScanItem {
    scan_one_timed(path, db).0
}

/// `scan_one` の計測つき版（段階別の時間は `tag_scan_perf` が集計する。結果は同じ）。
fn scan_one_timed(path: &Path, db: Option<&Arc<Mutex<Database>>>) -> (ScanItem, ScanPerf) {
    let t_all = std::time::Instant::now();
    let mut perf = ScanPerf::default();
    let t = std::time::Instant::now();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let is_dir = path.is_dir();
    let format = format_tag_for(name, is_dir);
    let (mtime, size) = (crate::neko_dir::file_mtime(path), crate::neko_dir::file_size(path));
    perf.stat = t.elapsed();
    // zip/cbz は1回だけ開いて、info.txt・ComicInfo.xml・meta.json・付属テキストなどをまとめて読む。
    let t = std::time::Instant::now();
    let bundle = if is_dir {
        None
    } else {
        let (b, magic, zip) = crate::fs::archive::meta::read_bundle_timed(path);
        perf.magic = magic;
        perf.zip = zip;
        b
    };
    perf.bundle = t.elapsed().saturating_sub(perf.magic);
    let sources = bundle.as_ref().map(|b| &b.tag);
    // 対応形式かの判定（`detect_format`＝先頭読み）は、zip として読めなかったときだけ要る。読めたなら使われないので、
    // 引数として先に評価しない（HDDの冷たい状態で、1件ごとの無駄なシークになる）。
    let detail = crate::neko_dir::DetailFlag::from_read(
        bundle.as_ref().map(|b| &b.detail),
        bundle.is_none() && crate::fs::archive::meta::detail_supported(path),
    );
    let rating = crate::neko_dir::SourceRating::from_read(bundle.as_ref().map(|b| &b.detail));
    let page_count = bundle
        .as_ref()
        .map(|b| b.image_count)
        .filter(|_| !crate::fs::archive::text_page::options().count_in_pages);
    let info = match sources {
        None => InfoState::NotApplicable,
        Some(s) => match &s.info_txt {
            None => InfoState::Absent,
            // 本文が空・読めない場合も、info.txt はあったが項目は無いものとして扱う。
            Some(text) => InfoState::Found(parse_info_txt(text)),
        },
    };
    let meta = sources.and_then(|s| ArchiveMeta::from_sources(s.comic_info.as_ref(), s.meta_json.as_deref()));
    let t = std::time::Instant::now();
    let existing_tags = match (db, path.parent()) {
        (Some(db), Some(dir)) if !name.is_empty() => crate::spread_state::read_archive_tags(db, dir, name),
        _ => Vec::new(),
    };
    perf.db = t.elapsed();
    let item = ScanItem { path: path.to_path_buf(), format, info, meta, existing_tags, detail, rating, page_count, mtime, size };
    perf.total = t_all.elapsed();
    (item, perf)
}

/// `targets` を順に調べる。`done` に処理済みの件数を反映し、`cancel` が立ったら打ち切る。
#[cfg(test)]
pub(super) fn run_scan(
    dir: PathBuf,
    targets: &[PathBuf],
    db: Option<&Arc<Mutex<Database>>>,
    done: &AtomicUsize,
    cancel: &AtomicBool,
) -> TagScanResult {
    run_scan_timed(dir, targets, db, done, cancel).0
}

/// `run_scan` の計測つき版。1件ごとの計測値も返す。
fn run_scan_timed(
    dir: PathBuf,
    targets: &[PathBuf],
    db: Option<&Arc<Mutex<Database>>>,
    done: &AtomicUsize,
    cancel: &AtomicBool,
) -> (TagScanResult, Vec<ScanPerf>) {
    let mut items = Vec::with_capacity(targets.len());
    let mut perfs = Vec::with_capacity(targets.len());
    let mut cancelled = false;
    for path in targets {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        let (item, perf) = scan_one_timed(path, db);
        items.push(item);
        perfs.push(perf);
        done.fetch_add(1, Ordering::Relaxed);
    }
    (TagScanResult { dir, items, cancelled, total: targets.len(), candidates: None }, perfs)
}

/// 走査結果から候補を作って結果に付ける（キャンセル済みなら何もしない）。
/// 重い照合になりうるので、画面のスレッドではなくワーカーの中で呼ぶ。
fn attach_candidates(result: &mut TagScanResult, master: &[TagManagerCategoryUi], opts: &MatchOptions, lang: Lang, name_lang: Lang, model: Option<&Model>, rules: &[TagRule]) {
    if result.cancelled {
        return;
    }
    let inputs = inputs_from_items(&result.items);
    result.candidates = Some(build_candidates_full(&inputs, master, opts, lang, name_lang, model, rules));
}

/// 走査結果を、候補生成の入力にする。
pub(super) fn inputs_from_items(items: &[ScanItem]) -> Vec<CandidateInput> {
    items
        .iter()
        .map(|it| CandidateInput {
            file_name: it.path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string(),
            format: it.format.clone(),
            info: match &it.info {
                InfoState::Found(i) => Some(i.clone()),
                _ => None,
            },
            meta: it.meta.clone(),
        })
        .collect()
}

/// 走査のモード。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum TagScanMode {
    /// 全ファイル走査: 処理済み・未処理に関わらず全ファイルを対象にする。
    #[default]
    Full,
    /// インクリメンタル走査: タグ抽出が未処理のファイルだけを対象にする。
    Incremental,
}

/// 初回ダイアログの選択。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IncrFirstChoice {
    /// 全ファイルを未処理として走査する。
    AllUnprocessed,
    /// タグが付いているファイルを処理済みとして扱い、残りを走査する（推奨）。
    SkipTagged,
}

/// インクリメンタル走査の件数の表示用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct IncrInfo {
    /// ボタンに出す件数。初回（スタンプ無し）は「タグ未付与のファイル数」（推奨の選択で走査される件数）、2回目以降は未処理の件数。
    pub count: usize,
    /// このフォルダにスタンプが1件も無い（初回）。
    pub first_run: bool,
    /// 対象の総数。
    pub total: usize,
    /// 対象のうち、すでにタグが付いている数（初回のときだけ数える。2回目以降は 0）。
    pub tagged: usize,
}

/// 件数の表示を作る。`stamps` が空なら初回として、タグ付き（`tagged_names`）を除いた数を `count` にする。
pub(super) fn incr_info(
    targets: &[PathBuf],
    stamps: &std::collections::HashMap<String, (i64, u64)>,
    tagged_names: &std::collections::HashSet<String>,
    stat: impl Fn(&Path) -> (i64, u64),
) -> IncrInfo {
    let total = targets.len();
    if stamps.is_empty() {
        let tagged = targets.iter().filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| tagged_names.contains(n))).count();
        return IncrInfo { count: total - tagged, first_run: true, total, tagged };
    }
    IncrInfo { count: pick_unprocessed(targets, stamps, stat).len(), first_run: false, total, tagged: 0 }
}

/// `targets` のうち、タグ抽出が未処理のものだけを返す（順序は保つ）。`stat` は（mtime, size）を返す。
/// スタンプが無い、または mtime・size が違うものが未処理。
pub(super) fn pick_unprocessed(targets: &[PathBuf], stamps: &std::collections::HashMap<String, (i64, u64)>, stat: impl Fn(&Path) -> (i64, u64)) -> Vec<PathBuf> {
    targets
        .iter()
        .filter(|p| {
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else { return true };
            let (mtime, size) = stat(p);
            crate::neko_dir::is_tag_scan_unprocessed(stamps, name, mtime, size)
        })
        .cloned()
        .collect()
}

/// 走査の結果と、処理済みとして扱ったファイルから、書くスタンプの一覧（名前, mtime, size）を作る。
/// mtime・size は走査で読む前の値。走査のあとに変わったファイルは、次回また未処理になる。
pub(super) fn stamp_rows(items: &[ScanItem], assumed: &[(String, i64, u64)]) -> Vec<(String, i64, u64)> {
    items
        .iter()
        .filter_map(|it| Some((it.path.file_name()?.to_str()?.to_owned(), it.mtime, it.size)))
        .chain(assumed.iter().cloned())
        .collect()
}

/// 走査中のジョブ（背景スレッド＋進捗＋キャンセル）。
pub(super) struct TagScanJob {
    total: usize,
    done: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<TagScanResult>,
}

impl TagScanJob {
    pub(super) fn spawn(
        dir: PathBuf,
        targets: Vec<PathBuf>,
        db: Option<Arc<Mutex<Database>>>,
        master: Vec<TagManagerCategoryUi>,
        opts: MatchOptions,
        lang: Lang,
        name_lang: Lang,
        model: Option<Arc<Model>>,
        rules: Arc<Vec<TagRule>>,
    ) -> Self {
        let done = Arc::new(AtomicUsize::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let total = targets.len();
        let (w_dir, w_done, w_cancel) = (dir.clone(), Arc::clone(&done), Arc::clone(&cancel));
        std::thread::spawn(move || {
            let t_scan = std::time::Instant::now();
            let (mut result, perfs) = run_scan_timed(w_dir, &targets, db.as_ref(), &w_done, &w_cancel);
            let scan_wall = t_scan.elapsed();
            let t_cand = std::time::Instant::now();
            attach_candidates(&mut result, &master, &opts, lang, name_lang, model.as_deref(), &rules);
            let cand_wall = result.candidates.as_ref().map(|_| t_cand.elapsed());
            if crate::config::log().perf {
                for line in tag_scan_perf::render(&perfs, scan_wall, cand_wall) {
                    eprintln!("{line}");
                }
            }
            // 受信側が破棄済み（アプリ終了）でもエラーは無視する。
            let _ = tx.send(result);
        });
        Self { total, done, cancel, rx }
    }

    fn progress(&self) -> (usize, usize) {
        (self.done.load(Ordering::Relaxed).min(self.total), self.total)
    }
}

/// 取得ボタンを押せる状態か（`can_start_tag_scan` の判定。仮想フォルダは条件に含まない）。
fn scan_allowed(running: bool, favorites: bool, similar: bool, search: bool, tag_search_tab: bool, has_targets: bool) -> bool {
    !running && !favorites && !similar && !search && !tag_search_tab && has_targets
}

impl NekoviewApp {
    /// 一括情報取得の対象（表示中の実フォルダ直下のアーカイブ。単体画像と無効アーカイブは除く）。
    pub(super) fn tag_scan_targets(&self) -> Vec<PathBuf> {
        self.archives
            .iter()
            .filter(|p| !self.raw_image_files.contains(*p) && !self.invalid_archives.contains(*p))
            .cloned()
            .collect()
    }

    /// 対象から外している件数（生画像ファイル, 無効と確定したアーカイブ）。`tag_scan_targets` の除外と同じ条件で数える。
    pub(super) fn tag_scan_excluded(&self) -> (usize, usize) {
        let raw = self.archives.iter().filter(|p| self.raw_image_files.contains(*p)).count();
        let invalid = self.archives.iter().filter(|p| !self.raw_image_files.contains(*p) && self.invalid_archives.contains(*p)).count();
        (raw, invalid)
    }

    /// ボタンを押せるか。フォルダ表示中（お気に入り・検索・類似・タグ検索を除く。仮想フォルダは対象）で、
    /// 対象があり、実行中でないとき。仮想フォルダは、開いたノードの実パスを実スキャンした一覧を出すので、
    /// 通常のフォルダと同じに扱える（仮想ルート `/` とリンク切れは一覧が空になり、対象なしで押せない）。
    pub(super) fn can_start_tag_scan(&self) -> bool {
        scan_allowed(
            self.tag_scan_job.is_some() || self.tag_trial_active,
            self.viewing_favorites.is_some(),
            self.viewing_similar.is_some(),
            self.viewing_search.is_some(),
            self.folder_pane_tab == super::FolderPaneTab::TagSearch,
            !self.tag_scan_targets().is_empty(),
        )
    }

    /// 入口メニュー・初回ダイアログに出す件数（メニューを開いたとき取り直す。開いている間は使い回す）。
    pub(super) fn tag_incr_info(&mut self) -> IncrInfo {
        if let Some(i) = self.tag_incr_info {
            return i;
        }
        let stamps = self.cache_db.as_ref().map(crate::neko_dir::read_tag_scan_stamps).unwrap_or_default();
        // タグ付きの判定は、初回（スタンプ無し）のときだけ要る。フォルダ丸ごと1回で読む。
        let tagged = match (stamps.is_empty(), self.spread_db.as_ref()) {
            (true, Some(db)) => crate::spread_state::list_dir_tagged_names(db, &self.current_dir),
            _ => Default::default(),
        };
        let info = incr_info(&self.tag_scan_targets(), &stamps, &tagged, |p| (crate::neko_dir::file_mtime(p), crate::neko_dir::file_size(p)));
        self.tag_incr_info = Some(info);
        info
    }

    /// インクリメンタル走査の対象（`tag_scan_targets` のうち、タグ抽出が未処理のもの）。
    pub(super) fn tag_incremental_targets(&self) -> Vec<PathBuf> {
        let stamps = self.cache_db.as_ref().map(crate::neko_dir::read_tag_scan_stamps).unwrap_or_default();
        pick_unprocessed(&self.tag_scan_targets(), &stamps, |p| (crate::neko_dir::file_mtime(p), crate::neko_dir::file_size(p)))
    }

    /// `tag_scan_mode_pending` のモードで、走査を始める（学習の案内を経由しても、押したボタンのモードで走る）。
    pub(super) fn start_tag_scan(&mut self) {
        if !self.can_start_tag_scan() {
            return;
        }
        let mode = self.tag_scan_mode_pending;
        let targets = match mode {
            TagScanMode::Full => self.tag_scan_targets(),
            TagScanMode::Incremental => self.tag_incremental_targets(),
        };
        // 初回ダイアログで「処理済みとして扱う」を選んだファイルは、対象から外す（インクリメンタルのときだけ）。
        let assumed = std::mem::take(&mut self.tag_scan_assumed_pending);
        let (targets, assumed) = match mode {
            TagScanMode::Full => (targets, Vec::new()),
            TagScanMode::Incremental => {
                let names: std::collections::HashSet<&str> = assumed.iter().map(|(n, _, _)| n.as_str()).collect();
                let rest: Vec<PathBuf> = targets.into_iter().filter(|p| !p.file_name().and_then(|n| n.to_str()).is_some_and(|n| names.contains(n))).collect();
                (rest, assumed)
            }
        };
        if targets.is_empty() {
            // 走査するファイルが残らない（全部がタグ付き）。確定を待たず、処理済みの記録だけ書く。
            if !assumed.is_empty() {
                if let Some(db) = self.cache_db.as_ref() {
                    crate::neko_dir::write_tag_scan_stamps(db, &assumed);
                }
                self.tag_incr_info = None;
                self.set_toast(ctext::incr_first_all_tagged_toast(assumed.len()));
            }
            return;
        }
        self.tag_scan_mode = mode;
        self.tag_scan_assumed = assumed;
        self.tag_scan_result = None;
        self.tag_scan_job = Some(TagScanJob::spawn(
            self.current_dir.clone(),
            targets,
            self.spread_db.clone(),
            self.tag_manager_categories.clone(),
            self.config.tag_match,
            i18n::t(),
            self.config.tag_register_name.name_lang(i18n::t()),
            self.active_tag_model(),
            Arc::new(self.tag_rules.rules.clone()),
        ));
    }

    /// 完了を確認する（毎フレーム呼んでよい）。完了したら結果を保持し、件数をトーストで知らせる。
    pub(super) fn poll_tag_scan(&mut self) {
        let Some(job) = self.tag_scan_job.as_ref() else { return };
        let result = match job.rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.tag_scan_job = None;
                return;
            }
        };
        self.tag_scan_job = None;
        // 初回ダイアログで処理済みとして扱ったファイル（この走査の分）。候補があるときだけ、確定まで持ち越す。
        let assumed = std::mem::take(&mut self.tag_scan_assumed);
        // 走査で分かった詳細・ページ数はキャッシュに書く（別フォルダへ移っていても、そのフォルダの分は有効）。
        self.record_scan_meta(&result);
        // 走査中に別フォルダへ移っていたら、結果は捨てる（別フォルダのタグ候補になってしまうため）。
        if result.dir != self.current_dir {
            return;
        }
        if result.cancelled {
            self.set_toast(i18n::render(|t| t.tag_scan_cancelled(result.items.len(), result.total).to_string()));
        } else {
            // 上限（カテゴリごとの新規要素数）を超えていても、結果は捨てない。確認ウィンドウの上で、拡張するか維持（切り捨て）かを選ぶ。
            let (found, absent, other) = result.info_counts();
            let mut text = i18n::render(|t| t.tag_scan_done(result.items.len(), found, absent, other).to_string());
            if let Some(set) = &result.candidates {
                let c = |r: Role| set.count_by_role(r);
                text.push('\n');
                text.push_str(&i18n::render(|t| t.tag_candidates_summary(
                    [c(Role::Format), c(Role::Main), c(Role::Language), c(Role::Event), c(Role::Author), c(Role::Group)],
                    (set.limits.window1_new, set.limits.window2_new),
                ).to_string()));
            }
            self.set_toast(text);
            // 候補が1件も無い走査は、確定する試用が生まれない。ここで、対象のファイルを処理済みにする（そうしないと、増分の件数が減らない）。
            if result.candidates.as_ref().is_none_or(|s| s.candidates.is_empty()) {
                self.write_tag_scan_stamps_for(&result.dir, &stamp_rows(&result.items, &assumed));
            } else {
                // 候補があるときは、適用→試用の確定まで持ち越す（破棄・キャンセルでは書かない）。
                self.tag_scan_assumed = assumed;
            }
            // 候補があれば、確認ウィンドウ（1枚目）を開く。
            if let Some(set) = result.candidates.clone() {
                let inputs = inputs_from_items(&result.items);
                let paths = result.items.iter().map(|i| i.path.clone()).collect();
                let t_open = std::time::Instant::now();
                self.open_tag_confirm(set, inputs, paths, self.tag_manager_categories.clone());
                crate::log_perf!("[perf/tag-scan] open_tag_confirm(UIスレッド)={:.1}ms", t_open.elapsed().as_secs_f64() * 1000.0);
            }
            self.tag_scan_result = Some(result);
        }
    }

    /// `dir` の cache.redb へ、タグ抽出の処理済みスタンプを書く（表示中のフォルダなら開いているDB、違えば開いて書く）。
    pub(super) fn write_tag_scan_stamps_for(&mut self, dir: &Path, rows: &[(String, i64, u64)]) {
        if rows.is_empty() {
            return;
        }
        let db = if dir == self.current_dir {
            self.cache_db.clone()
        } else {
            crate::neko_dir::neko_dir_for(dir, &self.config).and_then(|nd| crate::neko_dir::open_cache_db(&nd, dir))
        };
        if let Some(db) = db {
            crate::neko_dir::write_tag_scan_stamps(&db, rows);
        }
        self.tag_incr_info = None;
    }

    /// 走査結果の詳細・ページ数を、そのフォルダの cache.redb に一括で書く（リストの列がすぐ埋まる）。
    /// 書けなくても走査の結果は使う。ビューアーで数えた確かな値は残す（`neko_dir::merge_archive_meta_batch`）。
    fn record_scan_meta(&mut self, result: &TagScanResult) {
        let rows: Vec<crate::neko_dir::ArchiveMetaWrite> = result
            .items
            .iter()
            .filter_map(|it| {
                let filename = it.path.file_name()?.to_str()?.to_owned();
                Some(crate::neko_dir::ArchiveMetaWrite {
                    filename,
                    mtime: it.mtime,
                    size: it.size,
                    page_count: it.page_count,
                    detail: it.detail,
                    rating: it.rating,
                })
            })
            .collect();
        if rows.is_empty() {
            return;
        }
        let dir = &result.dir;
        let db = if *dir == self.current_dir {
            self.cache_db.clone()
        } else {
            crate::neko_dir::neko_dir_for(dir, &self.config).and_then(|nd| crate::neko_dir::open_cache_db(&nd, dir))
        };
        let Some(db) = db else { return };
        crate::neko_dir::merge_archive_meta_batch(&db, &rows);
        self.archive_info.invalidate_dir(dir);
    }

    /// 走査中の進捗オーバーレイ（背後のマウス入力を遮断する。キャンセルボタン付き）。
    pub(super) fn draw_tag_scan_overlay(&mut self, ctx: &egui::Context) {
        let Some(job) = self.tag_scan_job.as_ref() else { return };
        let (done, total) = job.progress();
        let fraction = if total == 0 { 0.0 } else { done as f32 / total as f32 };
        let mut cancel_clicked = false;
        self.explorer_modal(ctx, "tag_scan_progress").show(ctx, |ui| {
            ui.set_width(320.0);
            ui.vertical_centered(|ui| {
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .desired_width(280.0)
                        .text(i18n::render(|t| t.tag_scan_progress(done, total).to_string())),
                );
                ui.add_space(12.0);
                if ui.button(i18n::render(|t| t.archive_open_cancel().to_string())).clicked() {
                    cancel_clicked = true;
                }
            });
        });
        if cancel_clicked {
            job.cancel.store(true, Ordering::Relaxed);
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn scan_button_rules() {
        // 通常のフォルダ（仮想フォルダも、実パスの一覧なので同じ）。
        assert!(scan_allowed(false, false, false, false, false, true));
        // 対象なし（仮想ルート・リンク切れ・アーカイブの無いフォルダ）。
        assert!(!scan_allowed(false, false, false, false, false, false));
        // 実行中、お気に入り・類似・検索の一覧、タグ検索タブ。
        assert!(!scan_allowed(true, false, false, false, false, true));
        assert!(!scan_allowed(false, true, false, false, false, true));
        assert!(!scan_allowed(false, false, true, false, false, true));
        assert!(!scan_allowed(false, false, false, true, false, true));
        assert!(!scan_allowed(false, false, false, false, true, true));
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("nekoviewer_tag_scan_{}_{}_{}", std::process::id(), nonce, tag));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_zip(dir: &Path, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let path = dir.join(name);
        let mut w = ::zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for (n, d) in files {
            w.start_file(*n, ::zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(d).unwrap();
        }
        w.finish().unwrap();
        path
    }

    fn run(dir: &Path, targets: &[PathBuf]) -> TagScanResult {
        run_scan(dir.to_path_buf(), targets, None, &AtomicUsize::new(0), &AtomicBool::new(false))
    }

    #[test]
    fn incr_info_counts_untagged_on_first_run_and_unprocessed_afterwards() {
        // 全1000件のうち750件にタグ付き、スタンプ無し（旧DB）。
        let targets: Vec<PathBuf> = (0..1000).map(|i| PathBuf::from(format!("/x/{i}.zip"))).collect();
        let tagged: std::collections::HashSet<String> = (0..750).map(|i| format!("{i}.zip")).collect();
        let stat = |_: &Path| (1, 1);
        let first = incr_info(&targets, &Default::default(), &tagged, stat);
        assert_eq!(first, IncrInfo { count: 250, first_run: true, total: 1000, tagged: 750 });
        // 全部タグ付きなら0件（押せない）。
        let all: std::collections::HashSet<String> = (0..1000).map(|i| format!("{i}.zip")).collect();
        assert_eq!(incr_info(&targets, &Default::default(), &all, stat).count, 0);
        // スタンプがあれば、タグ付きは数えず、スタンプ基準の未処理数。
        let mut stamps = std::collections::HashMap::new();
        for i in 0..970 {
            stamps.insert(format!("{i}.zip"), (1, 1));
        }
        let later = incr_info(&targets, &stamps, &tagged, stat);
        assert_eq!(later, IncrInfo { count: 30, first_run: false, total: 1000, tagged: 0 });
    }

    #[test]
    fn list_dir_tagged_names_reads_a_whole_folder_at_once() {
        let root = temp_dir("tagged_names");
        let db = crate::spread_state::open_spread_db(&root).unwrap();
        for (name, n) in [("tagged.zip", 3000u32), ("untagged.zip", 3100), ("cleared.zip", 3200)] {
            std::fs::write(root.join(name), (0..n).map(|i| (i % 251) as u8).collect::<Vec<u8>>()).unwrap();
            crate::file_identity::ensure_record(&db, &root, name).unwrap();
        }
        assert!(crate::spread_state::write_archive_tags(&db, &root, "tagged.zip", &[7]));
        assert!(crate::spread_state::write_archive_tags(&db, &root, "cleared.zip", &[5]));
        assert!(crate::spread_state::write_archive_tags(&db, &root, "cleared.zip", &[]));
        let names = crate::spread_state::list_dir_tagged_names(&db, &root);
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(names.contains("tagged.zip"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stamp_rows_cover_scanned_items_and_assumed_files() {
        let dir = temp_dir("stamp_rows");
        let a = write_zip(&dir, "a.zip", &[("0001.jpg", b"x")]);
        let b = write_zip(&dir, "b.zip", &[("0001.jpg", b"yy")]);
        let r = run(&dir, &[a.clone(), b]);
        let assumed = vec![("tagged.zip".to_string(), 7, 8)];
        let rows = stamp_rows(&r.items, &assumed);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], ("a.zip".to_string(), crate::neko_dir::file_mtime(&a), crate::neko_dir::file_size(&a)));
        assert_eq!(rows[2], ("tagged.zip".to_string(), 7, 8));
        // 書いたスタンプで、同じファイルは未処理でなくなる。
        let db_dir = dir.join("db");
        let db = crate::neko_dir::open_cache_db(&db_dir, &dir).unwrap();
        crate::neko_dir::write_tag_scan_stamps(&db, &rows);
        let stamps = crate::neko_dir::read_tag_scan_stamps(&db);
        let stat = |p: &Path| (crate::neko_dir::file_mtime(p), crate::neko_dir::file_size(p));
        assert!(pick_unprocessed(&[a.clone()], &stamps, stat).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pick_unprocessed_keeps_only_files_without_a_current_stamp() {
        let mut stamps = std::collections::HashMap::new();
        stamps.insert("done.zip".to_string(), (100, 10));
        stamps.insert("changed.zip".to_string(), (100, 10));
        let targets: Vec<PathBuf> = ["done.zip", "changed.zip", "new.zip"].iter().map(|n| PathBuf::from("/x").join(n)).collect();
        let stat = |p: &Path| match p.file_name().and_then(|n| n.to_str()) {
            Some("changed.zip") => (101, 10),
            _ => (100, 10),
        };
        let got = pick_unprocessed(&targets, &stamps, stat);
        let names: Vec<_> = got.iter().filter_map(|p| p.file_name().and_then(|n| n.to_str())).collect();
        assert_eq!(names, ["changed.zip", "new.zip"], "スタンプ済みで現物と同じものは除き、変更・新規は残す");
        // スタンプが1件も無ければ全部が未処理。
        assert_eq!(pick_unprocessed(&targets, &Default::default(), stat).len(), 3);
    }

    #[test]
    fn scan_collects_format_info_and_marks_inapplicable_files() {
        let dir = temp_dir("collect");
        let with_info = write_zip(
            &dir,
            "(C105) [Hawk Bit (Kouji)] T [日本語].zip",
            &[("0001.jpg", b"x"), ("info.txt", "Title line\nCategory: Doujinshi\nLanguage: Japanese\n".as_bytes())],
        );
        let no_info = write_zip(&dir, "plain.CBZ", &[("0001.jpg", b"x")]);
        let not_zip = dir.join("broken.zip");
        std::fs::write(&not_zip, b"this is not a zip").unwrap();
        let book = dir.join("book_dir");
        std::fs::create_dir_all(&book).unwrap();
        let missing = dir.join("gone.cbz");

        let r = run(&dir, &[with_info.clone(), no_info.clone(), not_zip.clone(), book.clone(), missing.clone()]);
        assert!(!r.cancelled);
        assert_eq!(r.total, 5);
        assert_eq!(r.items.len(), 5, "順序と件数を保つ");
        assert_eq!(r.items[0].path, with_info);
        assert_eq!(r.items[0].format, Some(FormatTag::Extension("zip".into())));
        match &r.items[0].info {
            InfoState::Found(i) => {
                assert_eq!(i.category.as_deref(), Some("Doujinshi"));
                assert_eq!(i.info_language(), Some("日本語"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(r.items[1].format, Some(FormatTag::Extension("cbz".into())));
        assert_eq!(r.items[1].info, InfoState::Absent);
        assert_eq!(r.items[2].info, InfoState::NotApplicable, "zipとして開けない");
        assert_eq!(r.items[3].format, Some(FormatTag::Folder));
        assert_eq!(r.items[3].info, InfoState::NotApplicable);
        assert_eq!(r.items[4].info, InfoState::NotApplicable, "存在しないファイルでも落ちない");
        assert_eq!(r.info_counts(), (1, 1, 3));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_records_detail_kinds_page_count_and_stamp() {
        use crate::fs::archive::meta::DetailKinds;
        use crate::neko_dir::DetailFlag;
        let dir = temp_dir("detail");
        let rich = write_zip(
            &dir,
            "rich.zip",
            &[("1.jpg", b"x"), ("2.png", b"x"), ("meta.json", br#"{"tags":[]}"#), ("info.txt", b"T\nCategory: Manga\n")],
        );
        let plain = write_zip(&dir, "plain.zip", &[("1.jpg", b"x")]);
        let broken = dir.join("broken.zip");
        std::fs::write(&broken, b"not a zip").unwrap();
        let book = dir.join("book");
        std::fs::create_dir_all(&book).unwrap();
        let r = run(&dir, &[rich.clone(), plain.clone(), broken.clone(), book.clone()]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(r.items[0].detail, DetailFlag::Checked(DetailKinds { xml: false, json: true, txt: true }));
        assert_eq!(r.items[0].page_count, Some(2));
        assert_eq!(r.items[1].detail, DetailFlag::Checked(DetailKinds::default()), "確認済みで無し");
        assert_eq!(r.items[2].detail, DetailFlag::Unknown, "壊れたzipは未確認のまま（N/Aにしない）");
        assert_eq!(r.items[3].detail, DetailFlag::NotApplicable, "フォルダは対応外");
        assert_eq!(r.items[3].page_count, None);
        assert!(r.items[0].mtime > 0 && r.items[0].size > 0);
        // 公開評価: info.txt に Rating 行が無ければ「確認済みで無し」、壊れたzipとフォルダは未確認。
        assert_eq!(r.items[0].rating, crate::neko_dir::SourceRating::None);
        assert_eq!(r.items[1].rating, crate::neko_dir::SourceRating::None);
        assert_eq!(r.items[2].rating, crate::neko_dir::SourceRating::Unknown);
        assert_eq!(r.items[3].rating, crate::neko_dir::SourceRating::Unknown);
    }

    #[test]
    fn scan_reads_the_source_rating_from_info_txt() {
        let dir = temp_dir("rating");
        let rated = write_zip(&dir, "rated.zip", &[("1.jpg", b"x"), ("info.txt", b"T\nFavorited: 442 times\nRating: 4.82\n")]);
        let r = run(&dir, &[rated]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(r.items[0].rating, crate::neko_dir::SourceRating::Value(482));
    }

    #[test]
    fn scan_reports_progress_and_stops_on_cancel() {
        let dir = temp_dir("cancel");
        let targets: Vec<PathBuf> = (0..5).map(|i| write_zip(&dir, &format!("{i}.zip"), &[("a.jpg", b"x")])).collect();
        let done = AtomicUsize::new(0);
        let r = run_scan(dir.clone(), &targets, None, &done, &AtomicBool::new(false));
        assert_eq!((done.load(Ordering::Relaxed), r.items.len()), (5, 5));

        let done = AtomicUsize::new(0);
        let cancel = AtomicBool::new(true);
        let r = run_scan(dir.clone(), &targets, None, &done, &cancel);
        assert!(r.cancelled);
        assert!(r.items.is_empty());
        assert_eq!((done.load(Ordering::Relaxed), r.total), (0, 5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_reads_existing_tags_from_the_spread_db() {
        let root = temp_dir("tags");
        let db = crate::spread_state::open_spread_db(&root).unwrap();
        let tagged = root.join("tagged.zip");
        std::fs::write(&tagged, (0..3000u32).map(|i| (i % 251) as u8).collect::<Vec<u8>>()).unwrap();
        crate::file_identity::ensure_record(&db, &root, "tagged.zip").unwrap();
        assert!(crate::spread_state::write_archive_tags(&db, &root, "tagged.zip", &[7, 9]));
        let untagged = root.join("untagged.zip");
        std::fs::write(&untagged, (0..3100u32).map(|i| (i % 249) as u8).collect::<Vec<u8>>()).unwrap();
        crate::file_identity::ensure_record(&db, &root, "untagged.zip").unwrap();

        let r = run_scan(root.clone(), &[tagged, untagged], Some(&db), &AtomicUsize::new(0), &AtomicBool::new(false));
        assert_eq!(r.items[0].existing_tags, vec![7, 9]);
        assert!(r.items[1].existing_tags.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 目視用: `NEKO_SCAN_DIR` のフォルダを走査して、候補の一覧を表示する
    /// （`NEKO_SCAN_DIR=<dir> cargo test dump_candidates_for_dir -- --ignored --nocapture`）。
    /// マスターは、初期状態（メインカテゴリ＋アーカイブ形式）に、作者「Kouji」・グループ「Hawk Bit」・言語「日本語」を足したもの。
    #[test]
    #[ignore]
    fn dump_candidates_for_dir() {
        use crate::tag_master::TagMaster;
        let Ok(dir) = std::env::var("NEKO_SCAN_DIR") else { return };
        let dir = PathBuf::from(dir);
        let mut targets: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
        targets.sort();
        let r = run_scan(dir.clone(), &targets, None, &AtomicUsize::new(0), &AtomicBool::new(false));
        let (mut cats, mut next) = crate::tag_manager::default_state();
        let mut m = TagMaster::new(&mut cats, &mut next);
        m.ensure_system_categories();
        for (name, el) in [("作者", "Kouji"), ("グループ", "Hawk Bit"), ("言語", "日本語")] {
            let c = m.add_category(name.to_string(), false, None);
            m.push_element(c, el);
        }
        let mut result = r;
        attach_candidates(&mut result, &cats, &MatchOptions::default(), Lang::Japanese, Lang::Japanese, None, &[]);
        let set = result.candidates.unwrap();
        println!("files={} with_info={} limits={:?}", set.file_count, set.files_with_info, set.limits);
        for c in &set.candidates {
            println!(
                "{:?} {:?} files={} choice={:?} unconfirmed={} cluster={} suggestions={:?}",
                c.role, c.name, c.files.len(), c.choice, c.unconfirmed, c.cluster,
                c.suggestions.iter().map(|s| format!("{}:{}%", s.name, s.score)).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn job_uses_the_learned_model_for_roles_when_given() {
        use crate::tag_corpus::{CorpusEntry, Label};
        use crate::tag_learning::LearnedSet;
        // 「外側が作者・内側がサークル」の流儀を学習したモデルを渡すと、モデルなしとは逆の向きになる。
        let pairs = [("Aoi", "Blue Moon"), ("Bell", "Red Sun"), ("Cato", "Green Hill"), ("Dune", "Gray Sea"), ("Echo", "Pink Sky"), ("Fumi", "Gold Sand")];
        let entries: Vec<CorpusEntry> = pairs
            .iter()
            .map(|(a, c)| CorpusEntry {
                file_name: format!("[{a} ({c})] T.zip"),
                labels: vec![(Label::Author, a.to_string()), (Label::Group, c.to_string())],
                hard: false,
            })
            .collect();
        let model = Arc::new(crate::tag_model::Model::train(&LearnedSet { version: 1, entries }.training_data(&MatchOptions::default())).unwrap());
        let dir = temp_dir("job_model");
        let t = write_zip(&dir, "[Kai (Rock Fall)] Book.zip", &[("x.txt", b"x")]);
        let run = |m: Option<Arc<crate::tag_model::Model>>| {
            let job = TagScanJob::spawn(dir.clone(), vec![t.clone()], None, Vec::new(), MatchOptions::default(), Lang::Japanese, Lang::Japanese, m, Arc::new(Vec::new()));
            let mut got = None;
            for _ in 0..300 {
                if let Ok(r) = job.rx.try_recv() {
                    got = Some(r);
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            got.expect("結果が届く").candidates.expect("候補まで作られる")
        };
        let role_of = |set: &CandidateSet, name: &str| set.candidates.iter().find(|c| c.name == name).unwrap().role;
        let plain = run(None);
        assert_eq!((role_of(&plain, "Kai"), role_of(&plain, "Rock Fall")), (Role::Group, Role::Author), "モデルなしは外側=グループ");
        let learned = run(Some(model));
        assert_eq!((role_of(&learned, "Kai"), role_of(&learned, "Rock Fall")), (Role::Author, Role::Group), "学習後は外側=作者");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn job_runs_on_a_thread_and_delivers_the_result() {
        let dir = temp_dir("job");
        let t = write_zip(&dir, "a.zip", &[("info.txt", b"Category: Manga")]);
        let job = TagScanJob::spawn(dir.clone(), vec![t], None, Vec::new(), MatchOptions::default(), Lang::Japanese, Lang::Japanese, None, Arc::new(Vec::new()));
        let mut got = None;
        for _ in 0..300 {
            if let Ok(r) = job.rx.try_recv() {
                got = Some(r);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let r = got.expect("結果が届く");
        assert_eq!(r.info_counts(), (1, 0, 0));
        let set = r.candidates.as_ref().expect("候補まで作られる");
        assert_eq!(set.count_by_role(Role::Main), 1, "info.txt の Category=Manga");
        assert_eq!(set.count_by_role(Role::Format), 1);
        assert_eq!(job.progress(), (1, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_reads_comic_info_and_meta_json_together_with_info_txt() {
        let dir = temp_dir("scan_meta");
        let both = write_zip(
            &dir,
            "a.zip",
            &[
                ("info.txt", b"Title\n\nCategory: Doujinshi\n"),
                ("ComicInfo.xml", b"<ComicInfo><Writer>kirome</Writer><Year>2023</Year><Month>12</Month></ComicInfo>"),
                ("meta.json", br#"{"tags":[{"type":"artist","name":"kayumidome"},{"type":"tag","name":"elf"}]}"#),
            ],
        );
        let only_info = write_zip(&dir, "b.zip", &[("info.txt", b"Title\n")]);
        let none = write_zip(&dir, "c.zip", &[("001.jpg", b"img")]);
        let broken_json = write_zip(&dir, "d.zip", &[("meta.json", b"{broken")]);
        let r = run(&dir, &[both, only_info, none, broken_json]);
        assert_eq!(r.info_counts(), (2, 2, 0));
        let m = r.items[0].meta.as_ref().expect("XML と JSON の両方");
        assert!(m.has_xml() && m.has_json());
        assert_eq!(m.comic.as_ref().unwrap().writers, vec!["kirome"]);
        assert_eq!(m.json.as_ref().unwrap().artists, vec!["kayumidome"]);
        assert!(r.items[1].meta.is_none() && r.items[2].meta.is_none(), "付属データが無ければ None");
        assert!(r.items[3].meta.is_none(), "壊れた meta.json は無し扱い（走査は止めない）");
        assert_eq!(r.meta_counts(), (1, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scanned_comic_info_reaches_the_candidates() {
        let dir = temp_dir("scan_meta_cands");
        let z = write_zip(&dir, "[Kirome] Elf Mama-San no manga.zip", &[("ComicInfo.xml", b"<ComicInfo><Writer>kirome</Writer><LanguageISO>ja</LanguageISO></ComicInfo>")]);
        let r = run(&dir, &[z]);
        let set = crate::tag_candidates::build_candidates(&inputs_from_items(&r.items), &[], &MatchOptions::default(), Lang::Japanese);
        let a = set.candidates.iter().find(|c| c.role == Role::Author).unwrap();
        assert!(!a.unconfirmed, "XML の Writer で、単独の括弧が作者に確定する");
        assert!(set.candidates.iter().any(|c| c.role == Role::Language && c.name == "日本語"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

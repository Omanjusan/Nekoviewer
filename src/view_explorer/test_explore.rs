//! 自動テスト用（Cargo feature `test-control`）: エクスプローラー側の操作と、検索まわりの状態ダンプ。
//! 制御口の仕様は `test_control.rs`、E2E は `tests/search_e2e.rs`。通常ビルドには入らない。

use redb::ReadableDatabase;

use crate::controller::ThumbnailSaveAction;
use crate::test_control::{ExploreCmd, TabArg};

use super::dup_marker_ui::SimilarEntryRequest;
use super::{DirectoryNavigationSource, FolderPaneTab, NekoviewApp, SearchMode};

impl NekoviewApp {
    /// 制御口のコマンドを、画面の操作と同じ関数を通して実行する。
    pub fn test_explore_cmd(&mut self, cmd: ExploreCmd) {
        match cmd {
            ExploreCmd::Open(path) => self.navigate_to(path, DirectoryNavigationSource::Tree),
            ExploreCmd::Tab(tab) => {
                let tab = match tab {
                    TabArg::Real => FolderPaneTab::RealTree,
                    TabArg::Favorites => FolderPaneTab::Favorites,
                    TabArg::Search => FolderPaneTab::Search,
                    TabArg::Virtual => FolderPaneTab::VirtualFolders,
                    TabArg::Tag => FolderPaneTab::TagSearch,
                };
                self.switch_folder_tab(tab);
            }
            ExploreCmd::SearchMode(new) => {
                self.set_search_mode(if new { SearchMode::New } else { SearchMode::Legacy });
            }
            ExploreCmd::SearchText(text) => self.search_form.new_text = text,
            ExploreCmd::SearchSize { min, max } => {
                self.search_form.new_size_min_mb = min;
                self.search_form.new_size_max_mb = max;
            }
            ExploreCmd::SearchStart => match self.search_form.mode {
                SearchMode::New => self.start_new_search(None),
                SearchMode::Legacy => {
                    let ctx = self.egui_ctx.clone();
                    self.start_search(&ctx, None);
                }
            },
            ExploreCmd::SearchCancel => self.cancel_new_search(),
            ExploreCmd::SearchNotice => self.search_notice_open = true,
            ExploreCmd::GotoReal(idx) => {
                if let Some(file) = self.archives.get(idx).cloned() {
                    self.open_file_location_in_folders_tab(file);
                }
            }
            ExploreCmd::SimThreshold(pct) => self.sim_threshold_pct = pct,
            ExploreCmd::VirtualAdd(path) => {
                if let Some(db) = self.spread_db.clone() {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    // 同じ親の下に同じ実フォルダは登録できない。すでに登録があれば、その子として足す
                    // （同じ実フォルダを登録した仮想ノードが複数ある状態を作るため）。
                    let existing = crate::virtual_folders::list_nodes(&db);
                    let parent = existing.iter().find(|n| n.real_path == path).map_or(crate::virtual_folders::ROOT_ID, |n| n.id);
                    let _ = crate::virtual_folders::add_node(&db, parent, &path, &name);
                    self.virtual_lookup_loaded = false;
                }
            }
            ExploreCmd::GotoVirtual { idx, pick } => {
                if let Some(file) = self.archives.get(idx).cloned() {
                    self.start_goto_virtual(file, egui::pos2(100.0, 100.0));
                    if let Some(n) = pick {
                        let chosen = self.goto_virtual_menu.as_ref().and_then(|m| m.entries.get(n).map(|e| (e.0, m.file.clone())));
                        if let Some((id, file)) = chosen {
                            self.open_file_location_in_virtual_tab(id, file);
                        }
                    }
                }
            }
            ExploreCmd::ListMode(list) => {
                self.view_mode.mode = if list { super::view_mode::ViewMode::List } else { super::view_mode::ViewMode::Card };
            }
            ExploreCmd::SearchSelect(idx) => self.select_search_history(idx),
            ExploreCmd::LookAlike(idx) => {
                self.pending_similar_entry = self.test_file_id(idx).map(|(path, id)| SimilarEntryRequest::LookAlike { path, id });
            }
            ExploreCmd::SameContent(idx) => {
                self.pending_similar_entry = self.test_file_id(idx).map(|(path, id)| SimilarEntryRequest::SameContent { path, id });
            }
            ExploreCmd::OpenFile(idx) => {
                if let Some(path) = self.archives.get(idx).cloned() {
                    self.start_archive_open(path);
                }
            }
            ExploreCmd::FavoriteAdd(idx) => {
                if let (Some(db), Some((dir, name))) = (self.spread_db.clone(), self.test_dir_and_name(idx)) {
                    crate::favorites::set_membership(&db, &dir, &name, &[]);
                }
            }
            ExploreCmd::TagAdd(idx) => {
                if let (Some(db), Some((dir, name)), Some(id)) = (self.spread_db.clone(), self.test_dir_and_name(idx), self.test_tag_id()) {
                    crate::spread_state::write_archive_tags(&db, &dir, &name, &[id]);
                }
            }
            ExploreCmd::TagSearch => self.tag_search_pending = self.test_tag_id(),
            ExploreCmd::TrialSeed => {
                let stamps = self
                    .archives
                    .iter()
                    .filter_map(|p| Some((p.file_name()?.to_str()?.to_owned(), crate::neko_dir::file_mtime(p), crate::neko_dir::file_size(p))))
                    .collect();
                let root = self.config.config_root.clone();
                let record = crate::tag_trial::TrialRecord { files: Vec::new(), stamp_dir: Some(self.current_dir.clone()), stamps };
                crate::tag_manager::save_slot(&root, crate::tag_manager::Slot::Trial, &self.tag_manager_categories, self.tag_manager_next_tier_id);
                self.tag_trial_active = record.save(&root);
            }
            ExploreCmd::TrialConfirm => self.confirm_tag_trial(),
            ExploreCmd::ThumbRegister(None) => self.handle_thumbnail_save_action(ThumbnailSaveAction::Disable),
            ExploreCmd::ThumbRegister(Some(n)) => {
                let entry = self.viewer.lock().unwrap().as_ref().and_then(|v| v.entries().get(n).map(|e| e.entry_name.clone()));
                if let Some(entry_name) = entry {
                    let selection = crate::spread_state::ThumbnailSelection { entry_name, source_kind: crate::spread_state::ThumbnailSourceKind::Full };
                    self.handle_thumbnail_save_action(ThumbnailSaveAction::Enable { selection });
                }
            }
        }
    }

    /// 一覧の idx 番目のフォルダとファイル名。
    fn test_dir_and_name(&self, idx: usize) -> Option<(std::path::PathBuf, String)> {
        let path = self.archives.get(idx)?;
        Some((path.parent()?.to_path_buf(), path.file_name()?.to_str()?.to_owned()))
    }

    /// 一覧の idx 番目のパスとファイルID（マーカーのアイコンを押したときと同じ引き方）。
    fn test_file_id(&self, idx: usize) -> Option<(std::path::PathBuf, u64)> {
        let (dir, name) = self.test_dir_and_name(idx)?;
        let rec = crate::file_identity::lookup(self.spread_db.as_ref()?, &crate::spread_state::make_key(&dir, &name))?;
        Some((self.archives.get(idx)?.clone(), rec.id))
    }

    /// テストで使うタグの要素（マスターの先頭）。
    fn test_tag_id(&self) -> Option<u64> {
        self.tag_manager_categories.iter().flat_map(|c| &c.tiers).find(|t| t.element.is_some()).map(|t| t.id)
    }

    /// リストのページ数・詳細列に出る値: {フルパス: {pages, kinds}}（記録が無い行は null）。
    /// 読み込みが列のキャッシュを埋めるので、列を描くリスト表示のときだけ出す（カードでは null。画面の動きを変えないため）。
    fn test_list_info_json(&self) -> serde_json::Value {
        if self.view_mode.mode != super::view_mode::ViewMode::List {
            return serde_json::Value::Null;
        }
        self.archives
            .iter()
            .map(|p| {
                let info = std::fs::metadata(p).ok().and_then(|m| self.fresh_archive_info(p, m.modified().ok(), m.len()));
                let value = info.map(|i| serde_json::json!({"pages": i.page_count, "detail": format!("{:?}", i.detail)}));
                (p.display().to_string(), value.unwrap_or_default())
            })
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    /// 現在のフォルダの、タグ抽出の処理済みスタンプの件数（画面が持つDBの参照に頼らず、直接開いて読む）。
    fn test_tag_stamps(&self) -> Option<usize> {
        let nd = crate::neko_dir::neko_dir_for(&self.current_dir, &self.config)?;
        let db = crate::neko_dir::open_cache_db_if_exists(&nd, &self.current_dir)?;
        Some(crate::neko_dir::read_tag_scan_stamps(&db).len())
    }

    /// 検索タブ・履歴・台帳の状態（`dump.json` の `search`）。
    pub fn test_search_json(&self) -> serde_json::Value {
        let tab = match self.folder_pane_tab {
            FolderPaneTab::RealTree => "real",
            FolderPaneTab::Favorites => "favorites",
            FolderPaneTab::Search => "search",
            FolderPaneTab::VirtualFolders => "virtual",
            FolderPaneTab::TagSearch => "tag",
        };
        let history: Vec<serde_json::Value> = self
            .search_history
            .iter()
            .map(|e| {
                serde_json::json!({
                    "label": e.label,
                    "hits": e.hits.len(),
                    "running": e.running,
                    "restored": e.restored,
                    "saved_at": e.saved_at,
                    "cancelled": e.cancelled,
                    "unconfirmed": e.unconfirmed,
                    "mode": if e.form.mode == SearchMode::New { "new" } else { "legacy" },
                    "progress": e.progress.map(|(n, t)| serde_json::json!([n, t])),
                })
            })
            .collect();
        let ledger_total = self.spread_db.as_ref().and_then(|db| {
            let guard = db.lock().ok()?;
            let tx = guard.begin_read().ok()?;
            Some(crate::file_identity::record_count_tx(&tx))
        });
        serde_json::json!({
            "tab": tab,
            "mode": if self.search_form.mode == SearchMode::New { "new" } else { "legacy" },
            "scan_state": match &self.scan_state {
                super::ScanState::Idle => "idle",
                super::ScanState::Loading { .. } => "loading",
                super::ScanState::Done => "done",
            },
            "loading_shown": self.scan_loading_visible(),
            "form_text": self.search_form.new_text,
            // 保存済みのハッシュの行数（「？」の照合の相手の全体）
            "hash_rows": self.spread_db.as_ref().map(|db| crate::thumb_hash_store::all_rows(db).len()),
            // 検索結果（新モード）で「？」が出るファイル: {フルパス: {pct, count, dismissed}}
            "cross_sims": self
                .archives
                .iter()
                .filter_map(|p| {
                    let id = self.cross_hit_ids.get(p)?;
                    let info = self.sim_cross_summary(*id)?;
                    Some((p.display().to_string(), serde_json::json!({"pct": info.pct, "count": info.count, "dismissed": info.dismissed})))
                })
                .collect::<std::collections::BTreeMap<_, _>>(),
            "sim_inflight": self.sim_cross.inflight.len(),
            "sim_done": self.sim_cross.done.len(),
            // 現在のフォルダ表示の重複マーカーの件数（遡及検出が済んだかの目安）
            "dir_markers": self.dir_markers.len(),
            // 検索結果（新モード）で、重複マーカーのアイコンが出るファイル: {ファイル名: アイコン名}
            "cross_markers": self
                .archives
                .iter()
                .filter_map(|p| {
                    let icon = self.cross_marker_icon(p)?;
                    Some((p.display().to_string(), format!("{icon:?}")))
                })
                .collect::<std::collections::BTreeMap<_, _>>(),
            // 一覧の並び（フルパス）と、リストのページ数・詳細列の値
            "files": self.archives.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "list_info": self.test_list_info_json(),
            "similar_view": self.viewing_similar.as_ref().map(|v| if v.look_alike { "look-alike" } else { "same-content" }),
            // 現在のフォルダ表示で「？」の相手がいるファイルの数
            "dir_sims": self.sim_matches.values().filter(|m| !m.is_empty()).count(),
            // 同じく、そのファイル名（並べ替え済み）
            "dir_sim_names": self
                .sim_matches
                .iter()
                .filter(|(_, m)| !m.is_empty())
                .map(|(n, _)| n)
                .collect::<std::collections::BTreeSet<_>>(),
            "tag_stamps": self.test_tag_stamps(),
            "viewer_open": self.viewer_is_open(),
            "open_pending": self.pending_open.is_some(),
            "virtual_node": self.viewing_virtual_node,
            "goto_menu": self.goto_virtual_menu.as_ref().map(|m| m.len()),
            "virtual_ids": self
                .spread_db
                .as_ref()
                .map(|db| crate::virtual_folders::list_nodes(db).iter().map(|n| n.id).collect::<Vec<_>>())
                .unwrap_or_default(),
            "history_visible": self.visible_search_history(),
            "current_dir": self.current_dir.display().to_string(),
            // カーソル（選択枠）が乗っているファイル名。フォルダの行に乗っていれば null。
            "cursor_file": match &self.grid_cursor {
                Some(super::GridEntry::Archive(i)) => self
                    .archives
                    .get(*i)
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned()),
                _ => None,
            },
            "job_running": self.search_job.is_some(),
            "notice_open": self.search_notice_open,
            "any_running": self.any_search_running(),
            "viewing": self.viewing_search,
            "selected": self.search_selected,
            "archives": self.archives.len(),
            "history": history,
            "ledger_total": ledger_total,
        })
    }
}

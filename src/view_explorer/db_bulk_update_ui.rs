//! 「DBを一括更新」の画面（メニューバーのボタン・注意書きモーダル・進捗モーダル）。本体は [`super::db_bulk_update`]。
//!
//! - ボタンは「DB内の重複の解決」の左。ビューアー窓が開いている間は押せない（閉じてから実行）
//! - 注意書きモーダル: 閉じるのは右上の×（とEsc）だけ。項目のチェック（前提はグレーで外せない）・ネットワークの可否（既定OFF）・見込み。
//!   見込みは開いた時と、チェックを変えた時に専用スレッドで計算し直す（世代で古い計算を捨てる）
//! - 進捗モーダル: ×もEscも無い。キャンセルと、「実行中…」（終わると「閉じる」）の2ボタン。ボタンの上に1行のステータス
//! - 実行中は、エクスプローラーのキー操作・手すき生成・dHashの依頼を止める。閉じたら表示中のフォルダを読み直す

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use super::db_bulk_update::{
    estimate_all, estimate_folder, list_db_folders, update_folder, BulkEnv, BulkItems, DbFolder, Estimate,
    FolderEstimate, FolderStatus, Step,
};
use super::*;
use crate::i18n::{self, Lang};

/// 一括更新の画面の状態。
pub(super) enum DbBulk {
    Confirm(ConfirmState),
    Running(RunState),
}

/// 注意書きモーダルの状態。
pub(super) struct ConfirmState {
    /// ユーザーが選んだ項目（前提の自動ONを足す前）。
    picked: BulkItems,
    include_network: bool,
    /// 見込みの結果。None は計算中。
    estimate: Option<(Arc<Vec<DbFolder>>, Estimate)>,
    est_rx: Option<mpsc::Receiver<(Arc<Vec<DbFolder>>, Estimate)>>,
    /// 見込みの世代。チェックを変えたら進め、古い計算を止める。
    est_gen: Arc<AtomicU64>,
    /// 一度列挙したフォルダ（チェックを変えるたびに列挙し直さない）。
    folders: Option<Arc<Vec<DbFolder>>>,
}

/// 進捗（専用スレッドが書き、画面が読む）。
#[derive(Clone, Debug, Default)]
struct Progress {
    /// 処理を始めた「要る」フォルダの数と、その見込み数（実行中に増えることがある）。
    folder_index: usize,
    folders_need: usize,
    current_dir: Option<PathBuf>,
    step: Option<Step>,
    step_done: usize,
    step_total: usize,
    /// 終えたフォルダのファイル数の合計と、処理中のフォルダで進んだ数。
    files_done: usize,
    files_in_current: usize,
    /// 約全数（DBの登録数から。実際に数えた分で増やす）。
    files_total: usize,
    updated: usize,
    offline: usize,
    pending_added: usize,
    thumb_failed: usize,
    finished: bool,
    cancelled: bool,
}

/// 進捗モーダルの状態。
pub(super) struct RunState {
    progress: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
    started: std::time::Instant,
    /// 終えた時の経過（止めて表示する）。
    elapsed_at_finish: Option<std::time::Duration>,
}

// ---- 文言（ja / en / zh）----

fn t_button() -> &'static str {
    i18n::tr("DBを一括更新", "Update all DBs", "批量更新数据库")
}
fn t_viewer_open() -> &'static str {
    i18n::tr("ビューアーを閉じてから実行してください", "Close the viewer before running this.", "请先关闭查看器再执行")
}
fn t_intro() -> &'static str {
    i18n::tr(
        "DBが登録されているすべてのフォルダについて、選んだ項目を最新の状態に整え直します。必要なファイルだけを処理し、済んでいるものは飛ばします。",
        "Brings the selected items up to date for every folder registered in the DB. Only files that need it are processed; finished ones are skipped.",
        "对数据库中登记的所有文件夹，将所选项目更新到最新状态。只处理需要处理的文件，已完成的会跳过。",
    )
}
fn t_warnings() -> &'static str {
    i18n::tr(
        "・DB登録されているファイルとフォルダ数によっては、この作業が完了するまで時間がかかることがあります。\n\
         ・実行中はアプリの動作は受け付けません。一括走査のキャンセルのみ可能です。\n\
         ・途中でキャンセルしても、キャンセルされるまでの計算結果は保存されます。次回実行は続きから進みます。\n\
         ・下で一括処理をする項目が選べますが、デフォルトのチェック状態で実行することをおすすめします。特に、ネットワーク上のフォルダも対象にするチェックをされる場合は気をつけてください。",
        "• Depending on the number of files and folders in the DB, this may take a long time to finish.\n\
         • While it runs, the app does not accept other operations. You can only cancel the run.\n\
         • If you cancel partway, the results computed until then are kept. The next run continues from there.\n\
         • You can choose the items below, but running with the default selection is recommended. Be especially careful if you include folders on the network.",
        "・根据数据库中登记的文件和文件夹数量，此操作可能需要较长时间才能完成。\n\
         ・执行期间应用不接受其他操作，只能取消批量扫描。\n\
         ・中途取消时，取消前的计算结果会被保存。下次执行将从中断处继续。\n\
         ・可以在下方选择批量处理的项目，但建议以默认勾选状态执行。勾选“包括网络上的文件夹”时请特别注意。",
    )
}
fn t_items_heading() -> &'static str {
    i18n::tr("整える項目", "Items to update", "要整理的项目")
}
fn t_step(step: Step) -> &'static str {
    match step {
        Step::Id => i18n::tr("ファイルIDの取得", "Get file IDs", "获取文件ID"),
        Step::Thumb => i18n::tr("サムネイルの新形式への変更", "Update thumbnails to the new format", "将缩略图更新为新格式"),
        Step::Hash => i18n::tr("似ている画像の判定データ", "Similar-image data", "相似图片判定数据"),
        Step::Meta => i18n::tr("ページ数・詳細列", "Page count / detail columns", "页数・详情列"),
    }
}
fn t_requires_one() -> &'static str {
    i18n::tr("（上記１点が必須項目になります）", "(requires the item above)", "（上面1项为必需项目）")
}
fn t_requires_two() -> &'static str {
    i18n::tr("（上記２点が必須項目になります）", "(requires the 2 items above)", "（上面2项为必需项目）")
}
fn t_network() -> &'static str {
    i18n::tr("ネットワーク上のフォルダも対象にする", "Include folders on the network", "包括网络上的文件夹")
}
fn t_network_note() -> &'static str {
    i18n::tr("（時間がかかることが想定されます）", "(expected to take a long time)", "（预计会花费较长时间）")
}
fn t_estimate_heading() -> &'static str {
    i18n::tr("見込み", "Estimate", "预估")
}
fn t_calculating() -> &'static str {
    i18n::tr("計算中…", "Calculating…", "计算中…")
}
fn t_estimate(e: &Estimate) -> String {
    let (need, total) = (e.need, e.total);
    i18n::render(|l| match l {
        Lang::Japanese => format!("更新が必要 {need} ／ 全 {total} フォルダ"),
        Lang::English => format!("{need} of {total} folders need updating"),
        Lang::Chinese => format!("需要更新 {need} ／ 共 {total} 个文件夹"),
    })
}
fn t_estimate_skips(e: &Estimate) -> String {
    let (off, net) = (e.offline, e.network_skipped);
    i18n::render(|l| match l {
        Lang::Japanese => format!("オフラインで飛ばす {off} ・ ネットワークで除外 {net}"),
        Lang::English => format!("Offline (skipped) {off} · Network (excluded) {net}"),
        Lang::Chinese => format!("离线跳过 {off} ・ 网络排除 {net}"),
    })
}
fn t_nothing_to_do() -> &'static str {
    i18n::tr("更新が必要なフォルダはありません", "No folders need updating.", "没有需要更新的文件夹")
}
fn t_start() -> &'static str {
    i18n::tr("実行開始", "Start", "开始执行")
}
fn t_title_running() -> &'static str {
    i18n::tr("DBを一括更新中…", "Updating all DBs…", "正在批量更新数据库…")
}
fn t_title_done() -> &'static str {
    i18n::tr("DBを一括更新 — 完了", "Update all DBs — Done", "批量更新数据库 — 完成")
}
fn t_title_cancelled() -> &'static str {
    i18n::tr("DBを一括更新 — キャンセルしました", "Update all DBs — Cancelled", "批量更新数据库 — 已取消")
}
fn t_folders() -> &'static str {
    i18n::tr("フォルダ", "Folders", "文件夹")
}
fn t_files_done(done: usize, total: usize) -> String {
    i18n::render(|l| match l {
        Lang::Japanese => format!("処理したファイル {done} / 約 {total}"),
        Lang::English => format!("Files processed {done} / about {total}"),
        Lang::Chinese => format!("已处理文件 {done} / 约 {total}"),
    })
}
fn t_files_note() -> &'static str {
    i18n::tr(
        "全ファイル数はDBに登録された件数からの見込み（新しく増えた分は、処理しながら加算）",
        "The total is an estimate from the DB records (newly found files are added as they are processed).",
        "总文件数是根据数据库登记数的预估（新增的文件会在处理时累加）",
    )
}
fn t_stat_updated() -> &'static str {
    i18n::tr("更新済み", "Updated", "已更新")
}
fn t_stat_offline() -> &'static str {
    i18n::tr("オフラインで飛ばした", "Offline (skipped)", "离线跳过")
}
fn t_stat_pending() -> &'static str {
    i18n::tr("重複の解決に追加", "Added to duplicates", "已加入重复项解决")
}
fn t_stat_thumb_failed() -> &'static str {
    i18n::tr("サムネを作れなかった", "Thumbnails failed", "缩略图生成失败")
}
fn t_stat_elapsed() -> &'static str {
    i18n::tr("経過", "Elapsed", "已用时间")
}
fn t_cancel() -> &'static str {
    i18n::tr("キャンセル", "Cancel", "取消")
}
fn t_running() -> &'static str {
    i18n::tr("実行中…", "Running…", "执行中…")
}
fn t_close() -> &'static str {
    i18n::tr("閉じる", "Close", "关闭")
}
fn t_cancelling() -> &'static str {
    i18n::tr("キャンセル処理をしています", "Cancelling…", "正在取消")
}
fn t_cancelled() -> &'static str {
    i18n::tr(
        "実行をキャンセルしました。次回実行は続きから行えます",
        "The run was cancelled. The next run continues from where it stopped.",
        "已取消执行。下次执行可从中断处继续",
    )
}
fn t_done() -> &'static str {
    i18n::tr("すべてのフォルダを更新しました", "All folders were updated.", "已更新所有文件夹")
}

fn format_elapsed(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// 項目の行の見せ方（チェックの状態・押せるか・補足）。
fn item_rows(picked: BulkItems) -> [(Step, bool, bool, Option<&'static str>); 4] {
    let eff = picked.normalized();
    let thumb_forced = picked.hash;
    let id_forced = picked.hash || picked.thumb;
    [
        (Step::Id, eff.id, !id_forced, None),
        (Step::Thumb, eff.thumb, !thumb_forced, Some(t_requires_one())),
        (Step::Hash, eff.hash, true, Some(t_requires_two())),
        (Step::Meta, eff.meta, true, None),
    ]
}

impl NekoviewApp {
    /// 一括更新の実行中か（手すき生成・dHashの依頼を止める判定）。
    pub(super) fn db_bulk_running(&self) -> bool {
        matches!(self.db_bulk, Some(DbBulk::Running(_)))
    }

    /// メニューバーのボタン（「DB内の重複の解決」の左）。
    pub(super) fn draw_db_bulk_button(&mut self, ui: &mut egui::Ui) {
        let viewer_open = self.viewer_is_open();
        let ready = self.config.cache_root().is_some() && self.spread_db.is_some();
        let r = ui.add_enabled(ready && !viewer_open && self.db_bulk.is_none(), egui::Button::new(t_button()));
        let r = if viewer_open { r.on_disabled_hover_text(i18n::as_ja(t_viewer_open)) } else { r };
        if r.clicked() {
            self.open_db_bulk_confirm();
        }
    }

    fn open_db_bulk_confirm(&mut self) {
        let mut st = ConfirmState {
            picked: BulkItems::ALL,
            include_network: false,
            estimate: None,
            est_rx: None,
            est_gen: Arc::new(AtomicU64::new(0)),
            folders: None,
        };
        self.start_db_bulk_estimate(&mut st);
        self.db_bulk = Some(DbBulk::Confirm(st));
    }

    /// 見込みの計算を（やり直して）始める。前の計算は世代で止まる。
    fn start_db_bulk_estimate(&self, st: &mut ConfirmState) {
        let Some(cache_root) = self.config.cache_root() else { return };
        let generation = st.est_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let gen_now = Arc::clone(&st.est_gen);
        let (tx, rx) = mpsc::channel();
        st.est_rx = Some(rx);
        st.estimate = None;
        let folders = st.folders.clone();
        let items = st.picked;
        let include_network = st.include_network;
        let versions = self.db_bulk_env_versions();
        let ctx = self.egui_ctx.clone();
        std::thread::Builder::new()
            .name("db-bulk-estimate".into())
            .spawn(move || {
                let keep_going = || gen_now.load(Ordering::Acquire) == generation;
                let folders = folders.unwrap_or_else(|| Arc::new(list_db_folders(&cache_root)));
                if let Some(est) = estimate_all(&folders, items, &versions, include_network, &keep_going) {
                    let _ = tx.send((folders, est));
                    ctx.request_repaint();
                }
            })
            .ok();
    }

    fn db_bulk_env_versions(&self) -> super::db_bulk_update::StampVersions {
        super::db_bulk_update::StampVersions::current(self.config.thumb_size, self.config.thumb_filter.thumbnail_cache_id())
    }

    /// 実行を始める（注意書きモーダルの「実行開始」）。
    fn start_db_bulk_run(&mut self, items: BulkItems, include_network: bool, folders: Arc<Vec<DbFolder>>, est: Estimate) {
        let (Some(spread_db), Some(cache_root)) = (self.spread_db.clone(), self.config.cache_root()) else { return };
        let env = BulkEnv::new(spread_db, cache_root, self.config.thumb_size, self.config.thumb_filter);
        let progress = Arc::new(Mutex::new(Progress {
            folders_need: est.need,
            files_total: est.files_hint,
            ..Progress::default()
        }));
        let cancel = Arc::new(AtomicBool::new(false));
        let (p, c, ctx) = (Arc::clone(&progress), Arc::clone(&cancel), self.egui_ctx.clone());
        std::thread::Builder::new()
            .name("db-bulk-update".into())
            .spawn(move || run_all(&env, &folders, items, include_network, &p, &c, &ctx))
            .ok();
        self.db_bulk = Some(DbBulk::Running(RunState {
            progress,
            cancel,
            started: std::time::Instant::now(),
            elapsed_at_finish: None,
        }));
    }

    /// 毎フレーム、一括更新のモーダルを描く。
    pub(super) fn draw_db_bulk_dialogs(&mut self, ctx: &egui::Context) {
        let Some(state) = self.db_bulk.take() else { return };
        match state {
            DbBulk::Confirm(st) => self.draw_db_bulk_confirm(ctx, st),
            DbBulk::Running(st) => self.draw_db_bulk_progress(ctx, st),
        }
    }

    fn draw_db_bulk_confirm(&mut self, ctx: &egui::Context, mut st: ConfirmState) {
        if let Some(rx) = &st.est_rx
            && let Ok((folders, est)) = rx.try_recv()
        {
            st.folders = Some(Arc::clone(&folders));
            st.estimate = Some((folders, est));
            st.est_rx = None;
        }
        let mut close = false;
        let mut changed = false;
        let mut start = false;
        let modal = egui::Modal::new(egui::Id::new("db_bulk_confirm")).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.horizontal(|ui| {
                ui.heading(t_button());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new(egui::RichText::new("×").size(18.0)).frame(false)).on_hover_text(i18n::as_ja(t_close)).clicked() {
                        close = true;
                    }
                });
            });
            ui.separator();
            ui.label(t_intro());
            ui.add_space(6.0);
            ui.colored_label(ui.visuals().warn_fg_color, t_warnings());
            ui.add_space(8.0);
            ui.label(egui::RichText::new(t_items_heading()).weak());
            for (step, checked, enabled, note) in item_rows(st.picked) {
                ui.horizontal(|ui| {
                    let mut on = checked;
                    if ui.add_enabled(enabled, egui::Checkbox::new(&mut on, t_step(step))).changed() {
                        match step {
                            Step::Id => st.picked.id = on,
                            Step::Thumb => st.picked.thumb = on,
                            Step::Hash => st.picked.hash = on,
                            Step::Meta => st.picked.meta = on,
                        }
                        changed = true;
                    }
                    if let Some(note) = note {
                        ui.label(egui::RichText::new(note).weak().small());
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.checkbox(&mut st.include_network, t_network()).changed() {
                    changed = true;
                }
                ui.label(egui::RichText::new(t_network_note()).weak().small());
            });
            ui.add_space(6.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new(t_estimate_heading()).weak());
                match &st.estimate {
                    None => {
                        ui.label(t_calculating());
                    }
                    Some((_, est)) => {
                        ui.label(t_estimate(est));
                        ui.label(egui::RichText::new(t_estimate_skips(est)).weak());
                        if est.need == 0 {
                            ui.label(t_nothing_to_do());
                        }
                    }
                }
            });
            ui.add_space(8.0);
            // 右寄せの行は horizontal で包む（モーダルの中で直に right_to_left を使うと、毎フレーム縦に伸びる）。
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // 計算中でも押せる（終わり次第、その結果で始める）。0件と確定したら押せない。
                    let can_start = st.picked.any() && st.estimate.as_ref().is_none_or(|(_, e)| e.need > 0);
                    if ui.add_enabled(can_start, egui::Button::new(t_start())).clicked() {
                        start = true;
                    }
                });
            });
        });
        if modal.should_close() {
            close = true;
        }
        if close {
            // 計算中の見込みを止める。
            st.est_gen.fetch_add(1, Ordering::AcqRel);
            return;
        }
        if changed {
            self.start_db_bulk_estimate(&mut st);
        }
        if start {
            if self.viewer_is_open() {
                self.set_toast(t_viewer_open());
            } else if let Some((folders, est)) = st.estimate.take() {
                self.start_db_bulk_run(st.picked, st.include_network, folders, est);
                return;
            } else {
                // 見込みがまだなら、仮の見込み（0）で始める。数は実行中に増える。
                let folders = st.folders.clone();
                let cache_root = self.config.cache_root();
                st.est_gen.fetch_add(1, Ordering::AcqRel);
                let folders = folders.or_else(|| cache_root.map(|r| Arc::new(list_db_folders(&r))));
                if let Some(folders) = folders {
                    self.start_db_bulk_run(st.picked, st.include_network, folders, Estimate::default());
                    return;
                }
            }
        }
        self.db_bulk = Some(DbBulk::Confirm(st));
    }

    fn draw_db_bulk_progress(&mut self, ctx: &egui::Context, mut st: RunState) {
        let p = st.progress.lock().map(|p| p.clone()).unwrap_or_default();
        if p.finished && st.elapsed_at_finish.is_none() {
            st.elapsed_at_finish = Some(st.started.elapsed());
        }
        let elapsed = st.elapsed_at_finish.unwrap_or_else(|| st.started.elapsed());
        let cancelling = st.cancel.load(Ordering::Acquire);
        let mut close = false;
        // ×・Esc・外側クリックでは閉じない（事故のもと）。should_close は見ない。
        egui::Modal::new(egui::Id::new("db_bulk_progress")).show(ctx, |ui| {
            ui.set_width(560.0);
            let title = if !p.finished {
                t_title_running()
            } else if p.cancelled {
                t_title_cancelled()
            } else {
                t_title_done()
            };
            ui.heading(title);
            ui.separator();
            let folder_total = p.folders_need.max(p.folder_index).max(1);
            ui.horizontal(|ui| {
                ui.label(t_folders());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!("{} / {}", p.folder_index, p.folders_need.max(p.folder_index)));
                });
            });
            ui.add(egui::ProgressBar::new(p.folder_index as f32 / folder_total as f32));
            let files_done = p.files_done + p.files_in_current;
            ui.label(t_files_done(files_done, p.files_total.max(files_done)));
            ui.label(egui::RichText::new(t_files_note()).weak().small());
            if !p.finished {
                ui.add_space(6.0);
                if let Some(dir) = &p.current_dir {
                    ui.add(egui::Label::new(egui::RichText::new(dir.to_string_lossy()).weak()).truncate());
                }
                if let Some(step) = p.step {
                    ui.horizontal(|ui| {
                        ui.label(t_step(step));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(format!("{} / {}", p.step_done, p.step_total));
                        });
                    });
                    let frac = if p.step_total == 0 { 1.0 } else { p.step_done as f32 / p.step_total as f32 };
                    ui.add(egui::ProgressBar::new(frac).desired_height(8.0));
                }
            }
            ui.add_space(8.0);
            egui::Grid::new("db_bulk_stats").num_columns(5).spacing([16.0, 2.0]).show(ui, |ui| {
                for label in [t_stat_updated(), t_stat_offline(), t_stat_pending(), t_stat_thumb_failed(), t_stat_elapsed()] {
                    ui.label(egui::RichText::new(label).weak().small());
                }
                ui.end_row();
                for value in [
                    p.updated.to_string(),
                    p.offline.to_string(),
                    p.pending_added.to_string(),
                    p.thumb_failed.to_string(),
                    format_elapsed(elapsed),
                ] {
                    ui.label(egui::RichText::new(value).strong());
                }
                ui.end_row();
            });
            ui.separator();
            // 1行のステータス（最初から場所を空けておく）。
            let status = if p.finished && p.cancelled {
                t_cancelled()
            } else if p.finished {
                t_done()
            } else if cancelling {
                t_cancelling()
            } else {
                ""
            };
            // 右寄せの行は horizontal で包む（モーダルの中で直に right_to_left を使うと、毎フレーム縦に伸びる）。
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // 行の高さを保つ（空の時も）。
                    ui.allocate_space(egui::vec2(0.0, ui.text_style_height(&egui::TextStyle::Body)));
                    ui.label(status);
                });
            });
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let right = if p.finished { t_close() } else { t_running() };
                    if ui.add_enabled(p.finished, egui::Button::new(right)).clicked() {
                        close = true;
                    }
                    if ui.add_enabled(!p.finished && !cancelling, egui::Button::new(t_cancel())).clicked() {
                        st.cancel.store(true, Ordering::Release);
                    }
                });
            });
        });
        if !p.finished {
            // 経過時間を進める。
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        if close {
            self.finish_db_bulk();
            return;
        }
        self.db_bulk = Some(DbBulk::Running(st));
    }

    /// 進捗モーダルを閉じた後の後始末: 未解決の件数を引き直し、表示中のフォルダを読み直す（新しいサムネ・マーカーを出す）。
    fn finish_db_bulk(&mut self) {
        self.db_bulk = None;
        if let Some(db) = self.spread_db.as_ref() {
            self.identity_pending_count = crate::identity_pending::count(db);
        }
        self.archive_info.clear();
        self.reload_current();
    }
}

/// 専用スレッドの本体。全フォルダについて見立て → 要るものだけ整え直す。
fn run_all(
    env: &BulkEnv,
    folders: &[DbFolder],
    items: BulkItems,
    include_network: bool,
    progress: &Mutex<Progress>,
    cancel: &AtomicBool,
    ctx: &egui::Context,
) {
    let keep_going = || !cancel.load(Ordering::Acquire);
    let update = |f: &dyn Fn(&mut Progress)| {
        if let Ok(mut p) = progress.lock() {
            f(&mut p);
        }
        ctx.request_repaint();
    };
    let mut cancelled = false;
    for folder in folders {
        if !keep_going() {
            cancelled = true;
            break;
        }
        let files_hint = match estimate_folder(folder, items, &env.versions, include_network) {
            FolderEstimate::NetworkSkipped | FolderEstimate::Settled => continue,
            FolderEstimate::Offline => {
                update(&|p| p.offline += 1);
                continue;
            }
            FolderEstimate::Need { files_hint } => files_hint,
        };
        let dir = folder.source_dir.clone();
        update(&|p| {
            p.folder_index += 1;
            p.folders_need = p.folders_need.max(p.folder_index);
            p.current_dir = Some(dir.clone());
            p.step = None;
            p.step_done = 0;
            p.step_total = 0;
            p.files_in_current = 0;
        });
        let out = update_folder(env, folder, items, &keep_going, &mut |step, done, total| {
            update(&|p| {
                p.step = Some(step);
                p.step_done = done;
                p.step_total = total;
                p.files_in_current = p.files_in_current.max(done);
            });
        });
        update(&|p| {
            p.files_done += out.files;
            p.files_in_current = 0;
            // 見込み（DBの登録数）より実際のファイルが多ければ、約全数を増やす。
            p.files_total += out.files.saturating_sub(files_hint);
            p.pending_added += out.id_pending_created;
            p.thumb_failed += out.thumb_failed;
            match out.status {
                FolderStatus::Done => p.updated += 1,
                FolderStatus::Unreachable => p.offline += 1,
                FolderStatus::Aborted | FolderStatus::DbUnavailable => {}
            }
        });
        if out.status == FolderStatus::Aborted {
            cancelled = true;
            break;
        }
    }
    // 状況が変わって意味を失った未解決を除く（件数は閉じた時に引き直す）。
    crate::identity_pending::prune_real(&env.spread_db);
    update(&|p| {
        p.finished = true;
        p.cancelled = cancelled;
        p.current_dir = None;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_rows_lock_prerequisites() {
        let rows = item_rows(BulkItems::ALL);
        // 全部ON: IDとサムネは前提なので押せない。判定データ・ページ数は押せる。
        assert_eq!(rows.map(|r| (r.1, r.2)), [(true, false), (true, false), (true, true), (true, true)]);
        let rows = item_rows(BulkItems { id: false, thumb: true, hash: false, meta: false });
        assert_eq!(rows.map(|r| (r.1, r.2)), [(true, false), (true, true), (false, true), (false, true)]);
        let rows = item_rows(BulkItems { id: false, thumb: false, hash: false, meta: true });
        assert_eq!(rows.map(|r| (r.1, r.2)), [(false, true), (false, true), (false, true), (true, true)]);
    }

    #[test]
    fn elapsed_format() {
        assert_eq!(format_elapsed(std::time::Duration::from_secs(754)), "12:34");
        assert_eq!(format_elapsed(std::time::Duration::from_secs(3723)), "1:02:03");
    }
}

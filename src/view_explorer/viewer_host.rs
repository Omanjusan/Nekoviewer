use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::cache::{LoadResult, EntryThumbRequest, EntryThumbResult};
use crate::decode_jobs::DecodeJobOutcome;
use crate::gui_config::ThumbbarPos;
use crate::gui_config::WindowSlot;
use crate::controller::{self, ViewerNav};
use crate::i18n;
use crate::view_reader::{PageMode, ViewerState};
use super::*;
use super::workers::dispatch_thumb_request;

impl NekoviewApp {
    /// 1ファイル分の保存設定表示キャッシュを、書き込み後のRDB実値へ同期する。
    pub(super) fn refresh_saved_archive_settings(&mut self, archive_path: &std::path::Path) {
        let Some(db) = self.spread_db.as_ref() else {
            self.saved_archive_settings.remove(archive_path);
            return;
        };
        let paths = [archive_path.to_path_buf()];
        let settings = crate::spread_state::saved_settings_for_paths(db, &paths)
            .remove(archive_path);
        if let Some(settings) = settings {
            self.saved_archive_settings
                .insert(archive_path.to_path_buf(), settings);
        } else {
            self.saved_archive_settings.remove(archive_path);
        }
        self.egui_ctx.request_repaint();
    }

    /// ビューアーが評価・訪問を書き換えた直後に、評価帯用キャッシュの該当パスを最新化する。
    /// エクスプローラー右クリック「スコアの設定」ダイアログ（`bulk_settings_ui.rs`）からも流用する。
    pub(super) fn refresh_rating_cache(&mut self, archive_path: &std::path::Path) {
        let rating = self.spread_db.as_ref().and_then(|db| {
            let dir = archive_path.parent()?;
            let name = archive_path.file_name()?.to_str()?;
            crate::spread_state::read_archive_rating(db, dir, name)
        });
        self.archive_rating_cache.insert(archive_path.to_path_buf(), rating);
        self.egui_ctx.request_repaint();
    }

    /// ビューアー窓が開いているか（winit_app が窓の生成/破棄判定に使う）。
    pub fn viewer_is_open(&self) -> bool {
        self.viewer.lock().unwrap().is_some()
    }

    /// ビューアー窓を生成する winit 側が、初回フラッシュを避けるために参照する
    /// 解決済み既定スロット（conf default_slot × 現在の viewer_slots）。
    /// None のとき winit は従来の OS既定位置・800x600 で生成する。
    pub fn resolved_default_viewer_slot(&self) -> Option<WindowSlot> {
        crate::controller::resolve_default_slot(self.config.default_slot, &self.viewer_slots)
    }

    /// ビューアー窓のフォーカス前面化要求を取り出す（取り出したら false に戻す）。
    pub fn take_viewer_focus_request(&mut self) -> bool {
        let f = self.viewer_focus_requested;
        self.viewer_focus_requested = false;
        f
    }

    /// 自動テスト用: 「ビューアー復帰」ボタンと同じ要求を立てる。
    #[cfg(feature = "test-control")]
    pub fn test_request_recover(&mut self) {
        if self.viewer_is_open() {
            self.viewer_recover_requested = true;
        }
    }

    /// 自動テスト用: ビューアーへスロット操作コマンドを渡す。ビューアーが無ければ false。
    #[cfg(feature = "test-control")]
    pub fn test_push_viewer_cmd(&self, cmd: crate::test_control::Cmd) -> bool {
        match self.viewer.lock().unwrap().as_mut() {
            Some(v) => { v.test_push_cmd(cmd); true }
            None => false,
        }
    }

    /// 自動テスト用: 渡したコマンドが全て処理済みで、復帰要求も残っていないか。
    #[cfg(feature = "test-control")]
    pub fn test_viewer_idle(&self) -> bool {
        !self.viewer_recover_requested
            && self.viewer.lock().unwrap().as_ref().map_or(true, |v| v.test_cmds_idle())
    }

    /// 自動テスト用: 永続化される側の状態（スロット・自動展開）と、ビューアーの開閉。
    #[cfg(feature = "test-control")]
    pub fn test_state_json(&self) -> serde_json::Value {
        let slots: Vec<serde_json::Value> = self.viewer_slots.iter().map(|s| match s {
            Some(s) => serde_json::json!({"x": s.x, "y": s.y, "w": s.w, "h": s.h}),
            None => serde_json::Value::Null,
        }).collect();
        serde_json::json!({
            "viewer_open": self.viewer_is_open(),
            "slots": slots,
            "default_slot": self.config.default_slot,
            "launch_x11": self.config.launch_x11,
            "backend": format!("{:?}", crate::display_backend::mode()),
            "search": self.test_search_json(),
        })
    }

    /// ビューアー窓を画面中央へ戻す要求を取り出す（取り出したら false に戻す）。
    pub fn take_viewer_recover_request(&mut self) -> bool {
        std::mem::take(&mut self.viewer_recover_requested)
    }

    /// ビューアーを閉じる（OS のクローズボタン等から winit_app が呼ぶ）。
    pub fn close_viewer(&mut self) {
        self.deactivate_tag_main_edit();
        self.flush_current_sort_if_changed();
        self.flush_current_bookmark_if_enabled();
        *self.viewer.lock().unwrap() = None;
        self.resort_keeping_selection();
    }

    /// OCR/翻訳子ウィンドウが開いているか（winit_app が窓の生成/破棄判定に使う）。
    pub fn translate_window_is_open(&self) -> bool {
        self.translate_window_open
    }

    /// OCR/翻訳子ウィンドウを閉じる（OS のクローズボタンから winit_app が呼ぶ）。
    pub fn close_translate_window(&mut self) {
        self.translate_window_open = false;
    }

    /// OCR/翻訳子ウィンドウの最前面固定トグルが有効か（winit_app が WindowLevel 反映に使う）。
    pub fn translate_window_always_on_top(&self) -> bool {
        self.translate_window_always_on_top
    }

    /// アーカイブ内に1P分でもOCR txtが残っているか。
    fn archive_has_any_ocr_text(&self, archive_path: &std::path::Path) -> bool {
        let Some(neko_dir) = self.translate_neko_dir_for(archive_path) else { return false };
        let Some(filename) = archive_path.file_name().and_then(|n| n.to_str()) else { return false };
        crate::translate::has_any_ocr_text(&neko_dir, filename)
    }

    /// アーカイブ切替時に1度だけ、既存OCR txtの有無を見て子ウィンドウの自動オープンを判定する。
    fn maybe_autoopen_translate_window(&mut self) {
        let Some((archive_path, _)) = self.current_page_keys().into_iter().next() else { return };
        if self.translate_window_autocheck_done_for.as_ref() == Some(&archive_path) {
            return;
        }
        self.translate_window_autocheck_done_for = Some(archive_path.clone());
        if !self.translate_window_open && self.archive_has_any_ocr_text(&archive_path) {
            self.translate_window_open = true;
        }
    }

    /// OCR/翻訳子ウィンドウ用: 見開き内の2ページを子カーソルだけで行き来し、
    /// 両方見終わった時にだけ親を実際に1見開き分進める（親のオフセットには一切触れない）。
    /// シングルページモードは可視集合が常に1件なので、毎回親を直接1P送りする＝完全同期。
    fn step_child_page(&mut self, forward: bool) {
        let keys = self.current_page_keys();
        if keys.is_empty() { return; }
        let cur_idx = self.translate_child_cursor.as_ref()
            .and_then(|cur| keys.iter().position(|k| k == cur))
            .unwrap_or(0);
        let last_idx = keys.len() - 1;
        let need_parent_advance = if forward { cur_idx >= last_idx } else { cur_idx == 0 };

        if need_parent_advance {
            // アーカイブ端では advance_spread_step が境界ガードで何もしないことがある。
            // その場合は「親が実際には動いていない」ので、反対側のページへカーソルを
            // 飛ばしてはいけない（無条件フリップになっていたのが不具合の原因）。
            let moved = {
                let mut viewer_guard = self.viewer.lock().unwrap();
                let Some(viewer) = viewer_guard.as_mut() else { return };
                let before = viewer.spread_lo();
                let total = viewer.entries().len();
                viewer.advance_spread_step(total, forward);
                viewer.spread_lo() != before
            };
            if moved {
                // 独立Contextのビューアー窓を起こして、書き換えた表示ページを即座に反映させる
                // （でないと次にビューアー窓側で入力が起きるまで再描画されない）。
                if let Some(ctx) = &self.viewer_egui_ctx {
                    ctx.request_repaint();
                }
                let new_keys = self.current_page_keys();
                self.translate_child_cursor = if forward { new_keys.first().cloned() } else { new_keys.last().cloned() };
            }
        } else {
            let next_idx = if forward { cur_idx + 1 } else { cur_idx - 1 };
            self.translate_child_cursor = keys.get(next_idx).cloned();
        }
        self.translate_ocr_status = None;
        self.sync_child_panes_display();
    }

    /// `translate_child_cursor`が親の現在の可視集合に含まれなくなっていたら
    /// （＝子ウィンドウの操作以外で親が動いた）先頭ページへ再同期する。
    fn resync_child_cursor_if_needed(&mut self) {
        let keys = self.current_page_keys();
        let still_valid = self.translate_child_cursor.as_ref().is_some_and(|cur| keys.contains(cur));
        if !still_valid {
            self.translate_child_cursor = keys.first().cloned();
            self.sync_child_panes_display();
        }
    }

    /// `translate_child_cursor`が指すページの保存済みOCR txtを読み直し、左ペイン表示を更新する。
    fn sync_child_ocr_display(&mut self) {
        self.translate_child_ocr_lines = match self.translate_child_cursor.clone() {
            Some((path, orig)) => self.load_ocr_text_for(&path, orig).unwrap_or_default(),
            None => Vec::new(),
        };
    }

    /// `translate_child_cursor`が指すページの保存済み翻訳txtを読み直し、右ペイン表示を更新する。
    /// OCRとは完全に独立した処理単位なので、OCR未実行でも空のまま(未実行扱い)で構わない。
    fn sync_child_translation_display(&mut self) {
        self.translate_child_translation_lines = match self.translate_child_cursor.clone() {
            Some((path, orig)) => self.load_translated_text_for(&path, orig).unwrap_or_default(),
            None => Vec::new(),
        };
    }

    /// カーソル移動時にOCR・翻訳の両ペインをまとめて読み直す。
    fn sync_child_panes_display(&mut self) {
        self.sync_child_ocr_display();
        self.sync_child_translation_display();
        self.sync_child_lang_from_meta_if_new_archive();
    }

    /// アーカイブが切り替わった時だけ、原文/翻訳先言語を保存済みメタから復元する。
    /// 保存済みメタが無ければ未設定(None)に戻す（アーカイブごとに言語が違う可能性があり、
    /// 前のアーカイブの選択を持ち越すと誤訳の温床になるため）。
    fn sync_child_lang_from_meta_if_new_archive(&mut self) {
        let Some((archive_path, _)) = self.translate_child_cursor.clone() else { return };
        if self.translate_child_lang_synced_for.as_ref() == Some(&archive_path) {
            return;
        }
        self.translate_child_lang_synced_for = Some(archive_path.clone());
        let meta = self.load_translate_lang_meta_for(&archive_path);
        self.translate_child_source_lang = meta.map(|(source, _)| source);
        self.translate_child_target_lang = meta.map(|(_, target)| target);
        self.translate_child_saved_lang_meta = meta;
    }

    /// 子ウィンドウの[再取得]: `translate_child_cursor`が指す1ページのみOCRを再実行する。
    /// 既存のtxt直置きパイプライン(start_ocr_for/translate_ocr_rx)をそのまま流用する。
    fn trigger_child_ocr_retry(&mut self, ctx: &egui::Context) {
        if self.translate_cfg.ocr_model.trim().is_empty() {
            self.translate_ocr_status = Some(i18n::t().translate_overlay_model_missing().to_string());
            return;
        }
        let Some(key) = self.translate_child_cursor.clone() else {
            self.translate_ocr_status = Some(i18n::t().translate_overlay_no_page().to_string());
            return;
        };
        self.translate_ocr_queue.clear();
        self.start_ocr_for(ctx, key);
    }

    /// 子ウィンドウの[言語判定]: OCR原文を翻訳モデルへ渡し、原文言語を推測させて
    /// 原文言語欄に反映する。ユーザーが明示的に押した時だけ実行し、自動実行はしない。
    /// 判定結果はあくまでサジェストで、既存の選択を問答無用で上書きするが、その後は
    /// 通常通りドロップダウンから自由に変更できる。
    fn trigger_child_lang_detect(&mut self, ctx: &egui::Context) {
        if self.translate_child_ocr_lines.is_empty() {
            self.translate_lang_detect_status = Some(i18n::t().translate_child_ocr_required().to_string());
            return;
        }
        if self.translate_cfg.translation_model.trim().is_empty() {
            self.translate_lang_detect_status = Some(i18n::t().translate_overlay_model_missing().to_string());
            return;
        }
        self.translate_lang_detect_status = Some(i18n::t().translate_overlay_running().to_string());
        self.translate_lang_detect_rx = Some(crate::translate::spawn_lang_detect_request(
            ctx.clone(),
            self.translate_cfg.base_url.clone(),
            self.translate_cfg.translation_model.clone(),
            self.translate_child_ocr_lines.clone(),
        ));
    }

    /// 言語判定リクエストの完了/失敗をポーリングする。
    fn poll_translate_lang_detect(&mut self) {
        let Some(rx) = &self.translate_lang_detect_rx else { return };
        let Ok(msg) = rx.try_recv() else { return };
        match msg {
            crate::translate::LangDetectMsg::Result(lang) => {
                // 原文言語が既に別の値へ設定済み、または判定結果が現在の翻訳先と衝突する
                // 場合は、勝手に上書き/リセットせずユーザーへ確認する。未設定または
                // 既に同じ値なら食い違いが無いのでそのまま反映する。
                let conflicts = self.translate_child_source_lang.is_some_and(|cur| cur != lang)
                    || self.translate_child_target_lang == Some(lang);
                if conflicts {
                    self.translate_lang_detect_pending = Some(lang);
                } else {
                    self.translate_child_source_lang = Some(lang);
                }
                self.translate_lang_detect_status = None;
            }
            crate::translate::LangDetectMsg::Failed(e) => {
                self.translate_lang_detect_status = Some(format!("{}: {e}", i18n::t().translate_overlay_failed_prefix()));
            }
        }
        self.translate_lang_detect_rx = None;
    }

    /// 子ウィンドウの[再翻訳]: OCR・翻訳は完全に独立したボタン/処理なので、E2Eで自動連鎖は
    /// しない。絶対条件として対象ページのOCR txtが取得済みであることを要求し、未取得なら
    /// フォールバックメッセージを出すだけで実処理は走らせない。
    fn trigger_child_retranslate(&mut self, ctx: &egui::Context) {
        if self.translate_child_ocr_lines.is_empty() {
            self.translate_translate_status = Some(i18n::t().translate_child_ocr_required().to_string());
            return;
        }
        let Some(source) = self.translate_child_source_lang else {
            self.translate_translate_status = Some(i18n::t().translate_child_lang_required().to_string());
            return;
        };
        let Some(target) = self.translate_child_target_lang else {
            self.translate_translate_status = Some(i18n::t().translate_child_lang_required().to_string());
            return;
        };
        if self.translate_cfg.translation_model.trim().is_empty() {
            self.translate_translate_status = Some(i18n::t().translate_overlay_model_missing().to_string());
            return;
        }
        let Some(key) = self.translate_child_cursor.clone() else { return };
        self.translate_translate_status = Some(i18n::t().translate_overlay_running().to_string());
        self.translate_translate_inflight_key = Some(key);
        self.translate_translate_inflight_lang = Some((source, target));
        self.translate_translate_rx = Some(crate::translate::spawn_translate_request(
            ctx.clone(),
            self.translate_cfg.base_url.clone(),
            self.translate_cfg.translation_model.clone(),
            self.translate_child_ocr_lines.clone(),
            source,
            target,
        ));
    }

    /// 翻訳リクエストの完了/失敗をポーリングする。OCRのポーリング(poll_translate_ocr)とは
    /// 別経路・別状態（完全に独立した処理単位のため）。
    fn poll_translate_translation(&mut self) {
        let Some(rx) = &self.translate_translate_rx else { return };
        let Ok(msg) = rx.try_recv() else { return };
        match msg {
            crate::translate::TranslateMsg::Result(page) => {
                if let Some((archive_path, orig)) = self.translate_translate_inflight_key.take() {
                    self.save_translated_text_for(&archive_path, orig, &page.lines);
                    if let Some((source, target)) = self.translate_translate_inflight_lang.take() {
                        self.save_translate_lang_meta_for(&archive_path, source, target);
                        // 今保存した内容がそのまま「保存済み」の最新スナップショットになる
                        // （子ウィンドウが今もこのアーカイブを見ている場合のみ、UI差分表示を更新）。
                        if self.translate_child_cursor.as_ref().is_some_and(|(p, _)| *p == archive_path) {
                            self.translate_child_saved_lang_meta = Some((source, target));
                        }
                    }
                    if self.translate_child_cursor.as_ref() == Some(&(archive_path, orig)) {
                        self.sync_child_translation_display();
                    }
                }
                self.translate_translate_status = if page.raw_fallback {
                    Some(i18n::t().translate_overlay_fallback_notice().to_string())
                } else {
                    None
                };
            }
            crate::translate::TranslateMsg::Failed(e) => {
                self.translate_translate_status = Some(format!("{}: {e}", i18n::t().translate_overlay_failed_prefix()));
                self.translate_translate_inflight_key = None;
                self.translate_translate_inflight_lang = None;
            }
        }
        self.translate_translate_rx = None;
    }

    /// OCR/翻訳子ウィンドウの1フレーム描画。winit_app が子窓の egui パスから呼ぶ。
    /// 左＝OCR原文、右＝翻訳結果のDIFF風2ペイン。OCRと翻訳は完全に独立したボタン/処理単位。
    pub fn render_translate_window(&mut self, ui: &mut egui::Ui) {
        // 独立 OS 窓のルートには背景塗りが無い（クリア色は黒）。ライト時に暗い文字が黒地に載らないよう、
        // テーマ連動の背景を持つパネルに載せる。
        egui::CentralPanel::default().show(ui, |ui| self.render_translate_window_body(ui));
    }

    fn render_translate_window_body(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // ビューアー窓側の通常のページ送りでこの独立Contextの窓を起こせるよう、
        // 毎フレーム自身の ctx を保持しておく（render_viewer側の対応処理と対）。
        self.translate_egui_ctx = Some(ctx.clone());
        self.poll_translate_ocr(&ctx);
        self.poll_translate_translation();
        self.poll_translate_lang_detect();

        if self.translate_child_cursor.is_none() {
            self.translate_child_cursor = self.current_page_keys().into_iter().next();
            self.sync_child_panes_display();
        }
        self.resync_child_cursor_if_needed();

        ui.horizontal(|ui| {
            if ui.small_button("<").clicked() {
                self.step_child_page(false);
            }
            if ui.small_button(">").clicked() {
                self.step_child_page(true);
            }
            ui.separator();
            if ui.small_button(i18n::t().translate_child_retry_button()).clicked() {
                self.trigger_child_ocr_retry(&ctx);
            }
            if ui.add_enabled(!self.translate_child_ocr_lines.is_empty(), egui::Button::new(i18n::t().translate_child_lang_detect_button())).clicked() {
                self.trigger_child_lang_detect(&ctx);
            }
            egui::ComboBox::from_id_salt("translate_child_source_lang")
                .selected_text(
                    self.translate_child_source_lang
                        .map(|l| i18n::t().translate_lang_label(l))
                        .unwrap_or_else(|| i18n::t().translate_lang_unset_label()),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.translate_child_source_lang, None, i18n::t().translate_lang_unset_label());
                    // 翻訳先と同じ言語は選べない（原文=翻訳先を弾く）。
                    for lang in crate::translate::TranslateLang::ALL.into_iter().filter(|l| Some(*l) != self.translate_child_target_lang) {
                        ui.selectable_value(&mut self.translate_child_source_lang, Some(lang), i18n::t().translate_lang_label(lang));
                    }
                });
            ui.label("→");
            egui::ComboBox::from_id_salt("translate_child_target_lang")
                .selected_text(
                    self.translate_child_target_lang
                        .map(|l| i18n::t().translate_lang_label(l))
                        .unwrap_or_else(|| i18n::t().translate_lang_unset_label()),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.translate_child_target_lang, None, i18n::t().translate_lang_unset_label());
                    // 原文と同じ言語は選べない（原文=翻訳先を弾く）。
                    for lang in crate::translate::TranslateLang::ALL.into_iter().filter(|l| Some(*l) != self.translate_child_source_lang) {
                        ui.selectable_value(&mut self.translate_child_target_lang, Some(lang), i18n::t().translate_lang_label(lang));
                    }
                });
            if ui.small_button(i18n::t().translate_child_retranslate_button()).clicked() {
                self.trigger_child_retranslate(&ctx);
            }
            // txtは手動でノイズ取り(誤読訂正・整形)した内容を「翻訳の原本」として
            // 扱いたいという要望から、OSのファイラーで直接開けるようにしている。
            if ui.small_button(i18n::t().translate_overlay_open_folder_button()).clicked() {
                self.open_translate_text_folder();
            }
            ui.separator();
            ui.checkbox(&mut self.translate_window_always_on_top, i18n::t().translate_child_always_on_top_toggle());
        });
        // 保存済み翻訳データの言語ペアと現在の選択が食い違う場合の警告。自動での再翻訳は
        // 行わず、ユーザーがこれを見て手動で[翻訳]を押すかどうかを判断する運用にしている。
        if let Some((saved_source, saved_target)) = self.translate_child_saved_lang_meta {
            let mismatch = Some(saved_source) != self.translate_child_source_lang
                || Some(saved_target) != self.translate_child_target_lang;
            if mismatch {
                let saved_label = format!(
                    "{} → {}",
                    i18n::t().translate_lang_label(saved_source),
                    i18n::t().translate_lang_label(saved_target)
                );
                ui.colored_label(egui::Color32::from_rgb(230, 180, 90), i18n::t().translate_child_lang_mismatch_notice(&saved_label));
            }
        }
        // 言語判定結果が現在の原文/翻訳先設定と食い違う場合、ユーザーが選ぶまで反映しない。
        if let Some(pending_lang) = self.translate_lang_detect_pending {
            ui.horizontal(|ui| {
                ui.colored_label(
                    egui::Color32::from_rgb(230, 180, 90),
                    i18n::t().translate_lang_detect_conflict_notice(i18n::t().translate_lang_label(pending_lang)),
                );
                if ui.small_button(i18n::t().translate_lang_detect_apply_button()).clicked() {
                    self.translate_child_source_lang = Some(pending_lang);
                    if self.translate_child_target_lang == Some(pending_lang) {
                        self.translate_child_target_lang = None;
                    }
                    self.translate_lang_detect_pending = None;
                }
                if ui.small_button(i18n::t().translate_lang_detect_keep_button()).clicked() {
                    self.translate_lang_detect_pending = None;
                }
            });
        }
        if let Some(status) = &self.translate_ocr_status {
            ui.colored_label(egui::Color32::from_rgb(230, 140, 140), status.as_str());
        }
        if let Some(status) = &self.translate_lang_detect_status {
            ui.colored_label(egui::Color32::from_rgb(230, 140, 140), status.as_str());
        }
        ui.separator();

        ui.columns(2, |columns| {
            columns[0].vertical(|ui| {
                ui.label(egui::RichText::new(i18n::t().translate_child_ocr_pane_title()).strong());
                egui::ScrollArea::vertical().id_salt("translate_child_ocr_scroll").show(ui, |ui| {
                    if self.translate_child_ocr_lines.is_empty() {
                        ui.weak(i18n::t().translate_overlay_empty());
                    } else {
                        for line in &self.translate_child_ocr_lines {
                            ui.label(line.as_str());
                        }
                    }
                });
            });
            columns[1].vertical(|ui| {
                ui.label(egui::RichText::new(i18n::t().translate_child_translation_pane_title()).strong());
                if let Some(status) = &self.translate_translate_status {
                    ui.colored_label(egui::Color32::from_rgb(230, 140, 140), status.as_str());
                }
                egui::ScrollArea::vertical().id_salt("translate_child_translation_scroll").show(ui, |ui| {
                    if self.translate_child_translation_lines.is_empty() {
                        ui.weak(i18n::t().translate_overlay_empty());
                    } else {
                        for line in &self.translate_child_translation_lines {
                            ui.label(line.as_str());
                        }
                    }
                });
            });
        });

        // ビューアー窓からのcross-context起床(request_repaint)が環境によっては効かない
        // ケースがある（Wayland: フォーカスの無い窓は自然な再描画要因が無く休止しきってしまい、
        // 明示的な起床だけに頼ると反映が遅れる/効かないことがある）ため、ステータス窓と同じ
        // 「開いている間は自前で定期的に起こし続ける」方式を保険として併用する。
        ctx.request_repaint_after(std::time::Duration::from_millis(400));
    }

    /// ビューアー独立窓の 1 フレーム描画。winit_app がビューアー窓の egui パスから呼ぶ。
    /// 旧 `draw_viewer_viewport` の deferred callback 相当（ページ供給 → show → nav/close 処理）。
    pub fn render_viewer(&mut self, ui: &mut egui::Ui) {
        // OCR/翻訳子ウィンドウから共有 ViewerState 経由でページ送りされた際に、独立 Context
        // のこの窓を起こせるよう毎フレーム自身の ctx を保持しておく。
        self.viewer_egui_ctx = Some(ui.ctx().clone());
        // フェーズ6-E: poll_resize_redecode()はエクスプローラー窓のlogic()からしか
        // 呼ばれていなかったため、ビューアー窓だけを操作している間はエクスプローラー窓が
        // 再描画されずデバウンスが発火しないバグがあった。ビューアー窓自身の毎フレームでも
        // 呼ぶことで、エクスプローラー窓の再描画タイミングに依存しないようにする。
        self.poll_resize_redecode(ui.ctx());

        // 設定ダイアログ表示中は、エクスプローラー窓と合わせてビューアー窓側の操作も
        // ブロックする。独立 OS 窓（別 egui::Context）なので winit_app 側の入力横取りは
        // 使わない。egui::Modal はレイヤー順で「後に出した方が最前面」になるため、通常の
        // viewer.show() より後に出しても既に処理済みのウィジェットの入力は防げない
        // （同一フレーム内で先に走った側が先に入力を消費してしまう）。そのため
        // viewer.show() 自体を呼ばず、Modal だけを描いて操作を完全に止める。
        if self.settings_is_open() {
            egui::Modal::new(egui::Id::new("viewer_settings_blocked")).show(ui.ctx(), |ui| {
                ui.label(i18n::t().settings_viewer_blocked());
            });
            return;
        }

        // エクスプローラー窓が起きていなくてもページ送りが進むよう、
        // ここでワーカー結果回収（res_rx drain）と先読みを回す。
        self.pump_viewer_pages();
        // 窓ごとに独立した egui::Context を持つ構成のため、サムネイルバー用テクスチャは
        // 必ずビューアー窓自身の ctx(=ui.ctx()) で load_texture する。self.egui_ctx は
        // エクスプローラー窓側の Context であり、そちらで作ったテクスチャはビューアー窓の
        // Painter からは見えない（テクスチャがデコードはできても描画されない原因だった）。
        self.pump_thumbbar_entries(ui.ctx());

        // ツールバーの翻訳トグルボタンは、セッション内で疎通確認済み(URL一致)かつ
        // 翻訳モデルが選択済みの場合のみ有効化する。
        let translate_toggle_enabled = self.translate_conn_verified && !self.translate_cfg.translation_model.trim().is_empty();
        let output = {
            let mut viewer_guard = self.viewer.lock().unwrap();
            let mut page_cache_guard = self.page_cache.lock().unwrap();
            let mut cfg_guard = self.viewer_cfg.lock().unwrap();
            if let Some(viewer) = viewer_guard.as_mut() {
                // 失敗したのが今の世代（作り直し中ならその世代も）のページだけを渡す。
                let generations = [Some(self.active_decode_generation), self.preparing_decode_generation];
                let failed = viewer
                    .visible_original_indices()
                    .into_iter()
                    .filter(|&page_index| {
                        generations.into_iter().flatten().any(|generation| {
                            self.failed_loads.contains(&crate::decode_jobs::DecodeJobKey {
                                archive_path: viewer.archive_path().clone(),
                                page_index,
                                generation,
                            })
                        })
                    })
                    .collect();
                viewer.set_failed_pages(failed);
            }
            match viewer_guard.as_mut() {
                Some(viewer) => viewer.show(
                    ui,
                    &mut *page_cache_guard,
                    self.active_decode_generation,
                    self.preparing_decode_generation,
                    &mut *cfg_guard,
                    &self.config.keymap,
                    self.translate_window_open,
                    translate_toggle_enabled,
                ),
                None => return,
            }
        };

        if output.toggle_translate_window {
            self.translate_window_open = !self.translate_window_open;
        }

        self.maybe_autoopen_translate_window();

        // ビューアー窓自身の通常操作（矢印キー等、viewer.show()内部で完結しoutput.navには
        // 出てこない）でページが変わった場合、独立Contextの子ウィンドウには何も伝わらず
        // フォーカスするまで再描画されない。可視ページ集合の変化を検知して明示的に起こす。
        let current_keys_for_translate = self.current_page_keys();
        if current_keys_for_translate != self.translate_last_seen_parent_keys {
            self.translate_last_seen_parent_keys = current_keys_for_translate;
            if let Some(ctx) = &self.translate_egui_ctx {
                ctx.request_repaint();
            }
        }

        if let Some(slots) = output.save_slots {
            self.viewer_slots = slots;
            self.persist_state();
        }

        if let Some(v) = output.launch_x11_change {
            self.config.launch_x11 = v;
            self.persist_state();
        }

        if let Some(v) = output.default_slot_change {
            self.config.default_slot = v;
            self.persist_state();
        }

        if output.tool_palette_changed || output.magnifier_settings_changed {
            self.persist_state();
        }

        if let Some((id, kb)) = output.palette_key_assign {
            self.config.keymap.assign_palette_keyboard(&id, kb);
            self.config.keymap.save(&self.config.config_root);
        }

        if let Some(action) = output.spread_save_action {
            self.handle_spread_save_action(action);
        }

        if let Some(action) = output.sort_save_action {
            self.handle_sort_save_action(action);
        }

        if let Some(action) = output.thumbnail_save_action {
            self.handle_thumbnail_save_action(action);
        }

        if let Some(action) = output.bookmark_save_action {
            self.handle_bookmark_save_action(action);
        }

        if let Some(action) = output.rating_save_action {
            self.handle_rating_save_action(action);
        }

        if output.favorite_add_requested {
            self.handle_favorite_add_request();
        }

        let had_nav = output.nav != ViewerNav::None;
        if output.close_requested {
            self.deactivate_tag_main_edit();
            self.flush_current_sort_if_changed();
            self.flush_current_bookmark_if_enabled();
            *self.viewer.lock().unwrap() = None;
            self.resort_keeping_selection();
            controller::request_status_update(&self.status_update_requested);
            self.egui_ctx.request_repaint();
        } else if had_nav {
            self.handle_viewer_nav(output.nav);
            controller::request_status_update(&self.status_update_requested);
            self.egui_ctx.request_repaint();
        }
    }

    /// アーカイブ内サムネイルバー用: ワーカー結果の回収と、未取得エントリの要求送出。
    /// サムネイルバー配置が「表示なし」、またはアーカイブが1件以下の場合は要求を出さない
    /// （設定タブの表示条件と揃える）。
    fn pump_thumbbar_entries(&mut self, viewer_ctx: &egui::Context) {
        let results: Vec<EntryThumbResult> =
            std::iter::from_fn(|| self.entry_thumb_res_rx.try_recv().ok()).collect();

        let mut viewer_guard = self.viewer.lock().unwrap();
        let Some(viewer) = viewer_guard.as_mut() else { return; };

        for result in results {
            if result.archive_path == *viewer.archive_path() {
                viewer.set_thumb_result(viewer_ctx, result.original_index, result.rgba);
            }
        }

        let (thumbbar_pos, edge) = {
            let cfg = self.viewer_cfg.lock().unwrap();
            (cfg.thumbbar_pos, cfg.thumbbar_thumb_size)
        };
        if thumbbar_pos == ThumbbarPos::None || viewer.entries().len() <= 1 {
            return;
        }

        let archive_path = viewer.archive_path().clone();
        let is_raw_file = viewer.is_raw_file();
        for original_index in viewer.thumbbar_missing_indices() {
            let Some(entry_name) = viewer.entry_name_for(original_index) else { continue; };
            let req = EntryThumbRequest {
                archive_path: archive_path.clone(),
                entry_name: entry_name.to_string(),
                original_index,
                is_raw_file,
                edge,
                file_cache_entry: None,
            };
            dispatch_thumb_request(
                &self.file_cache,
                &self.file_cache_pending,
                &mut self.deferred_archive_requests,
                &self.entry_thumb_req_tx,
                req,
                viewer,
            );
        }
    }

    /// ビューアー独立窓パスからのページワーカー結果回収（res_rx drain）と先読み。
    /// エクスプローラー窓の poll_workers / prefetch_pages が起きていない間でもページを進める。
    fn pump_viewer_pages(&mut self) {
        let results: Vec<LoadResult> =
            std::iter::from_fn(|| self.res_rx.lock().unwrap().try_recv().ok()).collect();
        if !results.is_empty() {
            let (cur_path, cur_idx) = self.viewer.lock().unwrap().as_ref()
                .map(|v| {
                    let lo = v.spread_lo().max(0) as usize;
                    let orig = v.entries().get(lo).map(|e| e.original_index).unwrap_or(0);
                    (v.archive_path().clone(), orig)
                })
                .unwrap_or_default();
            for result in results {
                if result.generation != self.active_decode_generation
                    && Some(result.generation) != self.preparing_decode_generation
                {
                    crate::log_common!(
                        "[page-cache] discarded stale result generation={} current={} path={:?} index={}",
                        result.generation, self.decode_generation, result.archive_path, result.index,
                    );
                    continue;
                }
                self.pending_loads.lock().unwrap()
                    .remove(&(result.archive_path.clone(), result.index));
                let failed_key = crate::decode_jobs::DecodeJobKey {
                    archive_path: result.archive_path.clone(),
                    page_index: result.index,
                    generation: result.generation,
                };
                match result.outcome {
                    DecodeJobOutcome::Ready(content) => {
                        self.failed_loads.remove(&failed_key);
                        let mut cache = self.page_cache.lock().unwrap();
                        if let Some(meta) = result.meta {
                            cache.record_meta(&result.archive_path, result.index, meta);
                        }
                        cache.insert(
                            result.archive_path,
                            result.index,
                            result.generation,
                            content,
                            &cur_path,
                            cur_idx,
                        );
                    }
                    DecodeJobOutcome::Failed => {
                        self.failed_loads.insert(failed_key);
                    }
                    DecodeJobOutcome::Cancelled => {}
                }
            }
        }
        self.prefetch_pages();
    }

    /// direction(+1/-1) 方向に from_idx から次の有効ファイルを探す。
    /// キャッシュ済み無効ZIPはスキップ、未判定は ViewerState::new() で確認して無効なら登録しスキップ。
    fn find_next_valid(&mut self, from_idx: usize, direction: i32) -> Option<(usize, ViewerState)> {
        let mut skip_idx = from_idx;
        loop {
            match controller::find_next_file(
                &self.archives,
                &self.raw_image_files,
                &self.invalid_archives,
                skip_idx,
                direction,
            ) {
                None => return None,
                Some((idx, path, true)) => {
                    return Some((idx, ViewerState::new_raw(path, self.viewer_slots, self.config.default_slot)));
                }
                Some((idx, path, false)) => {
                    if !self.check_memory_budget(&path) {
                        // ダイアログ表示フラグは check_memory_budget 内で立つ。
                        // invalid_archives には永続マークせず、現在のファイルに留まる。
                        return None;
                    }
                    match ViewerState::new(path.clone(), self.viewer_slots, self.config.default_slot) {
                        Some(state) => return Some((idx, state)),
                        None => {
                            self.mark_archive_invalid(&path);
                            skip_idx = idx;
                        }
                    }
                }
            }
        }
    }

    fn handle_viewer_nav(&mut self, nav: ViewerNav) {
        // 仮想アーカイブ（フォルダ本アクセス）は隣接ファイルへの遷移対象を持たない
        // （そもそも「次のアーカイブファイル」という概念が成立しない）ため、
        // 最終/先頭ページでのファイル間ナビゲーション要求はそこで止める。
        if nav != ViewerNav::None {
            let is_virtual_book = self.viewer.lock().unwrap().as_ref().is_some_and(|v| v.is_virtual_book());
            if is_virtual_book {
                return;
            }
        }
        match nav {
            ViewerNav::None => {}
            ViewerNav::PrevFile => {
                if let Some(from) = self.selected_archive_index {
                    if let Some((idx, state)) = self.find_next_valid(from, -1) {
                        self.selected_archive_index = Some(idx);
                        self.open_viewer(state);
                    } else if !self.memory_warning_open {
                        // メモリ見積もり超過が原因の場合は memory_warning ダイアログの方を
                        // 表示するため、「これ以上開けない」トーストは出さない。
                        if let Some(v) = self.viewer.lock().unwrap().as_mut() {
                            v.set_toast(i18n::t().toast_no_prev().to_string());
                        }
                    }
                }
            }
            ViewerNav::NextFile => {
                if let Some(from) = self.selected_archive_index {
                    if let Some((idx, state)) = self.find_next_valid(from, 1) {
                        self.selected_archive_index = Some(idx);
                        self.open_viewer(state);
                    } else if !self.memory_warning_open {
                        if let Some(v) = self.viewer.lock().unwrap().as_mut() {
                            v.set_toast(i18n::t().toast_no_next().to_string());
                        }
                    }
                }
            }
        }
    }

    /// 右クリックメニューでの見開き設定保存操作を反映する（DB書き込み/削除＋メモリ上のキャッシュ更新）。
    fn handle_spread_save_action(&mut self, action: crate::controller::SpreadSaveAction) {
        let Some(db) = self.spread_db.clone() else { return };
        let mut viewer_guard = self.viewer.lock().unwrap();
        let Some(viewer) = viewer_guard.as_mut() else { return };
        let archive_path = viewer.archive_path().clone();
        let filename = match viewer.archive_path().file_name().and_then(|n| n.to_str()) {
            Some(f) => f.to_string(),
            None => return,
        };
        let archive_dir = viewer.archive_path().parent()
            .unwrap_or(&self.current_dir)
            .to_path_buf();
        let is_current_dir = archive_dir == self.current_dir;
        let disable = |viewer: &mut ViewerState, spread_states: &mut HashMap<String, (PageMode, i32)>, db: &Arc<Mutex<redb::Database>>, dir: &std::path::Path, filename: &str, update_cache: bool| {
            crate::spread_state::remove_spread(db, dir, filename);
            viewer.set_saved_spread(None);
            if update_cache {
                spread_states.remove(filename);
            }
        };

        use crate::controller::SpreadSaveAction;
        match action {
            SpreadSaveAction::Enable => {
                let (mode, current_offset) = viewer.current_spread_snapshot();
                let offset = crate::view_reader::normalize_saved_spread_offset(current_offset);
                crate::spread_state::write_spread(&db, &archive_dir, &filename, mode, offset);
                viewer.set_saved_spread(Some((mode, offset)));
                if is_current_dir {
                    self.spread_states.insert(filename, (mode, offset));
                }
            }
            SpreadSaveAction::Disable => {
                disable(viewer, &mut self.spread_states, &db, &archive_dir, &filename, is_current_dir);
            }
            SpreadSaveAction::Overwrite => {
                let (mode, current_offset) = viewer.current_spread_snapshot();
                let offset = crate::view_reader::normalize_saved_spread_offset(current_offset);
                if mode == PageMode::Single {
                    disable(viewer, &mut self.spread_states, &db, &archive_dir, &filename, is_current_dir);
                } else {
                    crate::spread_state::write_spread(&db, &archive_dir, &filename, mode, offset);
                    viewer.set_saved_spread(Some((mode, offset)));
                    if is_current_dir {
                        self.spread_states.insert(filename, (mode, offset));
                    }
                }
            }
        }
        drop(viewer_guard);
        self.refresh_saved_archive_settings(&archive_path);
    }

    /// 右クリックメニューでのソート条件保存操作を反映する。
    fn handle_sort_save_action(&mut self, action: crate::controller::SortSaveAction) {
        let db = self.spread_db.clone();
        let mut viewer_guard = self.viewer.lock().unwrap();
        let Some(viewer) = viewer_guard.as_mut() else { return };
        let archive_path = viewer.archive_path().clone();
        let filename = match viewer.archive_path().file_name().and_then(|n| n.to_str()) {
            Some(f) => f.to_string(),
            None => return,
        };
        let archive_dir = viewer.archive_path().parent()
            .unwrap_or(&self.current_dir)
            .to_path_buf();
        let is_current_dir = archive_dir == self.current_dir;

        match action {
            crate::controller::SortSaveAction::Enable => {
                let Some(db) = db else { return };
                let (key, ascending) = viewer.current_sort_snapshot();
                crate::spread_state::write_archive_sort(
                    &db,
                    &archive_dir,
                    &filename,
                    key,
                    ascending,
                );
                viewer.set_saved_sort(Some((key, ascending)));
                if is_current_dir {
                    self.archive_sort_states.insert(filename, (key, ascending));
                }
            }
            crate::controller::SortSaveAction::Disable => {
                if let Some(db) = db {
                    crate::spread_state::remove_archive_sort(&db, &archive_dir, &filename);
                }
                viewer.clear_saved_sort();
                if is_current_dir {
                    self.archive_sort_states.remove(&filename);
                }
            }
        }
        drop(viewer_guard);
        self.refresh_saved_archive_settings(&archive_path);
    }

    /// 右クリックメニューでのしおり保存トグル操作を反映する。
    /// 位置(last_entry_name等)の保存はここでは行わない（離脱時保存フックの責務）。
    fn handle_bookmark_save_action(&mut self, action: crate::controller::BookmarkSaveAction) {
        let Some(db) = self.spread_db.clone() else { return };
        let mut viewer_guard = self.viewer.lock().unwrap();
        let Some(viewer) = viewer_guard.as_mut() else { return };
        let archive_path = viewer.archive_path().clone();
        let Some(filename) = archive_path.file_name().and_then(|n| n.to_str()) else { return };
        let archive_dir = archive_path.parent()
            .unwrap_or(&self.current_dir)
            .to_path_buf();

        match action {
            crate::controller::BookmarkSaveAction::Enable => {
                crate::spread_state::write_bookmark_enabled(&db, &archive_dir, filename, true);
                viewer.set_saved_bookmark_enabled(true);
            }
            crate::controller::BookmarkSaveAction::Disable => {
                crate::spread_state::remove_bookmark(&db, &archive_dir, filename);
                viewer.set_saved_bookmark_enabled(false);
            }
        }
        drop(viewer_guard);
        self.refresh_saved_archive_settings(&archive_path);
    }

    /// 評価オーバーレイでの操作をDBへ反映する。評価は絶対値で保存する（冪等）。
    /// 未評価に戻した場合は、書込み成功後にビューアー窓のトーストで通知する。
    fn handle_rating_save_action(&mut self, action: crate::controller::RatingSaveAction) {
        let Some(db) = self.spread_db.clone() else { return };
        let mut viewer_guard = self.viewer.lock().unwrap();
        let Some(viewer) = viewer_guard.as_mut() else { return };
        let archive_path = viewer.archive_path().clone();
        let Some(filename) = archive_path.file_name().and_then(|n| n.to_str()) else { return };
        let archive_dir = archive_path.parent()
            .unwrap_or(&self.current_dir)
            .to_path_buf();

        match action {
            crate::controller::RatingSaveAction::Set(half) => {
                crate::spread_state::write_archive_rating(&db, &archive_dir, filename, half);
            }
            crate::controller::RatingSaveAction::Clear => {
                // 既に未評価でも毎回通知する（押した結果を必ず返す）
                if crate::spread_state::write_archive_rating(&db, &archive_dir, filename, 0) {
                    viewer.set_toast(i18n::t().toast_rating_cleared().to_string());
                }
            }
        }
        drop(viewer_guard);
        self.refresh_rating_cache(&archive_path);
    }

    /// 右クリックメニュー「お気に入りに追加」を処理する。フォルダ選択等は行わず、
    /// 未整理のお気に入りへの新規登録のみを行うワンアクション。既に何らかの形で
    /// （未整理・フォルダ割当済みいずれでも）登録済みの場合は何もしない。
    /// フォルダ選択・詳細設定はエクスプローラー部のお気に入り詳細ダイアログに委ねる。
    /// 結果はビューアー窓のトーストで通知する。
    fn handle_favorite_add_request(&mut self) {
        let t = i18n::t();
        let mut viewer_guard = self.viewer.lock().unwrap();
        let Some(viewer) = viewer_guard.as_mut() else { return };
        let archive_path = viewer.archive_path().clone();
        let Some(filename) = archive_path.file_name().and_then(|n| n.to_str()) else {
            viewer.set_toast(t.favorite_quick_add_toast_error().to_string());
            return;
        };
        let archive_dir = archive_path.parent()
            .unwrap_or(&self.current_dir)
            .to_path_buf();
        let Some(db) = self.spread_db.clone() else {
            viewer.set_toast(t.favorite_quick_add_toast_error().to_string());
            return;
        };

        if crate::favorites::get_membership(&db, &archive_dir, filename).is_some() {
            viewer.set_toast(t.favorite_quick_add_toast_already().to_string());
            return;
        }
        crate::favorites::set_membership(&db, &archive_dir, filename, &[]);
        viewer.set_toast(t.favorite_quick_add_toast_success().to_string());
        drop(viewer_guard);

        // commit_favorite_detail_dialog と同じ後処理（お気に入りサムネ表示・
        // お気に入り一覧の追従・スティッキーソートの反映）をなぞる。
        if archive_dir == self.current_dir {
            self.favorite_states.insert(filename.to_string(), Vec::new());
        }
        if let Some(selection) = self.viewing_favorites {
            self.enter_favorite_view(selection);
        } else {
            if self.viewing_search.is_some()
                || self.viewing_similar.is_some()
                || self.folder_pane_tab == FolderPaneTab::TagSearch
            {
                self.cross_view_favorite_markers =
                    crate::favorites::memberships_for_paths(&db, &self.archives);
            }
            self.sort_archives();
        }
    }

    /// 登録サムネイルページの永続化だけを行う。画像キャッシュの差し替えは次フェーズで接続する。
    fn handle_thumbnail_save_action(&mut self, action: crate::controller::ThumbnailSaveAction) {
        let Some(db) = self.spread_db.clone() else { return };
        let mut viewer_guard = self.viewer.lock().unwrap();
        let Some(viewer) = viewer_guard.as_mut() else { return };
        let archive_path = viewer.archive_path().clone();
        let Some(filename) = archive_path.file_name().and_then(|n| n.to_str()) else { return };
        let archive_dir = archive_path.parent().unwrap_or(&self.current_dir);

        let mut selected_selection = None;
        let mut changed = false;
        match action {
            crate::controller::ThumbnailSaveAction::Enable { selection } => {
                // UIで解決した値を盲信せず、書き込み直前にも実エントリの存在を確認する。
                if viewer.entries().iter().any(|entry| entry.entry_name == selection.entry_name) {
                    crate::spread_state::write_thumbnail_selection(
                        &db, archive_dir, filename, &selection,
                    );
                    selected_selection = Some(selection.clone());
                    viewer.set_saved_thumbnail_selection(Some(selection));
                    changed = true;
                }
            }
            crate::controller::ThumbnailSaveAction::Disable => {
                crate::spread_state::remove_thumbnail_selection(&db, archive_dir, filename);
                viewer.set_saved_thumbnail_selection(None);
                changed = true;
            }
        }
        if !changed {
            return;
        }
        let archive_dir = archive_dir.to_path_buf();
        drop(viewer_guard);
        self.refresh_saved_archive_settings(&archive_path);

        let cache_db = if archive_dir == self.current_dir {
            self.cache_db.clone()
        } else {
            crate::neko_dir::neko_dir_for(&archive_dir, &self.config).and_then(|neko_dir| {
                crate::neko_dir::open_cache_db_if_exists(&neko_dir, &archive_dir)
            })
        };
        if let Some(db) = &cache_db {
            let desired_source = selected_selection.as_ref()
                .map(crate::cache::thumbnail_selection_cache_key)
                .unwrap_or_default();
            crate::neko_dir::reset_thumb_for_source(db, filename, &desired_source);
        }
        let generation_state = cache_db.as_ref().map_or(
            crate::neko_dir::ThumbnailGenerationState {
                requested_edge: self.config.thumb_size,
                requested_filter: self.config.thumb_filter.thumbnail_cache_id(),
            },
            |db| crate::neko_dir::thumbnail_generation_state(
                db,
                self.config.thumb_size,
                self.config.thumb_filter.thumbnail_cache_id(),
            ),
        );
        if archive_dir == self.current_dir {
            self.thumb_generation_state = generation_state;
        }
        // 旧画像は表示したまま、対象限定で新しい登録値を即時再生成する。
        // 成功した結果を受信した時点でGPUテクスチャも差し替える。
        self.thumb_pending.remove(&archive_path);
        self.thumb_failed.remove(&archive_path);
        if self.thumb_req_tx.try_send(crate::cache::ThumbRequest {
            archive_path: archive_path.clone(),
            db: cache_db,
            is_raw_file: false,
            thumbnail_selection: selected_selection,
            requested_edge: self.config.thumb_size,
            requested_filter: self.config.thumb_filter,
            generation_token: None,
            session_id: self.thumb_session.load(std::sync::atomic::Ordering::Acquire),
            is_tag_preview: false,
        }).is_ok() {
            self.thumb_pending.insert(archive_path);
        }
        self.egui_ctx.request_repaint();
    }

    /// 保存ONかつ現在値に変更がある場合だけ、現在のアーカイブの保存値を上書きする。
    /// ViewerStateを破棄・置換する直前の全経路から呼ぶ。
    pub(super) fn flush_current_sort_if_changed(&mut self) {
        let Some(db) = self.spread_db.clone() else { return };
        let mut viewer_guard = self.viewer.lock().unwrap();
        let Some(viewer) = viewer_guard.as_mut() else { return };
        if !viewer.sort_save_changed() {
            return;
        }
        let archive_path = viewer.archive_path().clone();
        let Some(filename) = archive_path.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
            return;
        };
        let archive_dir = archive_path.parent()
            .unwrap_or(&self.current_dir)
            .to_path_buf();
        let (key, ascending) = viewer.current_sort_snapshot();
        crate::spread_state::write_archive_sort(&db, &archive_dir, &filename, key, ascending);
        viewer.set_saved_sort(Some((key, ascending)));
        if archive_dir == self.current_dir {
            self.archive_sort_states.insert(filename, (key, ascending));
        }
        drop(viewer_guard);
        self.refresh_saved_archive_settings(&archive_path);
    }

    /// しおり保存ONの場合だけ、現在のアーカイブの閲覧位置を書き込む。
    /// ViewerStateを破棄・置換する直前の全経路から呼ぶ（flush_current_sort_if_changedと対）。
    pub(super) fn flush_current_bookmark_if_enabled(&mut self) {
        let Some(db) = self.spread_db.clone() else { return };
        let mut viewer_guard = self.viewer.lock().unwrap();
        let Some(viewer) = viewer_guard.as_mut() else { return };
        if !viewer.bookmark_save_toggle_on() {
            return;
        }
        let Some(entry_name) = viewer.current_bookmark_entry_name() else { return };
        let entry_name = entry_name.to_string();
        let archive_path = viewer.archive_path().clone();
        let Some(filename) = archive_path.file_name().and_then(|n| n.to_str()) else { return };
        let archive_dir = archive_path.parent()
            .unwrap_or(&self.current_dir)
            .to_path_buf();
        let archive_mtime = crate::neko_dir::file_mtime(&archive_path);
        crate::spread_state::write_bookmark_position(&db, &archive_dir, filename, &entry_name, archive_mtime);
    }

    /// アーカイブを開くときのソート: (保存済み, 設定の既定)。保存済みがあればそちらを使う。
    /// ビューアーを開くときと、詳細モードの内部サムネの並び（ビューアーと同じ順にする）で共有する。
    pub(super) fn archive_open_sort(
        &self,
        path: &std::path::Path,
    ) -> (Option<(crate::types::ReaderSortKey, bool)>, Option<(crate::types::ReaderSortKey, bool)>) {
        let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let archive_dir = path.parent().unwrap_or(&self.current_dir);
        let saved = if archive_dir == self.current_dir {
            self.archive_sort_states.get(filename).copied()
        } else {
            self.spread_db.as_ref().and_then(|db| crate::spread_state::read_archive_sort(db, archive_dir, filename))
        };
        let default = {
            let cfg = self.viewer_cfg.lock().unwrap();
            cfg.default_sort_key.map(|key| (key, cfg.default_sort_ascending))
        };
        (saved, default)
    }

    /// ビューアを開く（ページキャッシュクリア・ファイルキャッシュ投入・フォーカス要求を一括処理）
    pub(super) fn open_viewer(&mut self, mut state: ViewerState) {
        // 虫眼鏡モードは、ビューアーを閉じる・別のファイルへ移ると解除する（同一アーカイブ内の
        // ページ送りでのみ維持）。デコード目標の巻き戻しは poll_magnifier_toggle が変化を拾って行う。
        {
            let mut cfg = self.viewer_cfg.lock().unwrap();
            cfg.magnifier_on = false;
        }
        self.deactivate_tag_main_edit();
        // 詳細窓は、ほかの画像・アーカイブを開いた時点で片づける。
        self.close_detail_windows();
        self.flush_current_sort_if_changed();
        self.flush_current_bookmark_if_enabled();
        let path = state.archive_path().clone();
        let open_at = self.open_at_entry.take().filter(|(p, _)| *p == path).map(|(_, entry)| entry);
        self.failed_loads.retain(|key| key.archive_path != path);
        let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let archive_dir = path.parent().unwrap_or(&self.current_dir);
        let (saved_sort, default_sort) = self.archive_open_sort(&path);
        if let Some((key, ascending)) = saved_sort {
            state.restore_saved_sort(key, ascending);
            state.set_saved_sort(Some((key, ascending)));
        } else if let Some((key, ascending)) = default_sort {
            // 保存済みが無いときだけ、設定の既定ソート（指定がある場合）を使う。
            // 保存はONにならない（saved_sortはNoneのまま）。指定なしなら従来どおり名前・昇順。
            state.restore_saved_sort(key, ascending);
        }
        let saved_spread = if archive_dir == self.current_dir {
            self.spread_states.get(filename).copied()
        } else {
            self.spread_db.as_ref().and_then(|db| {
                crate::spread_state::read_spread(db, archive_dir, filename)
            })
        };
        if let Some((mode, offset)) = saved_spread {
            let mut cfg = self.viewer_cfg.lock().unwrap();
            state.restore_saved_spread(mode, offset, &mut cfg);
            state.set_saved_spread(Some((mode, offset)));
        }
        // しおり復帰は見開き設定復元の後で行う。restore_saved_spread は
        // spread_base を問答無用で0にリセットするため、先に済ませておかないと
        // しおりのジャンプ先ページが上書きされて冒頭に戻ってしまう。
        let bookmark = self.spread_db.as_ref()
            .and_then(|db| crate::spread_state::read_bookmark(db, archive_dir, filename));
        state.set_saved_bookmark_enabled(bookmark.as_ref().is_some_and(|b| b.enabled));
        // last_entry_name が空 = まだ一度も離脱時保存が走っていない（トグルONにしただけ）。
        // この場合は復帰対象なし・失敗でもないので黙って冒頭から始める。
        // 詳細モードの内部サムネのダブルクリックで開いたときは、押したページをしおりより優先する
        // （しおりの記録はそのまま。見つからなければ従来どおりしおりへ）。
        let jumped = open_at.is_some_and(|entry| state.restore_bookmark_position(&entry));
        if !jumped && let Some(bookmark) = bookmark.filter(|b| b.enabled && !b.last_entry_name.is_empty()) {
            // 保存時と同じ内容か。FPが分かれば内容の一致で、不明なら更新日時の一致で判定する。
            let file_fp = self.spread_db.as_ref()
                .and_then(|db| crate::file_identity::ensure_record(db, archive_dir, filename))
                .and_then(|rec| rec.fp);
            let mtime_ok = crate::spread_state::bookmark_matches_file(
                &bookmark,
                file_fp,
                crate::neko_dir::file_mtime(&path),
            );
            // ソート順（保存済み or デフォルト）は直前の restore_saved_sort で確定済み。
            // ここでの entry_name 検索は、その確定後の一覧に対して行われる。
            let restored = mtime_ok && state.restore_bookmark_position(&bookmark.last_entry_name);
            if restored {
                state.set_toast(i18n::t().toast_bookmark_restored().to_string());
            } else {
                if let Some(db) = self.spread_db.as_ref() {
                    crate::spread_state::clear_bookmark_position(db, archive_dir, filename);
                }
                state.set_toast(i18n::t().toast_bookmark_invalidated().to_string());
            }
        }
        // 訪問回数は生画像ファイルも含めて+1する（サムネ帯の「訪問回数」用）。
        // 評価は生画像の対象外なので、保存値の表示反映はアーカイブだけ。
        // 評価はここでは書き換えない（触るまで未評価の状態を維持する）。
        if let Some(db) = self.spread_db.as_ref() {
            crate::spread_state::record_archive_visit(db, archive_dir, filename);
            let rating = crate::spread_state::read_archive_rating(db, archive_dir, filename);
            // サムネ帯の訪問回数を即反映する
            self.archive_rating_cache.insert(path.clone(), rating);
            if !state.is_raw_file() {
                state.set_saved_rating(rating.map_or(0, |r| r.rating_half));
            }
        }
        let saved_thumbnail_selection = self.spread_db.as_ref().and_then(|db| {
            crate::spread_state::read_thumbnail_selection(db, archive_dir, filename)
        });
        // アーカイブ更新で登録先が消えた場合は未登録として扱い、壊れた値も掃除する。
        if saved_thumbnail_selection.as_ref().is_some_and(|saved| {
            !state.entries().iter().any(|entry| entry.entry_name == saved.entry_name)
        }) {
            if let Some(db) = &self.spread_db {
                crate::spread_state::remove_thumbnail_selection(db, archive_dir, filename);
            }
            state.set_saved_thumbnail_selection(None);
        } else {
            state.set_saved_thumbnail_selection(saved_thumbnail_selection);
        }
        self.pending_loads.lock().unwrap().clear();
        *self.viewer.lock().unwrap() = Some(state);
        self.ensure_file_cached(path);
        self.viewer_focus_requested = true;
    }

    /// OCRリクエストの完了/失敗をポーリングする。子ウィンドウ（[再取得]ボタン）からの
    /// リクエストのみが対象（Phase5でビューアー側テストUIの手動実行導線は撤去した）。
    /// 子ウィンドウが閉じていて誰も呼ばなくても、次に開いたときのrender_translate_windowで
    /// 追いついて処理される。
    fn poll_translate_ocr(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.translate_ocr_rx else { return };
        let Ok(msg) = rx.try_recv() else { return };
        match msg {
            crate::translate::OcrMsg::Result(page) => {
                // 要求時点のページへ保存する（待機中にページ送りされても取り違えないよう
                // trigger_child_ocr_retry側で退避しておいたキーを使う）。
                if let Some((archive_path, orig)) = self.translate_ocr_inflight_key.take() {
                    self.save_ocr_text_for(&archive_path, orig, &page.lines);
                    if self.translate_child_cursor.as_ref() == Some(&(archive_path, orig)) {
                        self.sync_child_ocr_display();
                    }
                }
                self.translate_ocr_status = if page.raw_fallback {
                    Some(i18n::t().translate_overlay_fallback_notice().to_string())
                } else {
                    None
                };
                if let Some(next) = self.translate_ocr_queue.pop_front() {
                    self.start_ocr_for(ctx, next);
                }
            }
            crate::translate::OcrMsg::Failed(e) => {
                self.translate_ocr_status = Some(format!("{}: {e}", i18n::t().translate_overlay_failed_prefix()));
                self.translate_ocr_inflight_key = None;
                self.translate_ocr_queue.clear();
            }
        }
        self.translate_ocr_rx = None;
    }

    /// キュー内の次の1ページ分のOCRリクエストを実際に発火する。
    fn start_ocr_for(&mut self, ctx: &egui::Context, key: (std::path::PathBuf, usize)) {
        let Some(rgba) = self.full_res_page_rgba_at(&key.0, key.1) else {
            self.translate_ocr_status = Some(i18n::t().translate_overlay_no_page().to_string());
            return;
        };
        let image = image::DynamicImage::ImageRgba8(rgba);
        self.translate_ocr_status = Some(i18n::t().translate_overlay_running().to_string());
        self.translate_ocr_inflight_key = Some(key);
        self.translate_ocr_rx = Some(crate::translate::spawn_ocr_request(
            ctx.clone(),
            self.translate_cfg.base_url.clone(),
            self.translate_cfg.ocr_model.clone(),
            image,
        ));
    }

    /// 現在表示中の全ページ(見開き時は2件、単独ページなら1件)を
    /// (アーカイブパス, original_index)の一覧として、entries順(=読み順どおり)に返す。
    fn current_page_keys(&self) -> Vec<(std::path::PathBuf, usize)> {
        let viewer_guard = self.viewer.lock().unwrap();
        let Some(viewer) = viewer_guard.as_ref() else { return Vec::new() };
        let path = viewer.archive_path().clone();
        viewer.visible_original_indices().into_iter().map(|orig| (path.clone(), orig)).collect()
    }

    /// OCR用: 表示解像度に依存しない原寸デコードで指定ページのRGBA画像を取得する。
    /// 通常表示用のpage_cache（ビューアー窓の実描画サイズへ縮小済み）とは別に、都度
    /// アーカイブから直接デコードする（OCR専用、呼び出し頻度が低いため通常のprefetch/
    /// キャッシュ経路には乗せない）。アニメーションページはOCR対象外。
    fn full_res_page_rgba_at(&self, archive_path: &std::path::Path, original_index: usize) -> Option<image::RgbaImage> {
        let entry_name = {
            let viewer_guard = self.viewer.lock().unwrap();
            let viewer = viewer_guard.as_ref()?;
            if viewer.archive_path().as_path() != archive_path { return None; }
            viewer.entry_name_for(original_index)?.to_string()
        };
        let filter = self.config.viewer_filter.to_image_filter();
        let exif_enabled = self.viewer_cfg.lock().unwrap().exif_orientation_enabled;
        crate::cache::decode_full_res_static_page(
            archive_path,
            &entry_name,
            filter,
            self.cache_budget_bytes,
            self.anim_ring_bounds,
            self.config.anim_frame_hard_limit_mb * 1024 * 1024,
            exif_enabled,
        )
    }

    /// アーカイブパスからOCR txt保存先のキャッシュディレクトリを解決する。
    /// キャッシュ無効設定(cache_root未設定)の環境ではNone（永続化自体をスキップ）。
    fn translate_neko_dir_for(&self, archive_path: &std::path::Path) -> Option<std::path::PathBuf> {
        let dir = archive_path.parent()?;
        crate::neko_dir::neko_dir_for(dir, &self.config)
    }

    fn save_ocr_text_for(&self, archive_path: &std::path::Path, original_index: usize, lines: &[String]) {
        let Some(neko_dir) = self.translate_neko_dir_for(archive_path) else { return };
        let Some(filename) = archive_path.file_name().and_then(|n| n.to_str()) else { return };
        let _ = crate::translate::save_ocr_text(&neko_dir, filename, original_index, lines);
    }

    fn load_ocr_text_for(&self, archive_path: &std::path::Path, original_index: usize) -> Option<Vec<String>> {
        let neko_dir = self.translate_neko_dir_for(archive_path)?;
        let filename = archive_path.file_name().and_then(|n| n.to_str())?;
        crate::translate::load_ocr_text(&neko_dir, filename, original_index)
    }

    fn save_translated_text_for(&self, archive_path: &std::path::Path, original_index: usize, lines: &[String]) {
        let Some(neko_dir) = self.translate_neko_dir_for(archive_path) else { return };
        let Some(filename) = archive_path.file_name().and_then(|n| n.to_str()) else { return };
        let _ = crate::translate::save_translated_text(&neko_dir, filename, original_index, lines);
    }

    fn load_translated_text_for(&self, archive_path: &std::path::Path, original_index: usize) -> Option<Vec<String>> {
        let neko_dir = self.translate_neko_dir_for(archive_path)?;
        let filename = archive_path.file_name().and_then(|n| n.to_str())?;
        crate::translate::load_translated_text(&neko_dir, filename, original_index)
    }

    fn save_translate_lang_meta_for(&self, archive_path: &std::path::Path, source: crate::translate::TranslateLang, target: crate::translate::TranslateLang) {
        let Some(neko_dir) = self.translate_neko_dir_for(archive_path) else { return };
        let Some(filename) = archive_path.file_name().and_then(|n| n.to_str()) else { return };
        let _ = crate::translate::save_translate_lang_meta(&neko_dir, filename, source, target);
    }

    fn load_translate_lang_meta_for(&self, archive_path: &std::path::Path) -> Option<(crate::translate::TranslateLang, crate::translate::TranslateLang)> {
        let neko_dir = self.translate_neko_dir_for(archive_path)?;
        let filename = archive_path.file_name().and_then(|n| n.to_str())?;
        crate::translate::load_translate_lang_meta(&neko_dir, filename)
    }

    /// 現在のアーカイブに対応するOCR txtフォルダをOSのファイラーで開く
    /// （手動でのノイズ取り・整形をそのまま「翻訳の原本」として使ってもらうための導線）。
    fn open_translate_text_folder(&self) {
        let Some((archive_path, _)) = self.current_page_keys().into_iter().next() else { return };
        let Some(neko_dir) = self.translate_neko_dir_for(&archive_path) else { return };
        let Some(filename) = archive_path.file_name().and_then(|n| n.to_str()) else { return };
        crate::translate::open_in_file_manager(&crate::translate::ocr_text_dir(&neko_dir, filename));
    }
}

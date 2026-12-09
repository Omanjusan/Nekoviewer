//! タグパネルの入口「🏷 タグ管理」と、エクスプローラー中央に出す選択メニュー。
//!
//! 主導線は「自動タグ抽出」（大きな長方形）。副導線は、カード3枚（抽出用学習／抽出ルール定義・確認／タグ・カテゴリ編集）。
//! 状態（学習の件数・ルールの有効件数）は、カードのチップに出す。学習データが無いときは、色つきの一言で、学習をすすめる。

use crate::i18n;
use crate::tag_confirm_text as ctext;

use super::tag_scan::{IncrFirstChoice, TagScanMode};
use super::NekoviewApp;

impl NekoviewApp {
    /// タグ系の窓・モーダルを出す位置: エクスプローラー部（中央パネル）の中心。まだ測れていなければ画面中央。
    pub(super) fn explorer_center(&self, ctx: &egui::Context) -> egui::Pos2 {
        let r = self.tag_manager_area_rect;
        if r.is_positive() { r.center() } else { ctx.content_rect().center() }
    }

    /// `egui::Modal` の、エクスプローラー部中央に出す版。背後の暗幕は従来どおり画面全体。
    pub(super) fn explorer_modal(&self, ctx: &egui::Context, id: &'static str) -> egui::Modal {
        let area = egui::Area::new(egui::Id::new(id))
            .kind(egui::UiKind::Modal)
            .sense(egui::Sense::hover())
            .pivot(egui::Align2::CENTER_CENTER)
            .fixed_pos(self.explorer_center(ctx))
            .order(egui::Order::Foreground)
            .interactable(true);
        egui::Modal::new(egui::Id::new(id)).area(area)
    }

    /// タグパネル最上段の入口ボタン（左右中央）。押すと、エクスプローラー中央に選択メニュー（`draw_tag_entry_modal`）が開く。
    pub(super) fn draw_tag_entry_menu(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            if ui.button(i18n::render(|t| t.tag_panel_manager_button().to_string())).clicked() {
                self.tag_entry_menu_open = true;
                self.tag_incr_info = None;
            }
        });
    }

    /// エクスプローラー中央の選択メニュー。主導線「自動タグ抽出」を大きな長方形にし、学習・ルール・編集を、カードにして並べる。
    pub(super) fn draw_tag_entry_modal(&mut self, ctx: &egui::Context) {
        if !self.tag_entry_menu_open {
            return;
        }
        let learned = self.tag_learned.len();
        let enabled = self.can_start_tag_scan();
        let trial = self.tag_trial_active;
        let targets = self.tag_scan_targets().len();
        let incr = if enabled { Some(self.tag_incr_info()) } else { None };
        let incr_count = incr.map_or(0, |i| i.count);
        let (excluded_raw, excluded_invalid) = self.tag_scan_excluded();
        let excluded_total = excluded_raw + excluded_invalid;
        let rules_on = self.tag_rules.rules.iter().filter(|r| r.enabled).count();
        let rules_all = self.tag_rules.rules.len();
        let mut pick: Option<EntryPick> = None;
        let mut close = false;

        let modal = self.explorer_modal(ctx, "tag_entry_menu").show(ctx, |ui| {
            ui.set_width(MENU_W);
            // 見出し: 左にタイトル、中央に対象の件数、右端に閉じるボタン。
            let (head, _) = ui.allocate_exact_size(egui::vec2(MENU_W, 30.0), egui::Sense::hover());
            let mut left = ui.new_child(egui::UiBuilder::new().max_rect(head).layout(egui::Layout::left_to_right(egui::Align::Center)));
            left.heading(ctext::menu_title());
            // 中央: 対象の件数と、（あれば）除外の件数。除外はホバーで内訳を出す（下線が、その目印）。
            let font = egui::FontId::proportional(15.0);
            let weak = ui.visuals().weak_text_color();
            let scope = ui.painter().layout_no_wrap(ctext::menu_scope(targets), font.clone(), weak);
            let excluded = if excluded_total > 0 { Some(ui.painter().layout_no_wrap(ctext::menu_excluded(excluded_total), font, weak)) } else { None };
            let gap = 16.0;
            let total_w = scope.size().x + excluded.as_ref().map_or(0.0, |g| gap + g.size().x);
            let x0 = head.center().x - total_w / 2.0;
            let scope_w = scope.size().x;
            ui.painter().galley(egui::pos2(x0, head.center().y - scope.size().y / 2.0), scope, weak);
            if let Some(g) = excluded {
                let pos = egui::pos2(x0 + scope_w + gap, head.center().y - g.size().y / 2.0);
                let r = egui::Rect::from_min_size(pos, g.size());
                ui.painter().galley(pos, g, weak);
                ui.painter().hline(r.x_range(), r.bottom() + 1.0, egui::Stroke::new(1.0, weak));
                ui.interact(r, egui::Id::new("tag_entry_excluded"), egui::Sense::hover()).on_hover_text(i18n::as_ja(|| ctext::menu_excluded_hover(excluded_raw, excluded_invalid)));
            }
            let mut right = ui.new_child(egui::UiBuilder::new().max_rect(head).layout(egui::Layout::right_to_left(egui::Align::Center)));
            if close_button(&mut right).on_hover_text(i18n::as_ja(|| ctext::menu_close_hint())).clicked() {
                close = true;
            }
            ui.add_space(10.0);

            // 主導線。
            let reason = if trial {
                i18n::as_ja(|| i18n::render(|t| t.tag_scan_trial_hint().to_string()))
            } else {
                i18n::as_ja(|| i18n::render(|t| t.tag_scan_unavailable_hint().to_string()))
            };
            let full_hover = if enabled { "" } else { reason.as_str() };
            if main_button(ui, ctext::menu_main_title(), None, ctext::menu_main_sub(), ctext::menu_main_sub_disabled(), enabled, full_hover) {
                pick = Some(EntryPick::Scan(TagScanMode::Full));
            }
            ui.add_space(8.0);
            // インクリメンタル走査: 未処理が0件なら押せない（理由はホバー）。試用中などは全ファイル走査と同じ理由。
            let incr_enabled = enabled && incr_count > 0;
            // ホバー: 押せないときは理由。押せるときも、初回だけは、件数の数え方を説明する。
            let incr_reason = if !enabled {
                reason.clone()
            } else if incr_count == 0 {
                i18n::as_ja(|| ctext::menu_incr_none_hint().to_string())
            } else if incr.is_some_and(|i| i.first_run) {
                i18n::as_ja(|| ctext::menu_incr_first_hint().to_string())
            } else {
                String::new()
            };
            let incr_count_text = if enabled { Some(ctext::menu_incr_count(incr_count)) } else { None };
            let incr_disabled_sub = if enabled { ctext::menu_incr_sub_none() } else { ctext::menu_main_sub_disabled() };
            if main_button(ui, ctext::menu_incr_title(), incr_count_text.as_deref(), ctext::menu_incr_sub(), incr_disabled_sub, incr_enabled, &incr_reason) {
                pick = Some(EntryPick::Scan(TagScanMode::Incremental));
            }
            ui.add_space(14.0);

            // 副導線（カード3枚）。
            ui.label(egui::RichText::new(ctext::menu_group_label()).weak().size(13.0));
            ui.add_space(4.0);
            let gap = 10.0;
            let w = (MENU_W - gap * 2.0) / 3.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let learn_chip = i18n::render(|t| t.tag_learn_status(learned).to_string());
                let learn_hover = i18n::as_ja(|| i18n::render(|t| t.tag_learn_status_hover().to_string()));
                let advice = if learned == 0 { Some(ctext::menu_learn_advice()) } else { None };
                if card(ui, w, ctext::menu_learn_title(), ctext::menu_learn_desc(), advice, Some((&learn_chip, learned == 0)), &learn_hover) {
                    pick = Some(EntryPick::Learn);
                }
                let rules_chip = i18n::render(|t| t.tag_rules_count(rules_on, rules_all).to_string());
                let rules_hover = i18n::as_ja(|| i18n::render(|t| t.tag_rules_open_hover().to_string()));
                if card(ui, w, ctext::menu_rules_title(), ctext::menu_rules_desc(), None, Some((&rules_chip, false)), &rules_hover) {
                    pick = Some(EntryPick::Rules);
                }
                let edit_title = i18n::render(|t| t.tag_menu_edit_item().to_string());
                if card(ui, w, &edit_title, ctext::menu_edit_desc(), None, None, "") {
                    pick = Some(EntryPick::Edit);
                }
            });
        });

        if let Some(p) = pick {
            self.tag_entry_menu_open = false;
            match p {
                EntryPick::Scan(mode) => {
                    self.tag_scan_assumed_pending.clear();
                    if mode == TagScanMode::Incremental && self.tag_scan_stamps_empty() {
                        // 処理済みの記録が無いフォルダの初回だけ、どう扱うかを聞く（推奨は「タグ付きを処理済み」）。
                        self.tag_incr_first = Some(IncrFirstChoice::SkipTagged);
                    } else {
                        self.request_tag_scan(mode);
                    }
                }
                EntryPick::Learn => self.open_tag_learn_window(),
                EntryPick::Rules => self.tag_rules_open = true,
                EntryPick::Edit => self.open_tag_manager_overlay(),
            }
        } else if close || modal.should_close() {
            self.tag_entry_menu_open = false;
        }
    }
}

impl NekoviewApp {
    /// このフォルダに、タグ抽出の処理済みスタンプが1件も無いか（DBが無ければ無い）。
    fn tag_scan_stamps_empty(&self) -> bool {
        self.cache_db.as_ref().is_none_or(|db| crate::neko_dir::read_tag_scan_stamps(db).is_empty())
    }

    /// 「処理済みとして扱う」ファイル: 対象のうち、すでにタグが付いているもの（名前, mtime, size）。タグはフォルダ丸ごと1回で読む。
    fn tag_scan_tagged_rows(&self) -> Vec<(String, i64, u64)> {
        let Some(db) = self.spread_db.as_ref() else { return Vec::new() };
        let tagged = crate::spread_state::list_dir_tagged_names(db, &self.current_dir);
        self.tag_scan_targets()
            .iter()
            .filter_map(|p| {
                let name = p.file_name()?.to_str()?;
                tagged.contains(name).then(|| (name.to_owned(), crate::neko_dir::file_mtime(p), crate::neko_dir::file_size(p)))
            })
            .collect()
    }

    /// インクリメンタル走査の初回ダイアログ（処理済みの記録が無いフォルダで、最初に押したときだけ）。
    pub(super) fn draw_tag_incr_first_modal(&mut self, ctx: &egui::Context) {
        let Some(mut choice) = self.tag_incr_first else { return };
        let info = self.tag_incr_info();
        let (mut run, mut cancel) = (false, false);
        let modal = self.explorer_modal(ctx, "tag_incr_first").show(ctx, |ui| {
            ui.set_width(560.0);
            ui.heading(ctext::incr_first_title());
            ui.add_space(6.0);
            ui.label(egui::RichText::new(ctext::incr_first_lead()).weak());
            ui.add_space(10.0);
            for (value, label, desc, recommended) in [
                (IncrFirstChoice::SkipTagged, ctext::incr_first_b_label(), ctext::incr_first_b_desc(info.tagged, info.count), true),
                (IncrFirstChoice::AllUnprocessed, ctext::incr_first_a_label(), ctext::incr_first_a_desc(info.total), false),
            ] {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut choice, value, egui::RichText::new(label).strong());
                    if recommended {
                        ui.label(egui::RichText::new(ctext::incr_first_recommended()).color(AMBER).size(13.0));
                    }
                });
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.add(egui::Label::new(egui::RichText::new(&desc).weak().size(13.0)).wrap());
                });
                ui.add_space(8.0);
            }
            ui.add_space(4.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                run = ui.button(ctext::incr_first_run()).clicked();
                cancel = ui.button(ctext::incr_first_cancel()).clicked();
            });
        });
        if run {
            self.tag_incr_first = None;
            self.tag_scan_assumed_pending = if choice == IncrFirstChoice::SkipTagged { self.tag_scan_tagged_rows() } else { Vec::new() };
            self.request_tag_scan(TagScanMode::Incremental);
        } else if cancel || modal.should_close() {
            self.tag_incr_first = None;
        } else {
            self.tag_incr_first = Some(choice);
        }
    }
}

/// メニューの幅。
const MENU_W: f32 = 640.0;
/// 主導線の高さ。
const MAIN_H: f32 = 96.0;
/// カードの高さ。
const CARD_H: f32 = 188.0;
const AMBER: egui::Color32 = egui::Color32::from_rgb(230, 160, 40);

enum EntryPick {
    Scan(TagScanMode),
    Learn,
    Rules,
    Edit,
}

/// 閉じるボタン（「✕」）。フォントの字形に頼らず、線で描く（字形が無いと、四角になるため）。
fn close_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
    let vis = ui.visuals();
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, vis.widgets.hovered.weak_bg_fill);
    }
    let color = if resp.hovered() { vis.strong_text_color() } else { vis.text_color() };
    let stroke = egui::Stroke::new(2.0, color);
    let c = rect.center();
    let d = 6.0;
    ui.painter().line_segment([c + egui::vec2(-d, -d), c + egui::vec2(d, d)], stroke);
    ui.painter().line_segment([c + egui::vec2(-d, d), c + egui::vec2(d, -d)], stroke);
    resp
}

/// 主導線の大きな長方形。押せるときは塗りつぶし、押せないときは薄い塗りと枠だけにして、理由をホバーで出す。押されたら true。
/// `count` は大見出しの直後に、少し小さく出す対象件数。
fn main_button(ui: &mut egui::Ui, title: &str, count: Option<&str>, sub_text: &str, disabled_sub: &str, enabled: bool, reason: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(MENU_W, MAIN_H), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let vis = ui.visuals();
    let (fill, fg, sub_fg, stroke) = if enabled {
        let base = vis.selection.bg_fill;
        let fill = if resp.hovered() { base.gamma_multiply(1.18) } else { base };
        (fill, vis.selection.stroke.color, vis.selection.stroke.color.gamma_multiply(0.85), egui::Stroke::NONE)
    } else {
        (vis.faint_bg_color, vis.weak_text_color(), vis.weak_text_color(), vis.widgets.noninteractive.bg_stroke)
    };
    let painter = ui.painter();
    painter.rect(rect, 8.0, fill, stroke, egui::StrokeKind::Inside);
    let left = rect.left() + 24.0;
    let title_rect = painter.text(egui::pos2(left, rect.center().y - 14.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(30.0), fg);
    if let Some(count) = count {
        painter.text(egui::pos2(title_rect.right() + 14.0, title_rect.center().y + 3.0), egui::Align2::LEFT_CENTER, count, egui::FontId::proportional(20.0), sub_fg);
    }
    let sub = if enabled { sub_text } else { disabled_sub };
    painter.text(egui::pos2(left, rect.center().y + 20.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(15.0), sub_fg);
    painter.text(egui::pos2(rect.right() - 22.0, rect.center().y), egui::Align2::RIGHT_CENTER, "▶", egui::FontId::proportional(28.0), sub_fg);
    // ホバーの文は、押せないときの理由、または押せるときの補足（空なら出さない）。
    let resp = if reason.is_empty() { resp } else { resp.on_hover_text(reason) };
    if !enabled {
        return false;
    }
    resp.clicked()
}

/// 副導線のカード。タイトル・説明・（あれば）色つきの一言と、下端の状態のチップ。`chip` は（文字, 注意の色にするか）。押されたら true。
fn card(ui: &mut egui::Ui, w: f32, title: &str, desc: &str, advice: Option<&str>, chip: Option<(&str, bool)>, hover: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, CARD_H), egui::Sense::click());
    let vis = ui.visuals();
    let fill = if resp.hovered() { vis.widgets.hovered.weak_bg_fill } else { vis.faint_bg_color };
    let stroke = if resp.hovered() { vis.selection.stroke } else { vis.widgets.noninteractive.bg_stroke };
    ui.painter().rect(rect, 6.0, fill, egui::Stroke::new(1.0, stroke.color), egui::StrokeKind::Inside);
    let inner = rect.shrink(10.0);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.add(egui::Label::new(egui::RichText::new(title).strong().size(17.0)).wrap().selectable(false));
    child.add(egui::Label::new(egui::RichText::new(desc).weak().size(13.0)).wrap().selectable(false));
    if let Some(a) = advice {
        child.add(egui::Label::new(egui::RichText::new(a).size(13.0).color(AMBER)).wrap().selectable(false));
    }
    if let Some((text, warn)) = chip {
        let font = egui::FontId::proportional(13.0);
        let color = if warn { AMBER } else { ui.visuals().text_color() };
        let galley = ui.painter().layout_no_wrap(text.to_string(), font, color);
        let pad = egui::vec2(8.0, 2.0);
        let chip_rect = egui::Rect::from_min_size(egui::pos2(inner.left(), inner.bottom() - galley.size().y - pad.y * 2.0), galley.size() + pad * 2.0);
        let (bg, line) = if warn { (egui::Color32::TRANSPARENT, egui::Stroke::new(1.0, AMBER)) } else { (ui.visuals().widgets.inactive.weak_bg_fill, egui::Stroke::NONE) };
        ui.painter().rect(chip_rect, 99.0, bg, line, egui::StrokeKind::Inside);
        ui.painter().galley(chip_rect.min + pad, galley, color);
    }
    if !hover.is_empty() {
        resp.clone().on_hover_text(hover);
    }
    resp.clicked()
}

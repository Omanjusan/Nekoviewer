//! エクスプローラー中央部の「詳細モード」。
//!
//! 最上段にカードを1行だけ並べた帯（横スクロール・選択を中央へ寄せる）、その下の全域を
//! 1アーカイブの詳細にする3ペイン（左=セレクターのページを大きく／右上=アーカイブ内サムネ／右下=メタ）。
//! タグパネルは出さない（タグは右下ペインの一部として扱う）。
//!
//! 境界は3本（帯の下・左｜右・右上／右下）。ドラッグで変え、ダブルクリックで既定に戻す。
//! 帯の高さはユーザーが決めた値で固定する（選び終えたら縮めておける。ただし0にはしない＝選ぶ手段を残す）。
//! 境界は `nekoviewer.state` の `explorer_detail_layout`（`左の比,右上の比,帯の高さpx`、帯の高さが空なら既定）に保存する。
//!
//! ペインの中身（ページ画像・内部サムネ・メタ・タグ・原文）は、P2以降で実データに置き換えるまでダミー。

use std::path::PathBuf;

use super::*;
use super::panels::{format_mtime, humanize_size};
use crate::view_reader::fit_rect_contain;

const LEFT_RATIO_DEFAULT: f32 = 0.38;
const TOP_RATIO_DEFAULT: f32 = 0.56;
const SPLITTER_W: f32 = 6.0;
/// 帯のカード下に置く名前の行の高さ。
const STRIP_NAME_H: f32 = 18.0;
const STRIP_GAP: f32 = 8.0;
/// 帯の高さの下限（カードが小さくても選べる大きさ）と、名前の行を出す下限。
const STRIP_MIN_H: f32 = 56.0;
const STRIP_NAME_MIN_H: f32 = 110.0;
/// 帯の高さの上限（中央部の高さに対する比）。
const STRIP_MAX_RATIO: f32 = 0.5;
const LEFT_RANGE: (f32, f32) = (0.15, 0.75);
const TOP_RANGE: (f32, f32) = (0.15, 0.85);

/// フェーズ0のダミー: 内部のページ数。
const MOCK_PAGES: usize = 40;
/// フェーズ0のダミー: しおりのページ（1始まり）。
const MOCK_BOOKMARK: usize = 1;

#[derive(Debug)]
pub(super) struct DetailModeState {
    /// 左ペインの幅（中央部の幅に対する比）。
    left_ratio: f32,
    /// 右上ペインの高さ（右側の高さに対する比）。
    top_ratio: f32,
    /// 帯の高さ（px）。None は既定（サムネ設定から決める）。
    strip_h: Option<f32>,
    /// 帯を中央へ寄せ済みの選択。選択が変わったら寄せ直す。
    centered_for: Option<usize>,
    /// セレクターのページ（1始まり）と、それが属するアーカイブ。アーカイブが変わるとしおりへ戻す。
    selector: Option<(PathBuf, usize)>,
}

impl Default for DetailModeState {
    fn default() -> Self {
        Self { left_ratio: LEFT_RATIO_DEFAULT, top_ratio: TOP_RATIO_DEFAULT, strip_h: None, centered_for: None, selector: None }
    }
}

impl DetailModeState {
    /// `左の比,右上の比,帯の高さpx`。帯の高さが既定なら空欄。
    pub(super) fn as_state_str(&self) -> String {
        let strip = self.strip_h.map(|h| format!("{}", h.round() as i32)).unwrap_or_default();
        format!("{:.3},{:.3},{strip}", self.left_ratio, self.top_ratio)
    }

    /// 欠落・壊れた値は項目ごとに既定へ。範囲外は範囲に収める。
    pub(super) fn from_state_str(s: &str) -> Self {
        let mut parts = s.split(',').map(str::trim);
        let mut ratio = |default: f32, (lo, hi): (f32, f32)| {
            parts.next()
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .map_or(default, |v| v.clamp(lo, hi))
        };
        let left_ratio = ratio(LEFT_RATIO_DEFAULT, LEFT_RANGE);
        let top_ratio = ratio(TOP_RATIO_DEFAULT, TOP_RANGE);
        let strip_h = parts.next()
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v.max(STRIP_MIN_H));
        Self { left_ratio, top_ratio, strip_h, ..Self::default() }
    }
}

/// 帯の高さ（px）。設定値が無ければサムネ設定から決め、下限〜上限（中央部の高さの比）に収める。
fn strip_height(user: Option<f32>, thumb_size: f32, area_h: f32) -> f32 {
    let default = thumb_size.min((area_h * 0.28).max(80.0)) + STRIP_NAME_H + STRIP_GAP * 2.0;
    let max = (area_h * STRIP_MAX_RATIO).max(STRIP_MIN_H);
    user.unwrap_or(default).clamp(STRIP_MIN_H, max).round()
}

/// 中央部の矩形を、左・右上・右下の3ペインと境界2本に分ける。
struct PaneRects {
    left: egui::Rect,
    split_v: egui::Rect,
    right_top: egui::Rect,
    split_h: egui::Rect,
    right_bottom: egui::Rect,
}

fn split_panes(area: egui::Rect, left_ratio: f32, top_ratio: f32) -> PaneRects {
    let left_w = ((area.width() - SPLITTER_W) * left_ratio).round();
    let left = egui::Rect::from_min_size(area.min, egui::vec2(left_w, area.height()));
    let split_v = egui::Rect::from_min_size(egui::pos2(left.right(), area.top()), egui::vec2(SPLITTER_W, area.height()));
    let right = egui::Rect::from_min_max(egui::pos2(split_v.right(), area.top()), area.max);
    let top_h = ((right.height() - SPLITTER_W) * top_ratio).round();
    let right_top = egui::Rect::from_min_size(right.min, egui::vec2(right.width(), top_h));
    let split_h = egui::Rect::from_min_size(egui::pos2(right.left(), right_top.bottom()), egui::vec2(right.width(), SPLITTER_W));
    let right_bottom = egui::Rect::from_min_max(egui::pos2(right.left(), split_h.bottom()), right.max);
    PaneRects { left, split_v, right_top, split_h, right_bottom }
}

/// ダミーのページの色（ページごとに少しずつ変える）。
fn mock_page_color(page: usize) -> egui::Color32 {
    let g = 55 + ((page * 37) % 50) as u8;
    egui::Color32::from_rgb(g, g + 8, g + 22)
}

fn mock_entry_name(page: usize) -> String {
    format!("{page:03}.jpg")
}

impl NekoviewApp {
    pub(super) fn draw_detail_mode(&mut self, ui: &mut egui::Ui) {
        // キーボードの上下移動は1列として扱う。カード・リストの位置補正は、戻ったときに古い形と比べないよう捨てる。
        self.explorer_cols = 1;
        self.layout_snapshot = None;

        let full = ui.available_rect_before_wrap();
        let strip_h = strip_height(self.detail_mode.strip_h, self.config.thumb_size as f32, full.height());
        // 低い帯では名前の行を省き、カードに高さを回す。
        let name_h = if strip_h >= STRIP_NAME_MIN_H { STRIP_NAME_H } else { 0.0 };
        let card_h = (strip_h - name_h - STRIP_GAP * 2.0).max(16.0);
        let card_w = (card_h / std::f32::consts::SQRT_2).round();
        let strip_rect = egui::Rect::from_min_size(full.min, egui::vec2(full.width(), strip_h));
        let split_strip = egui::Rect::from_min_size(egui::pos2(full.left(), strip_rect.bottom()), egui::vec2(full.width(), SPLITTER_W));
        let body = egui::Rect::from_min_max(egui::pos2(full.left(), split_strip.bottom()), full.max);
        ui.allocate_rect(full, egui::Sense::hover());

        let mut strip_ui = ui.new_child(egui::UiBuilder::new().max_rect(strip_rect).layout(egui::Layout::left_to_right(egui::Align::Min)));
        self.draw_detail_strip(&mut strip_ui, card_w, card_h, name_h);
        self.draw_strip_splitter(ui, split_strip, full);

        let Some(idx) = self.selected_archive_index.filter(|&i| i < self.archives.len()) else {
            ui.put(body, egui::Label::new(egui::RichText::new(i18n::t().detail_mode_no_selection()).weak()));
            return;
        };
        let path = self.archives[idx].clone();
        if path.is_dir() || self.raw_image_files.contains(&path) {
            ui.put(body, egui::Label::new(egui::RichText::new(i18n::t().detail_mode_not_applicable()).weak()));
            return;
        }
        // アーカイブが変わったら、セレクターをしおりの位置へ戻す（フェーズ0はダミーのしおり）。
        if self.detail_mode.selector.as_ref().is_none_or(|(p, _)| *p != path) {
            self.detail_mode.selector = Some((path.clone(), MOCK_BOOKMARK));
        }

        let panes = split_panes(body, self.detail_mode.left_ratio, self.detail_mode.top_ratio);
        self.draw_detail_splitters(ui, &panes, body);
        self.draw_detail_left(ui, panes.left);
        self.draw_detail_pages(ui, panes.right_top, &path);
        self.draw_detail_meta(ui, panes.right_bottom, &path);
    }

    /// 最上段: カード1行の帯。クリック・ダブルクリック・右クリックはカードと同じ処理を通す。
    fn draw_detail_strip(&mut self, ui: &mut egui::Ui, card_w: f32, card_h: f32, name_h: f32) {
        let visible: Vec<(usize, PathBuf)> = self.filtered_indices.iter().map(|&i| (i, self.archives[i].clone())).collect();
        let want_center = self.selected_archive_index.filter(|s| self.detail_mode.centered_for != Some(*s));
        egui::ScrollArea::horizontal()
            .id_salt("detail_strip")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(STRIP_GAP);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = STRIP_GAP;
                    let mut lo_hi: Option<(usize, usize)> = None;
                    for (i, (real_idx, path)) in visible.iter().enumerate() {
                        let real_idx = *real_idx;
                        let (cell, response) = ui.allocate_exact_size(egui::vec2(card_w, card_h + name_h), egui::Sense::click());
                        let thumb = egui::Rect::from_min_size(cell.min, egui::vec2(card_w, card_h));
                        if want_center == Some(real_idx) {
                            ui.scroll_to_rect(cell, Some(egui::Align::Center));
                            self.detail_mode.centered_for = Some(real_idx);
                        }
                        if !ui.is_rect_visible(cell) {
                            continue;
                        }
                        lo_hi = Some(lo_hi.map_or((i, i), |(lo, hi)| (lo.min(i), hi.max(i))));
                        self.paint_archive_thumbnail(ui, thumb, path);
                        let name = if name_h > 0.0 { path.file_name().and_then(|n| n.to_str()).unwrap_or("") } else { "" };
                        let galley = ui.painter().layout(
                            name.to_owned(),
                            egui::FontId::proportional(11.0),
                            ui.visuals().text_color(),
                            card_w,
                        );
                        let name_rect = egui::Rect::from_min_size(egui::pos2(cell.left(), thumb.bottom() + 2.0), egui::vec2(card_w, (name_h - 2.0).max(0.0)));
                        ui.painter().with_clip_rect(name_rect).galley(name_rect.min, galley, ui.visuals().text_color());
                        let selected = super::selection::is_selected(&self.multi_selected, self.selected_archive_index, real_idx);
                        if selected {
                            let color = if self.raw_image_files.contains(path) {
                                egui::Color32::from_rgb(220, 60, 60)
                            } else {
                                egui::Color32::from_rgb(50, 120, 230)
                            };
                            ui.painter().rect_stroke(thumb, 0.0, egui::Stroke::new(2.0, color), egui::StrokeKind::Inside);
                        }
                        self.handle_archive_interaction(ui, &response, real_idx, i);
                    }
                    if let Some((lo, hi)) = lo_hi {
                        self.update_thumbnail_lookahead(lo, hi);
                    }
                });
            });
    }

    /// 境界2本（左｜右、右上／右下）。ドラッグで比率を変え、ダブルクリックで既定に戻す。
    fn draw_detail_splitters(&mut self, ui: &mut egui::Ui, panes: &PaneRects, body: egui::Rect) {
        let hint = i18n::t().detail_mode_splitter_hint();
        let v = ui.interact(panes.split_v, ui.id().with("detail_split_v"), egui::Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_text(hint);
        if v.double_clicked() {
            self.detail_mode.left_ratio = LEFT_RATIO_DEFAULT;
        } else if v.dragged() && let Some(p) = v.interact_pointer_pos() {
            self.detail_mode.left_ratio = ((p.x - body.left()) / (body.width() - SPLITTER_W).max(1.0)).clamp(LEFT_RANGE.0, LEFT_RANGE.1);
        }
        let right_h = panes.right_top.height() + SPLITTER_W + panes.right_bottom.height();
        let h = ui.interact(panes.split_h, ui.id().with("detail_split_h"), egui::Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::ResizeVertical)
            .on_hover_text(hint);
        if h.double_clicked() {
            self.detail_mode.top_ratio = TOP_RATIO_DEFAULT;
        } else if h.dragged() && let Some(p) = h.interact_pointer_pos() {
            self.detail_mode.top_ratio = ((p.y - body.top()) / (right_h - SPLITTER_W).max(1.0)).clamp(TOP_RANGE.0, TOP_RANGE.1);
        }
        if v.double_clicked() || v.drag_stopped() || h.double_clicked() || h.drag_stopped() {
            self.persist_state();
        }
        let painter = ui.painter();
        let active = ui.visuals().selection.bg_fill;
        let idle = ui.visuals().widgets.noninteractive.bg_stroke.color;
        painter.rect_filled(panes.split_v, 0.0, if v.dragged() || v.hovered() { active } else { idle });
        painter.rect_filled(panes.split_h, 0.0, if h.dragged() || h.hovered() { active } else { idle });
    }

    /// 帯の下の境界。ドラッグで帯の高さを変え（その値で固定する）、ダブルクリックで既定に戻す。
    fn draw_strip_splitter(&mut self, ui: &mut egui::Ui, rect: egui::Rect, full: egui::Rect) {
        let r = ui.interact(rect, ui.id().with("detail_split_strip"), egui::Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::ResizeVertical)
            .on_hover_text(i18n::t().detail_mode_splitter_hint());
        if r.double_clicked() {
            self.detail_mode.strip_h = None;
        } else if r.dragged() && let Some(p) = r.interact_pointer_pos() {
            let max = (full.height() * STRIP_MAX_RATIO).max(STRIP_MIN_H);
            self.detail_mode.strip_h = Some((p.y - full.top()).clamp(STRIP_MIN_H, max));
        }
        if r.double_clicked() || r.drag_stopped() {
            self.persist_state();
        }
        let color = if r.dragged() || r.hovered() { ui.visuals().selection.bg_fill } else { ui.visuals().widgets.noninteractive.bg_stroke.color };
        ui.painter().rect_filled(rect, 0.0, color);
    }

    /// 左ペイン: セレクターのページを大きく（フェーズ0はダミーの矩形）。
    fn draw_detail_left(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let page = self.detail_mode.selector.as_ref().map_or(1, |(_, p)| *p);
        let footer_h = 22.0;
        let area = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.bottom() - footer_h)).shrink(14.0);
        let page_rect = fit_rect_contain(area, egui::vec2(7.0, 10.0));
        let painter = ui.painter_at(rect);
        painter.rect_filled(page_rect, 3.0, mock_page_color(page));
        painter.text(page_rect.center(), egui::Align2::CENTER_CENTER, format!("p.{page}"), egui::FontId::proportional(40.0), egui::Color32::from_white_alpha(220));
        let footer = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - footer_h), rect.max);
        painter.hline(footer.x_range(), footer.top(), ui.visuals().widgets.noninteractive.bg_stroke);
        painter.text(
            egui::pos2(footer.left() + 10.0, footer.center().y),
            egui::Align2::LEFT_CENTER,
            format!("{page} / {MOCK_PAGES}    {}", mock_entry_name(page)),
            egui::FontId::proportional(12.0),
            ui.visuals().weak_text_color(),
        );
    }

    /// 右上ペイン: アーカイブ内サムネの格子（フェーズ0はダミー）。大きさはカードのサムネ設定に従う。
    /// クリック=セレクター、ダブルクリック=そのページから開く（モックはトーストだけ）。
    fn draw_detail_pages(&mut self, ui: &mut egui::Ui, rect: egui::Rect, path: &std::path::Path) {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 4.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        let ui = &mut child;
        ui.horizontal(|ui| {
            ui.label(i18n::t().detail_mode_pages_header(MOCK_PAGES));
            ui.label(egui::RichText::new(format!("■ {} p.{MOCK_BOOKMARK}", i18n::t().detail_mode_bookmark())).color(egui::Color32::from_rgb(232, 163, 61)));
        });
        let cell_h = self.config.thumb_size as f32;
        let cell_w = (cell_h / std::f32::consts::SQRT_2).round();
        let label_h = 16.0;
        let gap = 8.0;
        let cols = (((ui.available_width() + gap) / (cell_w + gap)).floor() as usize).max(1);
        let selector = self.detail_mode.selector.as_ref().map_or(1, |(_, p)| *p);
        let mut picked: Option<usize> = None;
        let mut opened: Option<usize> = None;
        egui::ScrollArea::vertical()
            .id_salt(("detail_pages", path))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("detail_pages_grid").num_columns(cols).spacing([gap, gap]).show(ui, |ui| {
                    for page in 1..=MOCK_PAGES {
                        let (cell, response) = ui.allocate_exact_size(egui::vec2(cell_w, cell_h + label_h), egui::Sense::click());
                        if ui.is_rect_visible(cell) {
                            let img = egui::Rect::from_min_size(cell.min, egui::vec2(cell_w, cell_h));
                            let painter = ui.painter();
                            painter.rect_filled(img, 2.0, mock_page_color(page));
                            let mut label = page.to_string();
                            if page == MOCK_BOOKMARK {
                                label = format!("{label}  {}", i18n::t().detail_mode_bookmark());
                                painter.rect_stroke(img, 2.0, egui::Stroke::new(2.0, egui::Color32::from_rgb(232, 163, 61)), egui::StrokeKind::Inside);
                            }
                            if page == selector {
                                painter.rect_stroke(img.expand(2.0), 3.0, egui::Stroke::new(2.5, egui::Color32::from_rgb(50, 120, 230)), egui::StrokeKind::Outside);
                            }
                            painter.text(egui::pos2(cell.left() + 2.0, img.bottom() + 2.0), egui::Align2::LEFT_TOP, label, egui::FontId::proportional(11.0), ui.visuals().weak_text_color());
                        }
                        if response.double_clicked() {
                            opened = Some(page);
                        } else if response.clicked() {
                            picked = Some(page);
                        }
                        if page % cols == 0 {
                            ui.end_row();
                        }
                    }
                });
            });
        if let Some(page) = picked.or(opened)
            && let Some((_, p)) = self.detail_mode.selector.as_mut()
        {
            *p = page;
        }
        if let Some(page) = opened {
            self.set_toast(i18n::t().detail_mode_open_page_mock(&mock_entry_name(page)));
        }
    }

    /// 右下ペイン: メタの統合表・タグ・原文の折りたたみ（フェーズ0は名前・サイズ・更新日時以外ダミー）。
    fn draw_detail_meta(&mut self, ui: &mut egui::Ui, rect: egui::Rect, path: &std::path::Path) {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(12.0, 6.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        let ui = &mut child;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
        let (mtime, size) = std::fs::metadata(path)
            .map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len()))
            .unwrap_or((std::time::UNIX_EPOCH, 0));
        let date = format_mtime(mtime, &self.card_date_format, i18n::t());
        egui::ScrollArea::vertical()
            .id_salt(("detail_meta", path))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label(egui::RichText::new(&name).strong().size(15.0));
                ui.add_space(4.0);
                // フェーズ0のダミー。P2で ComicInfo / meta.json / info.txt / DB の統合値に置き換える。
                let rows: [(&str, String, &str); 10] = [
                    ("作者", "（ダミー）水無月 ちさと".into(), "meta.json"),
                    ("グループ", "（ダミー）みなづき堂".into(), "meta.json"),
                    ("言語", "（ダミー）日本語".into(), "ComicInfo"),
                    ("ページ数", MOCK_PAGES.to_string(), "実数"),
                    ("評価", "（ダミー）★4.5".into(), "DB"),
                    ("公開評価", "（ダミー）4.81".into(), "info.txt"),
                    ("訪問回数", "（ダミー）7回".into(), "DB"),
                    ("更新日時", date, "ファイル"),
                    ("サイズ", humanize_size(size), "ファイル"),
                    ("形式", "ZIP".into(), ""),
                ];
                egui::Grid::new("detail_meta_grid").num_columns(6).spacing([10.0, 3.0]).show(ui, |ui| {
                    for (i, (k, v, src)) in rows.iter().enumerate() {
                        ui.weak(*k);
                        ui.label(v);
                        ui.label(egui::RichText::new(*src).small().weak());
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
                ui.add_space(8.0);
                ui.label(egui::RichText::new(i18n::t().detail_mode_tags_heading()).strong());
                for (cat, tags) in [("メイン", &["オリジナル"][..]), ("内容", &["日常", "海", "ほのぼの", "短編"][..]), ("形式", &["カラー表紙", "info.txtあり"][..])] {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_sized([56.0, 20.0], egui::Label::new(egui::RichText::new(cat).weak()));
                        for t in tags {
                            let _ = ui.add(egui::Button::new(*t).corner_radius(10.0).selected(cat == "メイン"));
                        }
                    });
                }
                ui.add_space(8.0);
                ui.label(egui::RichText::new(i18n::t().detail_mode_raw_heading()).strong());
                for (title, body) in [
                    ("ComicInfo.xml", "（ダミー）タイトル: 灯台守の休日\n著者: 水無月 ちさと\n言語: ja"),
                    ("meta.json", "（ダミー）作者: 水無月 ちさと\nグループ: みなづき堂\nタグ: 日常, 海, ほのぼの"),
                    ("info.txt", "（ダミー）Rating: 4.81\nPages: 40\n\nあとがき: 海辺の小さな町の話。"),
                ] {
                    egui::CollapsingHeader::new(title).id_salt(("detail_raw", title)).default_open(false).show(ui, |ui| {
                        ui.label(egui::RichText::new(body).monospace());
                    });
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_state_round_trips() {
        let st = DetailModeState { left_ratio: 0.4, top_ratio: 0.6, strip_h: Some(120.0), ..Default::default() };
        let back = DetailModeState::from_state_str(&st.as_state_str());
        assert_eq!((back.left_ratio, back.top_ratio, back.strip_h), (0.4, 0.6, Some(120.0)));
    }

    #[test]
    fn default_strip_is_saved_as_empty_and_read_back_as_default() {
        let st = DetailModeState::default();
        assert!(st.as_state_str().ends_with(','));
        assert_eq!(DetailModeState::from_state_str(&st.as_state_str()).strip_h, None);
    }

    #[test]
    fn missing_or_broken_values_fall_back_per_item_and_out_of_range_is_clamped() {
        let st = DetailModeState::from_state_str("");
        assert_eq!((st.left_ratio, st.top_ratio, st.strip_h), (LEFT_RATIO_DEFAULT, TOP_RATIO_DEFAULT, None));
        let st = DetailModeState::from_state_str("abc,0.99,10");
        assert_eq!((st.left_ratio, st.top_ratio, st.strip_h), (LEFT_RATIO_DEFAULT, TOP_RANGE.1, Some(STRIP_MIN_H)));
        let st = DetailModeState::from_state_str("NaN,0.5,-3");
        assert_eq!((st.left_ratio, st.top_ratio, st.strip_h), (LEFT_RATIO_DEFAULT, 0.5, None));
    }

    #[test]
    fn strip_height_keeps_user_value_but_never_below_min_or_above_half() {
        assert_eq!(strip_height(Some(120.0), 200.0, 800.0), 120.0);
        assert_eq!(strip_height(Some(10.0), 200.0, 800.0), STRIP_MIN_H);
        assert_eq!(strip_height(Some(700.0), 200.0, 800.0), 400.0);
        // 既定はサムネ設定（中央部の28%まで）＋名前の行＋余白
        assert_eq!(strip_height(None, 150.0, 800.0), 150.0 + STRIP_NAME_H + STRIP_GAP * 2.0);
    }
}

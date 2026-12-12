//! エクスプローラー中央部の「詳細モード」。
//!
//! 最上段にカードを1行だけ並べた帯（横スクロール・選択を中央へ寄せる）、その下の全域を
//! 1アーカイブの詳細にする3ペイン（左=セレクターのページを大きく／右上=アーカイブ内サムネ／右下=メタ）。
//! タグパネルは出さない（タグは右下ペインの一部として扱う）。
//!
//! 境界は3本（帯の下・左｜右・右上／右下）。ドラッグで変え、ダブルクリックで既定に戻す。
//! 帯の高さはユーザーが決めた値で固定する（選び終えたら縮めておける。ただし0にはしない＝選ぶ手段を残す）。
//! 境界と「しおりに反映させない」は `nekoviewer.state` の `explorer_detail_layout`
//! （`左の比,右上の比,帯の高さpx,メタの比,しおりに反映させない0|1,内部サムネpx`、帯の高さ・内部サムネが空なら既定）に保存する。
//!
//! 右下のメタ・タグ・原文（P2）、右上の内部サムネと左の大きい画像（P3。detail_pages.rs）は実データ。
//! zip/cbz は必要なエントリだけを読む。7z・tar は1回だけ通し読みして、メタと画像の表を同時に拾う（P7）。
//! セレクターは、ページ一覧が届いたときにしおりの位置から始める（P4）。内部サムネのダブルクリックで、
//! そのページ（エントリ名で指定）からビューアーを開く。しおりより優先する（`open_at_entry`）。

use std::path::PathBuf;
use std::sync::mpsc;

use crate::fs::archive::meta::{self, DetailMeta, ZipBundle};
use crate::tag_meta::JsonMeta;
use super::detail_window::PaneBody;
use super::detail_pages::{self, DetailPages, PageEntry, PageList};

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
const META_RATIO_DEFAULT: f32 = 0.58;
const META_RANGE: (f32, f32) = (0.25, 0.8);


pub(super) struct DetailModeState {
    /// 左ペインの幅（中央部の幅に対する比）。
    left_ratio: f32,
    /// 右上ペインの高さ（右側の高さに対する比）。
    top_ratio: f32,
    /// 帯の高さ（px）。None は既定（サムネ設定から決める）。
    strip_h: Option<f32>,
    /// 右下ペインのうちメタ（左側）の幅の比。残りがタグ。
    meta_ratio: f32,
    /// 選択中のアーカイブの詳細の読み出し。
    meta: Option<MetaLoad>,
    /// 帯を中央へ寄せ済みの選択。選択が変わったら寄せ直す。
    centered_for: Option<usize>,
    /// セレクター（右上の選択ページ）。アーカイブが変わると作り直し、しおりの位置から始める。
    selector: Option<Selector>,
    /// 内部サムネ・大きい画像（初めて詳細を出したときに作る）。
    pages: Option<DetailPages>,
    /// 「詳細モードでの閲覧をしおりに反映させない」。ONなら、しおり保存がONのアーカイブでも
    /// セレクターをしおりの位置から始めない（先頭から。しおりの印は出す）。詳細モードはしおりを書き換えない（ON/OFFに関係なく）。
    ignore_bookmark: bool,
    /// 内部サムネの表示の大きさ（px）。None は最大（カードのサムネ設定に追従）。範囲は `thumb_range` で収める。
    thumb_px: Option<f32>,
    /// スライダーを動かしている途中の値と、最後に動かした時刻。止めて `THUMB_DEBOUNCE` 経ってから `thumb_px` に移す。
    thumb_draft: Option<(f32, std::time::Instant)>,
    /// 前のフレームで詳細モードを描いたか。抜けたフレームでカード・リストの選択を中央へ寄せる（P5）。
    was_active: bool,
}

/// セレクター。ページ一覧が届いたときに1回だけ、しおりの位置へ合わせる（`resolved`）。その後は自由に動かせる。
struct Selector {
    path: PathBuf,
    /// ページ一覧での添字。
    pos: usize,
    resolved: bool,
    /// しおりのページ（一覧での添字）。しおりが無い・無効・見つからなければ None。
    bookmark: Option<usize>,
    /// 次の描画で、右上の格子をセレクターの位置までスクロールする。
    scroll: bool,
}

/// 詳細モードでの読み方。zip は対象だけを読み、7z・tar は1回だけ通し読みする。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DetailSource {
    Zip,
    /// 7z・tar（ソリッド扱い）。
    Solid,
    /// 単体PDF。ページは zip と同じく必要なページだけをワーカーが描く（通し読みしない）。メタは文書情報（Info辞書）。
    Pdf,
    /// 対応外（7z・tar の機能を外したビルドなど）。
    None,
}

fn detail_source(path: &std::path::Path) -> DetailSource {
    if path.is_dir() {
        return DetailSource::None;
    }
    match crate::fs::archive::detect_format(path) {
        crate::fs::archive::ArchiveFormat::Zip => DetailSource::Zip,
        #[cfg(feature = "fmt-7z")]
        crate::fs::archive::ArchiveFormat::SevenZ => DetailSource::Solid,
        #[cfg(feature = "fmt-tar")]
        crate::fs::archive::ArchiveFormat::Tar => DetailSource::Solid,
        crate::fs::archive::ArchiveFormat::Pdf => DetailSource::Pdf,
    }
}

/// 7z・tar の通し読みを始めるまでの待ち（帯の選択を素早く切り替えたとき、選ぶたびに全体を展開しないように）。
const SOLID_READ_DELAY: std::time::Duration = std::time::Duration::from_millis(300);

/// 一覧が届いたときのセレクターの位置と、しおりの位置（印に使う）。しおりのエントリが一覧に無い、
/// または「しおりに反映させない」（`ignore`）なら先頭から。
fn initial_selector(list: &[PageEntry], bookmark: Option<&str>, ignore: bool) -> (usize, Option<usize>) {
    let bm = bookmark.and_then(|name| list.iter().position(|p| p.entry_name == name));
    (if ignore { 0 } else { bm.unwrap_or(0) }, bm)
}

/// 描画に使うページ一覧の状態（`PageList` から取り出した複製）。
enum PagesView {
    /// 7z・tar（P7まで）。
    Unsupported,
    Loading,
    Failed,
    /// 7z・tar の画像の合計が、ファイルキャッシュの予算を超える。
    TooLarge,
    Ready(std::sync::Arc<Vec<PageEntry>>),
}

impl Default for DetailModeState {
    fn default() -> Self {
        Self { left_ratio: LEFT_RATIO_DEFAULT, top_ratio: TOP_RATIO_DEFAULT, strip_h: None, meta_ratio: META_RATIO_DEFAULT, meta: None, centered_for: None, selector: None, pages: None, ignore_bookmark: false, thumb_px: None, thumb_draft: None, was_active: false }
    }
}

impl DetailModeState {
    /// `左の比,右上の比,帯の高さpx,メタの比,しおりに反映させない(0|1),内部サムネpx`。帯の高さ・内部サムネが既定なら空欄。
    pub(super) fn as_state_str(&self) -> String {
        let strip = self.strip_h.map(|h| format!("{}", h.round() as i32)).unwrap_or_default();
        let thumb = self.thumb_px.map(|h| format!("{}", h.round() as i32)).unwrap_or_default();
        format!("{:.3},{:.3},{strip},{:.3},{},{thumb}", self.left_ratio, self.top_ratio, self.meta_ratio, u8::from(self.ignore_bookmark))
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
        let meta_ratio = parts.next()
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .map_or(META_RATIO_DEFAULT, |v| v.clamp(META_RANGE.0, META_RANGE.1));
        let ignore_bookmark = parts.next() == Some("1");
        // 範囲（最大はカード設定）は描画のたびに収めるので、ここでは正の値かどうかだけ見る。
        let thumb_px = parts.next()
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.0);
        Self { left_ratio, top_ratio, strip_h, meta_ratio, ignore_bookmark, thumb_px, ..Self::default() }
    }
}

/// 内部サムネの最小（px）。カードのサムネ設定がこれより小さいときは、そちらを最小にする（逆転させない）。
const THUMB_MIN_PX: f32 = 48.0;
/// スライダーを止めてから、格子を並べ直すまでの待ち。
const THUMB_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(300);

/// 内部サムネの大きさの範囲（最小, 最大）。最大はカードのサムネ設定。最小は最大を超えない。
fn thumb_range(card_px: f32) -> (f32, f32) {
    let max = card_px.max(1.0);
    (THUMB_MIN_PX.min(max), max)
}

/// 表示に使う内部サムネの大きさ。設定が無ければ最大、あれば範囲に収める。
fn thumb_size(user: Option<f32>, card_px: f32) -> f32 {
    let (min, max) = thumb_range(card_px);
    user.unwrap_or(max).clamp(min, max).round()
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

/// サムネがまだ無い・作れなかったセルの下地。
const EMPTY_CELL: egui::Color32 = egui::Color32::from_gray(60);
const SELECTOR_COLOR: egui::Color32 = egui::Color32::from_rgb(50, 120, 230);
const BOOKMARK_COLOR: egui::Color32 = egui::Color32::from_rgb(232, 163, 61);
/// 左ペインの移動の表示（グリーンディスプレイ風）。
const NAV_GREEN: egui::Color32 = egui::Color32::from_rgb(70, 230, 110);
const NAV_GREEN_HOT: egui::Color32 = egui::Color32::from_rgb(150, 255, 170);
const NAV_GREEN_DIM: egui::Color32 = egui::Color32::from_rgb(40, 100, 55);
const NAV_BG: egui::Color32 = egui::Color32::from_rgba_premultiplied(0, 12, 0, 215);

impl NekoviewApp {
    pub(super) fn draw_detail_mode(&mut self, ui: &mut egui::Ui) {
        // キーボードの上下移動は1列として扱う。カード・リストの位置補正は、戻ったときに古い形と比べないよう捨てる。
        self.explorer_cols = 1;
        self.layout_snapshot = None;
        self.detail_mode.was_active = true;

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
        if self.detail_mode.selector.as_ref().is_none_or(|s| s.path != path) {
            self.detail_mode.selector = Some(Selector { path: path.clone(), pos: 0, resolved: false, bookmark: None, scroll: false });
        }

        let mut pages = self.detail_mode.pages.take()
            .unwrap_or_else(|| DetailPages::new(self.config.thumb_filter.to_image_filter(), ui.ctx()));
        pages.pump(ui.ctx(), &self.detail_keep_window(idx, &path), &path);
        let source = detail_source(&path);
        let view = if source != DetailSource::None {
            let (saved, default) = self.archive_open_sort(&path);
            let too_large = pages.is_too_large(&path);
            match pages.list(ui.ctx(), &path, saved.or(default), source == DetailSource::Solid) {
                PageList::Loading(_) => PagesView::Loading,
                PageList::Failed => PagesView::Failed,
                PageList::Ready(_) if too_large => PagesView::TooLarge,
                PageList::Ready(list) => PagesView::Ready(list.clone()),
            }
        } else {
            PagesView::Unsupported
        };
        if let PagesView::Ready(list) = &view {
            let need = self.detail_mode.selector.as_ref().is_some_and(|s| !s.resolved);
            let bookmark = if need { self.detail_bookmark_entry(&path) } else { None };
            let ignore = self.detail_mode.ignore_bookmark;
            if let Some(sel) = self.detail_mode.selector.as_mut() {
                if !sel.resolved {
                    // 一覧が届いた最初の1回だけ、しおりの位置から始める（反映させない設定なら先頭から）。
                    (sel.pos, sel.bookmark) = initial_selector(list, bookmark.as_deref(), ignore);
                    sel.resolved = true;
                    sel.scroll = true;
                }
                sel.pos = sel.pos.min(list.len().saturating_sub(1));
            }
        }

        let panes = split_panes(body, self.detail_mode.left_ratio, self.detail_mode.top_ratio);
        self.draw_detail_splitters(ui, &panes, body);
        self.draw_detail_left(ui, panes.left, &path, &view, &mut pages);
        self.draw_detail_pages(ui, panes.right_top, &path, &view, &mut pages);
        self.detail_mode.pages = Some(pages);
        self.draw_detail_meta(ui, panes.right_bottom, &path);
    }

    /// 有効なしおりのエントリ名。ビューアーと同じ判定（FPが分かれば内容、無ければ更新日時の一致）だが、
    /// 選択を切り替えるたびに走るので、FPはその場で計算せず記録済みの値だけを使う。無効でも記録は消さない（開いたときにビューアーが扱う）。
    fn detail_bookmark_entry(&self, path: &std::path::Path) -> Option<String> {
        let db = self.spread_db.as_ref()?;
        let dir = path.parent()?;
        let filename = path.file_name()?.to_str()?;
        let bm = crate::spread_state::read_bookmark(db, dir, filename)
            .filter(|b| b.enabled && !b.last_entry_name.is_empty())?;
        let fp = crate::file_identity::lookup(db, &crate::spread_state::make_key(dir, filename)).and_then(|r| r.fp);
        crate::spread_state::bookmark_matches_file(&bm, fp, crate::neko_dir::file_mtime(path))
            .then_some(bm.last_entry_name)
    }

    /// 内部サムネのダブルクリック: そのページ（エントリ名で指定）からビューアーで開く。しおりより優先する。
    /// 起動の手順・断り（無効なアーカイブ・ネットワーク）は、カードのダブルクリックと同じ。
    fn detail_open_at(&mut self, path: &std::path::Path, entry_name: &str) {
        if self.invalid_archives.contains(path) {
            let name = super::panels::truncate_filename(path);
            self.set_toast(i18n::t().invalid_zip(&name));
        } else if self.network_gate(path) {
            self.open_at_entry = Some((path.to_path_buf(), entry_name.to_owned()));
            self.start_archive_open(path.to_path_buf());
        }
    }

    /// 詳細モードを抜けた最初のフレーム（カード・リストの描画の冒頭）で呼ぶ。帯で選び直した
    /// アーカイブが画面外に残らないよう、列数が決まった後に選択を中央へ寄せる（類似一覧から戻るときと同じ経路）。
    pub(super) fn leave_detail_mode_if_needed(&mut self) {
        if std::mem::take(&mut self.detail_mode.was_active) {
            self.selection_scroll_pending = true;
        }
    }

    /// 内部サムネをメモリに残すアーカイブ: 表示順で選択の前後 `KEEP_NEIGHBORS` 件。
    fn detail_keep_window(&self, idx: usize, path: &std::path::Path) -> std::collections::HashSet<PathBuf> {
        let Some(pos) = self.filtered_indices.iter().position(|&i| i == idx) else {
            return [path.to_path_buf()].into();
        };
        let k = detail_pages::KEEP_NEIGHBORS;
        let lo = pos.saturating_sub(k);
        let hi = (pos + k).min(self.filtered_indices.len() - 1);
        let near: Vec<PathBuf> = self.filtered_indices[lo..=hi].iter().map(|&i| self.archives[i].clone()).collect();
        detail_pages::keep_window(&near, pos - lo, k)
    }

    /// 最上段: カード1行の帯。クリック・ダブルクリック・右クリックはカードと同じ処理を通す。
    fn draw_detail_strip(&mut self, ui: &mut egui::Ui, card_w: f32, card_h: f32, name_h: f32) {
        let visible: Vec<(usize, PathBuf)> = self.filtered_indices.iter().map(|&i| (i, self.archives[i].clone())).collect();
        let want_center = self.selected_archive_index.filter(|s| self.detail_mode.centered_for != Some(*s));
        egui::ScrollArea::horizontal()
            .id_salt("detail_strip")
            // カードリストと同じく、左ドラッグでスクロール（離すと慣性）。短いクリック・ダブルクリックはセル側で効く。
            .scroll_source(egui::scroll_area::ScrollSource::ALL)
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

    /// 一覧が出せないとき（読み込み中・未対応・読めない）の一言。
    fn pages_message(view: &PagesView) -> Option<&'static str> {
        let t = i18n::t();
        match view {
            PagesView::Loading => Some(t.detail_loading()),
            PagesView::Unsupported => Some(t.detail_mode_pages_unsupported()),
            PagesView::Failed => Some(t.detail_mode_pages_failed()),
            PagesView::TooLarge => Some(t.detail_mode_pages_too_large()),
            PagesView::Ready(list) if list.is_empty() => Some(t.detail_mode_pages_failed()),
            PagesView::Ready(_) => None,
        }
    }

    /// 左ペイン: セレクターのページを、ペインの大きさでデコードして出す。届くまではサムネを引き伸ばして出す。
    /// ペインの下端中央（下枠から数px上）に、移動の表示（`<<` `<` ページ/最大 `>` `>>`）を重ねる。
    /// 画像の大きさに合わせると、ページごとに上下へぶれて押しにくいので、ペインに固定する。
    fn draw_detail_left(&mut self, ui: &mut egui::Ui, rect: egui::Rect, path: &std::path::Path, view: &PagesView, pages: &mut DetailPages) {
        let area = rect.shrink(14.0);
        let painter = ui.painter_at(rect);
        let weak = ui.visuals().weak_text_color();
        if let Some(msg) = Self::pages_message(view) {
            painter.text(area.center(), egui::Align2::CENTER_CENTER, msg, egui::FontId::proportional(14.0), weak);
            return;
        }
        let PagesView::Ready(list) = view else { return };
        let last = list.len() - 1;
        let sel = self.detail_mode.selector.as_ref().map_or(0, |s| s.pos).min(last);
        let page = &list[sel];
        let edge = detail_pages::quantize_edge(area.width().max(area.height()) * ui.ctx().pixels_per_point());
        let (big, failed) = pages.big(path, page, edge);
        let tex = big.cloned().or_else(|| pages.thumb(path, page.original_index).flatten().cloned());
        match tex {
            Some(tex) => {
                let img = fit_rect_contain(area, tex.size_vec2());
                painter.image(tex.id(), img, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
            None => {
                let img = fit_rect_contain(area, egui::vec2(7.0, 10.0));
                painter.rect_filled(img, 3.0, EMPTY_CELL);
                let mark = if failed { "×" } else { i18n::t().detail_loading() };
                painter.text(img.center(), egui::Align2::CENTER_CENTER, mark, egui::FontId::proportional(16.0), weak);
            }
        }
        if let Some(to) = Self::draw_page_nav(ui, rect, sel, last)
            && let Some(s) = self.detail_mode.selector.as_mut()
        {
            s.pos = to;
            // 右上の格子でも、移った先のセルが見えるところへいきなり移る。
            s.scroll = true;
        }
    }

    /// 移動の表示（グリーンディスプレイ風）。ペインの下端中央に固定する（下枠との間は `BOTTOM_MARGIN`）。
    /// 左右もペインの中央に固定し、狭いときはペインからはみ出さないよう左端へ寄せる。
    /// 押されたボタンの移動先（一覧での添字）を返す。端ではそちら向きのボタンを押せない。
    fn draw_page_nav(ui: &mut egui::Ui, pane: egui::Rect, sel: usize, last: usize) -> Option<usize> {
        const H: f32 = 24.0;
        const BTN_W: f32 = 30.0;
        const GAP: f32 = 4.0;
        const BOTTOM_MARGIN: f32 = 6.0;
        let font = egui::FontId::monospace(13.0);
        let label = format!("{} / {}", sel + 1, last + 1);
        let label_w = ui.painter().layout_no_wrap(label.clone(), font.clone(), NAV_GREEN).size().x + 16.0;
        let total_w = BTN_W * 4.0 + label_w + GAP * 4.0;
        let x = (pane.center().x - total_w / 2.0).clamp(pane.left() + 4.0, (pane.right() - total_w - 4.0).max(pane.left() + 4.0));
        let y = (pane.bottom() - H - BOTTOM_MARGIN).max(pane.top() + 4.0);
        let t = i18n::t();
        let buttons: [(&str, usize, bool, &str); 4] = [
            ("<<", 0, sel > 0, t.detail_mode_nav_first()),
            ("<", sel.saturating_sub(1), sel > 0, t.detail_mode_nav_prev()),
            (">", (sel + 1).min(last), sel < last, t.detail_mode_nav_next()),
            (">>", last, sel < last, t.detail_mode_nav_last()),
        ];
        let painter = ui.painter_at(pane);
        let boxed = |r: egui::Rect, color: egui::Color32| {
            painter.rect_filled(r, 3.0, NAV_BG);
            painter.rect_stroke(r, 3.0, egui::Stroke::new(1.0, color), egui::StrokeKind::Inside);
        };
        let mut cursor = x;
        let mut to = None;
        for (i, (text, target, enabled, hint)) in buttons.iter().enumerate() {
            if i == 2 {
                let r = egui::Rect::from_min_size(egui::pos2(cursor, y), egui::vec2(label_w, H));
                boxed(r, NAV_GREEN);
                painter.text(r.center(), egui::Align2::CENTER_CENTER, &label, font.clone(), NAV_GREEN);
                cursor += label_w + GAP;
            }
            let r = egui::Rect::from_min_size(egui::pos2(cursor, y), egui::vec2(BTN_W, H));
            let sense = if *enabled { egui::Sense::click() } else { egui::Sense::hover() };
            let resp = ui.interact(r, ui.id().with(("detail_nav", i)), sense).on_hover_text(*hint);
            let color = if !enabled {
                NAV_GREEN_DIM
            } else if resp.hovered() {
                NAV_GREEN_HOT
            } else {
                NAV_GREEN
            };
            boxed(r, color);
            painter.text(r.center(), egui::Align2::CENTER_CENTER, *text, font.clone(), color);
            if *enabled && resp.clicked() {
                to = Some(*target);
            }
            cursor += BTN_W + GAP;
        }
        to
    }

    /// 右上ペイン: アーカイブ内サムネの格子。大きさはカードのサムネ設定に従う。見えているセルだけ要求する。
    /// クリック=セレクター、ダブルクリック=そのページから開く（P4まではトーストだけ）。
    fn draw_detail_pages(&mut self, ui: &mut egui::Ui, rect: egui::Rect, path: &std::path::Path, view: &PagesView, pages: &mut DetailPages) {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 4.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(rect);
        let ui = &mut child;
        if let Some(msg) = Self::pages_message(view) {
            ui.weak(msg);
            return;
        }
        let PagesView::Ready(list) = view else { return };
        let bookmark = self.detail_mode.selector.as_ref().and_then(|s| s.bookmark);
        ui.horizontal(|ui| {
            ui.label(i18n::t().detail_mode_pages_header(list.len()));
            if pages.waiting_extract(path) {
                ui.weak(i18n::t().detail_mode_extracting());
            }
            if let Some(b) = bookmark {
                ui.label(egui::RichText::new(format!("■ {} p.{}", i18n::t().detail_mode_bookmark(), b + 1)).color(BOOKMARK_COLOR));
            }
            let mut ignore = self.detail_mode.ignore_bookmark;
            let r = ui.checkbox(&mut ignore, i18n::t().detail_mode_ignore_bookmark_label())
                .on_hover_text(i18n::t().detail_mode_ignore_bookmark_hint());
            if r.changed() {
                self.detail_mode.ignore_bookmark = ignore;
                // 今のアーカイブにも、すぐ当て直す（ONなら先頭へ、OFFならしおりの位置へ）。
                if let Some(sel) = self.detail_mode.selector.as_mut() {
                    sel.resolved = false;
                }
                self.persist_state();
            }
            self.draw_thumb_size_slider(ui);
        });
        let cell_h = thumb_size(self.detail_mode.thumb_px, self.config.thumb_size as f32);
        let cell_w = (cell_h / std::f32::consts::SQRT_2).round();
        let label_h = 16.0;
        let gap = 8.0;
        let cols = (((ui.available_width() + gap) / (cell_w + gap)).floor() as usize).max(1);
        let selector = self.detail_mode.selector.as_ref().map_or(0, |s| s.pos);
        let mut scroll_to_selector = self.detail_mode.selector.as_ref().is_some_and(|s| s.scroll);
        let letterbox = if ui.visuals().dark_mode { egui::Color32::BLACK } else { egui::Color32::WHITE };
        let mut picked: Option<usize> = None;
        let mut opened: Option<usize> = None;
        let mut wanted: Vec<(usize, String)> = Vec::new();
        egui::ScrollArea::vertical()
            .id_salt(("detail_pages", path))
            .scroll_source(egui::scroll_area::ScrollSource::ALL)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("detail_pages_grid").num_columns(cols).spacing([gap, gap]).show(ui, |ui| {
                    for (pos, page) in list.iter().enumerate() {
                        let (cell, response) = ui.allocate_exact_size(egui::vec2(cell_w, cell_h + label_h), egui::Sense::click());
                        if ui.is_rect_visible(cell) {
                            let img = egui::Rect::from_min_size(cell.min, egui::vec2(cell_w, cell_h));
                            let painter = ui.painter();
                            match pages.thumb(path, page.original_index) {
                                Some(Some(tex)) => {
                                    painter.rect_filled(img, 2.0, letterbox);
                                    let fit = fit_rect_contain(img, tex.size_vec2());
                                    painter.image(tex.id(), fit, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                                }
                                Some(None) => {
                                    painter.rect_filled(img, 2.0, EMPTY_CELL);
                                    painter.text(img.center(), egui::Align2::CENTER_CENTER, "×", egui::FontId::proportional(18.0), ui.visuals().weak_text_color());
                                }
                                None => {
                                    painter.rect_filled(img, 2.0, EMPTY_CELL);
                                    wanted.push((page.original_index, page.entry_name.clone()));
                                }
                            }
                            let mut label = (pos + 1).to_string();
                            if bookmark == Some(pos) {
                                painter.rect_stroke(img, 2.0, egui::Stroke::new(2.0, BOOKMARK_COLOR), egui::StrokeKind::Inside);
                                label = format!("{label}  {}", i18n::t().detail_mode_bookmark());
                            }
                            if pos == selector {
                                painter.rect_stroke(img.expand(2.0), 3.0, egui::Stroke::new(2.5, SELECTOR_COLOR), egui::StrokeKind::Outside);
                            }
                            painter.text(egui::pos2(cell.left() + 2.0, img.bottom() + 2.0), egui::Align2::LEFT_TOP, label, egui::FontId::proportional(11.0), ui.visuals().weak_text_color());
                            response.clone().on_hover_text(&page.display_name);
                        }
                        if scroll_to_selector && pos == selector {
                            // しおりの位置・移動ボタンの移動先へは、見えていなければ流さずにいきなり移る。
                            if !ui.clip_rect().contains_rect(cell) {
                                ui.scroll_to_rect_animation(cell, Some(egui::Align::Center), egui::style::ScrollAnimation::none());
                            }
                            scroll_to_selector = false;
                        }
                        if response.double_clicked() {
                            opened = Some(pos);
                        } else if response.clicked() {
                            picked = Some(pos);
                        }
                        if (pos + 1) % cols == 0 {
                            ui.end_row();
                        }
                    }
                });
            });
        pages.request_thumbs(path, &wanted, self.config.thumb_size);
        if let Some(sel) = self.detail_mode.selector.as_mut() {
            sel.scroll = false;
            if let Some(pos) = picked.or(opened) {
                sel.pos = pos;
            }
        }
        if let Some(pos) = opened {
            self.detail_open_at(path, &list[pos].entry_name);
        }
    }

    /// 内部サムネの大きさのスライダー（無段階、最小48px〜カードのサムネ設定）。数値はすぐ変わるが、
    /// 格子の並べ直しは動かすのをやめて `THUMB_DEBOUNCE` 経ってから。最大にしたら「カード設定に追従」（None）で保存する。
    fn draw_thumb_size_slider(&mut self, ui: &mut egui::Ui) {
        let card_px = self.config.thumb_size as f32;
        let (min, max) = thumb_range(card_px);
        let applied = thumb_size(self.detail_mode.thumb_px, card_px);
        let mut v = self.detail_mode.thumb_draft.map_or(applied, |(d, _)| d);
        ui.add_space(12.0);
        ui.label(i18n::t().detail_mode_thumb_size_label());
        let r = ui.add_enabled(min < max, egui::Slider::new(&mut v, min..=max).show_value(false))
            .on_hover_text(i18n::t().detail_mode_thumb_size_hint());
        ui.label(format!("{} px", v.round() as i32));
        if r.changed() {
            self.detail_mode.thumb_draft = Some((v, std::time::Instant::now()));
        }
        if let Some((d, at)) = self.detail_mode.thumb_draft {
            let waited = at.elapsed();
            if waited >= THUMB_DEBOUNCE {
                self.detail_mode.thumb_draft = None;
                self.detail_mode.thumb_px = (d.round() < max).then_some(d.round());
                self.persist_state();
            } else {
                ui.ctx().request_repaint_after(THUMB_DEBOUNCE - waited);
            }
        }
    }

    /// 右下ペイン: 左にメタ（統合表と原文の折りたたみ）、右にタグ（タグパネルと同じ部品）。境界はドラッグできる。
    fn draw_detail_meta(&mut self, ui: &mut egui::Ui, rect: egui::Rect, path: &std::path::Path) {
        let meta_w = ((rect.width() - SPLITTER_W) * self.detail_mode.meta_ratio).round();
        let meta_rect = egui::Rect::from_min_size(rect.min, egui::vec2(meta_w, rect.height()));
        let split = egui::Rect::from_min_size(egui::pos2(meta_rect.right(), rect.top()), egui::vec2(SPLITTER_W, rect.height()));
        let tag_rect = egui::Rect::from_min_max(egui::pos2(split.right(), rect.top()), rect.max);

        let r = ui.interact(split, ui.id().with("detail_split_meta"), egui::Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_text(i18n::t().detail_mode_splitter_hint());
        if r.double_clicked() {
            self.detail_mode.meta_ratio = META_RATIO_DEFAULT;
        } else if r.dragged() && let Some(p) = r.interact_pointer_pos() {
            self.detail_mode.meta_ratio = ((p.x - rect.left()) / (rect.width() - SPLITTER_W).max(1.0)).clamp(META_RANGE.0, META_RANGE.1);
        }
        if r.double_clicked() || r.drag_stopped() {
            self.persist_state();
        }
        let color = if r.dragged() || r.hovered() { ui.visuals().selection.bg_fill } else { ui.visuals().widgets.noninteractive.bg_stroke.color };
        ui.painter().rect_filled(split, 0.0, color);

        self.poll_detail_meta(ui.ctx(), path);
        self.draw_detail_meta_table(ui, meta_rect, path);
        self.draw_detail_tags(ui, tag_rect, path);
    }

    /// 選択中のアーカイブの詳細を、別スレッドで1回だけ読む（zip/cbzのみ）。結果が届いたら整形して持つ。
    fn poll_detail_meta(&mut self, ctx: &egui::Context, path: &std::path::Path) {
        let stale = self.detail_mode.meta.as_ref().is_none_or(|m| m.path != path);
        if stale {
            let source = detail_source(path);
            let readable = source != DetailSource::None;
            let state = if readable { MetaState::Loading } else { MetaState::Unsupported };
            // zip はすぐ、7z・tar は同じアーカイブを `SOLID_READ_DELAY` 選び続けてから読み始める。
            let start_at = readable.then(|| {
                let delay = if source == DetailSource::Solid { SOLID_READ_DELAY } else { std::time::Duration::ZERO };
                std::time::Instant::now() + delay
            });
            self.detail_mode.meta = Some(MetaLoad { path: path.to_path_buf(), source, start_at, rx: None, state });
        }
        let Some(m) = self.detail_mode.meta.as_mut() else { return };
        if let Some(at) = m.start_at {
            let now = std::time::Instant::now();
            if now < at {
                ctx.request_repaint_after(at - now);
                return;
            }
            m.start_at = None;
            let (tx, rx) = mpsc::channel();
            let p = path.to_path_buf();
            let source = m.source;
            let image_budget = self.file_cache.max_bytes() as u64;
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let got = match source {
                    DetailSource::Solid => read_solid(&p, image_budget).map(|(b, map)| (LoadedMeta::from_bundle(b), map)),
                    // PDFは文書情報（Info辞書）だけ。開けない（暗号化・壊れている）なら「読めない」。
                    DetailSource::Pdf => crate::fs::archive::pdf::read_info(&p).ok().map(|i| (LoadedMeta::from_pdf(i), None)),
                    _ => meta::read_zip_bundle(&p).map(|b| (LoadedMeta::from_bundle(b), None)),
                };
                let _ = tx.send(got);
                ctx.request_repaint();
            });
            m.rx = Some(rx);
        }
        let Some(rx) = &m.rx else { return };
        let got = match rx.try_recv() {
            Ok(r) => Some(r),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(None),
        };
        let Some(got) = got else { return };
        m.rx = None;
        let solid = m.source == DetailSource::Solid;
        let mut extracted = None;
        let mut too_large = false;
        m.state = match got {
            Some((loaded, map)) => {
                too_large = solid && map.is_none();
                extracted = map;
                MetaState::Loaded(Box::new(loaded))
            }
            None => MetaState::Unreadable,
        };
        // 7z・tar は、同じ通し読みで作った画像の表を内部サムネ・大きい画像にも渡す（ワーカーが展開し直さない）。
        if let Some(pages) = self.detail_mode.pages.as_mut() {
            if let Some(map) = extracted {
                pages.set_extracted(path, map);
            } else if too_large {
                pages.set_too_large(path);
            }
        }
    }

    fn draw_detail_meta_table(&mut self, ui: &mut egui::Ui, rect: egui::Rect, path: &std::path::Path) {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(12.0, 6.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(rect);
        let ui = &mut child;
        let t = i18n::t();
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
        let md = std::fs::metadata(path).ok();
        let mtime = md.as_ref().map(|m| m.modified().unwrap_or(std::time::UNIX_EPOCH));
        let size = md.as_ref().map_or(0, |m| m.len());
        let info = self.fresh_archive_info(path, mtime, size);
        let db = DbVals {
            rating: self.archive_rating_of(path),
            page_count: info.as_ref().map_or(0, |r| r.page_count),
            source_rating: info.as_ref().map_or(crate::neko_dir::SourceRating::Unknown, |r| r.source_rating),
            mtime_text: mtime.map(|m| format_mtime(m, &self.card_date_format, t)).unwrap_or_default(),
            size_text: humanize_size(size),
        };
        let format = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_uppercase();
        let state = self.detail_mode.meta.as_ref().filter(|m| m.path == path).map(|m| &m.state);
        let loaded = match state {
            Some(MetaState::Loaded(l)) => Some(&**l),
            _ => None,
        };
        let rows = summary_rows(&file_name, &format, loaded, &db);
        egui::ScrollArea::vertical()
            .id_salt(("detail_meta", path))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(&file_name).strong().size(15.0)).wrap());
                ui.add_space(4.0);
                draw_meta_table(ui, &rows);
                ui.add_space(8.0);
                ui.label(egui::RichText::new(t.detail_mode_raw_heading()).strong());
                match state {
                    Some(MetaState::Loading) => {
                        ui.weak(t.detail_loading());
                    }
                    Some(MetaState::Unsupported) => {
                        ui.weak(t.detail_mode_meta_unsupported());
                    }
                    Some(MetaState::Loaded(l)) if !l.sections.is_empty() => {
                        for (i, (title, body)) in l.sections.iter().enumerate() {
                            egui::CollapsingHeader::new(title).id_salt(("detail_raw", path, i)).default_open(false).show(ui, |ui| {
                                super::detail_window::draw_pane_body(ui, body);
                            });
                        }
                    }
                    _ => {
                        ui.weak(t.detail_none());
                    }
                }
            });
    }

    /// タグ: タグパネルの中身（タグ管理の入口・メインタグ・属性タグ）をそのまま置く。
    fn draw_detail_tags(&mut self, ui: &mut egui::Ui, rect: egui::Rect, path: &std::path::Path) {
        let inner = rect.shrink2(egui::vec2(8.0, 6.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(rect);
        let ui = &mut child;
        // 幅は何も描く前に確定させる（タグパネルと同じ理由。中身が収まらないと max_rect ごと広がる）。
        let content_w = ui.available_width();
        self.draw_tag_trial_banner(ui);
        self.draw_tag_entry_menu(ui);
        ui.add_space(4.0);
        self.sync_tag_binding(path);
        self.draw_tag_panel_main_tags(ui);
        ui.separator();
        let attr_rect = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(content_w, ui.available_height()));
        ui.scope_builder(egui::UiBuilder::new().max_rect(attr_rect), |ui| {
            self.draw_tag_panel_attr_tags(ui);
        });
    }
}

/// 読み出した詳細（1アーカイブ分）を、表示用に整えたもの。
pub(super) struct LoadedMeta {
    detail: DetailMeta,
    json: Option<JsonMeta>,
    image_count: usize,
    sections: Vec<(String, PaneBody)>,
    /// PDFの文書情報（Info辞書）。zip・7z・tar は None。
    pdf: Option<crate::fs::archive::pdf::PdfInfo>,
}

impl LoadedMeta {
    fn from_bundle(b: ZipBundle) -> Self {
        let json = b.detail.meta_json.as_deref().and_then(JsonMeta::parse);
        let sections = super::detail_window::sections_of(&b.detail);
        Self { detail: b.detail, json, image_count: b.image_count, sections, pdf: None }
    }

    /// PDF: 「メタデータ」には「PDF情報」の折りたたみ1つ（文書情報の全項目＋PDFのバージョン）。
    fn from_pdf(info: crate::fs::archive::pdf::PdfInfo) -> Self {
        let mut rows: Vec<(String, String)> = info.fields.iter().map(|(f, v)| (pdf_field_label(*f).to_owned(), v.clone())).collect();
        rows.push((i18n::tr("PDFバージョン", "PDF version", "PDF版本").to_owned(), info.version.clone()));
        let sections = vec![(i18n::tr("PDF情報", "PDF info", "PDF信息").to_owned(), PaneBody::Fields(rows))];
        Self { detail: DetailMeta::default(), json: None, image_count: info.page_count, sections, pdf: Some(info) }
    }
}

/// PDFの文書情報の項目名。
fn pdf_field_label(f: crate::fs::archive::pdf::PdfInfoField) -> &'static str {
    use crate::fs::archive::pdf::PdfInfoField as F;
    match f {
        F::Title => i18n::tr("題名", "Title", "标题"),
        F::Author => i18n::tr("作者", "Author", "作者"),
        F::Subject => i18n::tr("主題", "Subject", "主题"),
        F::Keywords => i18n::tr("キーワード", "Keywords", "关键词"),
        F::Creator => i18n::tr("作成アプリ", "Creator", "创建程序"),
        F::Producer => i18n::tr("PDF変換", "Producer", "PDF生成程序"),
        F::Created => i18n::tr("作成日時", "Created", "创建时间"),
        F::Modified => i18n::tr("更新日時", "Modified", "修改时间"),
    }
}

pub(super) enum MetaState {
    Loading,
    /// 7z・tar（まだ読まない）。
    Unsupported,
    /// zipとして開けなかった。
    Unreadable,
    Loaded(Box<LoadedMeta>),
}

pub(super) struct MetaLoad {
    path: PathBuf,
    source: DetailSource,
    /// 読み始める時刻（7z・tar は少し待つ）。読み始めたら None。
    start_at: Option<std::time::Instant>,
    /// 結果: 整形済みのメタと、7z・tar なら画像の表。
    rx: Option<mpsc::Receiver<Option<(LoadedMeta, Option<detail_pages::ExtractedMap>)>>>,
    state: MetaState,
}

/// 7z・tar を通し読みして、詳細と画像の表を返す（別スレッドで呼ぶ）。7z・tar の機能を外したビルドでは None。
/// 画像の合計が `image_budget` を超えるものは、画像の表が None（詳細だけ）。
fn read_solid(path: &std::path::Path, image_budget: u64) -> Option<(ZipBundle, Option<detail_pages::ExtractedMap>)> {
    #[cfg(any(feature = "fmt-7z", feature = "fmt-tar"))]
    {
        meta::read_solid_bundle(path, image_budget).map(|(b, map)| (b, map.map(std::sync::Arc::new)))
    }
    #[cfg(not(any(feature = "fmt-7z", feature = "fmt-tar")))]
    {
        let _ = (path, image_budget);
        None
    }
}

/// 統合表を、罫線つきの2組（項目名｜値｜項目名｜値）で描く。項目名の列幅は最長の項目名に合わせ、
/// 値の列は残りを半分ずつ。題名（ファイル名のこともある）は `TITLE_MAX_ROWS` 行まで折り返し、その行だけ高くなる。
/// それでも収まらなければ最後の行の末尾を「…」で切り詰め、ホバーで全文を出す。
/// ほかの値は収まらなければ末尾を省略し、ホバーで全文を出す。
fn draw_meta_table(ui: &mut egui::Ui, rows: &[Row]) {
    const ROW_H: f32 = 22.0;
    const PAD: f32 = 6.0;
    const WRAP_PAD_Y: f32 = 3.0;
    const TITLE_MAX_ROWS: usize = 3;
    let t = i18n::t();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let text_color = ui.visuals().text_color();
    let key_w = rows
        .iter()
        .map(|r| ui.painter().layout_no_wrap(t.detail_mode_field(r.key).to_owned(), font.clone(), text_color).size().x)
        .fold(0.0_f32, f32::max)
        + PAD * 2.0;
    let total_w = ui.available_width();
    let val_w = ((total_w - key_w * 2.0) / 2.0).max(40.0);
    // 折り返す値（題名）の文字の並び。行数を抑え、溢れたら「…」で切る。
    let wrapped: Vec<Option<std::sync::Arc<egui::Galley>>> = rows
        .iter()
        .map(|r| {
            (r.key == "title").then(|| {
                let mut job = egui::text::LayoutJob::simple(r.value.clone(), font.clone(), text_color, val_w - PAD * 2.0);
                job.wrap = egui::text::TextWrapping {
                    max_width: val_w - PAD * 2.0,
                    max_rows: TITLE_MAX_ROWS,
                    break_anywhere: false,
                    overflow_character: Some('…'),
                };
                ui.painter().layout_job(job)
            })
        })
        .collect();
    // 行ごとの高さ。折り返す値がある行は、その高さに合わせる。
    let n_lines = rows.len().div_ceil(2);
    let heights: Vec<f32> = (0..n_lines)
        .map(|line| {
            wrapped.iter().skip(line * 2).take(2).flatten().fold(ROW_H, |h, g| h.max(g.size().y + WRAP_PAD_Y * 2.0))
        })
        .collect();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(key_w * 2.0 + val_w * 2.0, heights.iter().sum()), egui::Sense::hover());
    let xs = [rect.left(), rect.left() + key_w, rect.left() + key_w + val_w, rect.left() + key_w * 2.0 + val_w, rect.right()];
    let line = egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color);
    let key_bg = ui.visuals().faint_bg_color;
    let mut tops = Vec::with_capacity(n_lines);
    let mut y = rect.top();
    for h in &heights {
        tops.push(y);
        y += h;
    }
    for (i, row) in rows.iter().enumerate() {
        let (line_i, side) = (i / 2, i % 2);
        let (top, h) = (tops[line_i], heights[line_i]);
        let key_rect = egui::Rect::from_min_max(egui::pos2(xs[side * 2], top), egui::pos2(xs[side * 2 + 1], top + h));
        let val_rect = egui::Rect::from_min_max(egui::pos2(xs[side * 2 + 1], top), egui::pos2(xs[side * 2 + 2], top + h));
        ui.painter().rect_filled(key_rect, 0.0, key_bg);
        ui.put(key_rect.shrink2(egui::vec2(PAD, 0.0)), egui::Label::new(egui::RichText::new(t.detail_mode_field(row.key)).weak()).truncate());
        if let Some(g) = &wrapped[i] {
            let pos = egui::pos2(val_rect.left() + PAD, val_rect.center().y - g.size().y / 2.0);
            ui.painter().galley(pos, g.clone(), text_color);
            if g.elided {
                ui.interact(val_rect, ui.id().with(("detail_meta_wrap", i)), egui::Sense::hover()).on_hover_text(&row.value);
            }
        } else {
            ui.put(val_rect.shrink2(egui::vec2(PAD, 0.0)), egui::Label::new(&row.value).truncate());
        }
    }
    // 罫線: 外枠・行の境・列の境。
    let painter = ui.painter();
    painter.rect_stroke(rect, 0.0, line, egui::StrokeKind::Inside);
    for top in &tops[1..] {
        painter.hline(rect.x_range(), *top, line);
    }
    for x in &xs[1..4] {
        painter.vline(*x, rect.y_range(), line);
    }
}

/// 統合表に使うDB・ファイルの値。
struct DbVals {
    rating: Option<crate::spread_state::ArchiveRating>,
    /// 0 は未取得。
    page_count: u32,
    source_rating: crate::neko_dir::SourceRating,
    mtime_text: String,
    size_text: String,
}

#[derive(Debug, PartialEq, Eq)]
struct Row {
    key: &'static str,
    value: String,
}

const NONE_TEXT: &str = "—";

/// 統合表の行。同じ項目が複数の出どころにあるときの優先順:
/// 題名 meta.json(日本語題)→ComicInfo Title→ファイル名／作者 meta.json artist→ComicInfo Writer→Penciller／
/// グループ meta.json group→ComicInfo Publisher／言語 meta.json→ComicInfo LanguageISO／
/// ページ数 DBの実数→zip内の画像数／公開評価 info.txt→DB（走査の記録）。評価・訪問回数はDB。
/// 値が無い項目は「—」。
fn summary_rows(file_name: &str, format: &str, loaded: Option<&LoadedMeta>, db: &DbVals) -> Vec<Row> {
    let t = i18n::t();
    let row = |key, v: Option<String>| Row { key, value: v.unwrap_or_else(|| NONE_TEXT.to_owned()) };
    let json = loaded.and_then(|l| l.json.as_ref());
    let comic = |tag: &str| {
        loaded
            .and_then(|l| l.detail.comic_info.as_ref())
            .and_then(|c| c.fields.iter().find(|(t, _)| *t == tag))
            .map(|(_, v)| v.clone())
    };
    let nonempty = |v: Option<String>| v.filter(|s| !s.is_empty());
    let joined = |v: &[String]| (!v.is_empty()).then(|| v.join(", "));
    let stem = std::path::Path::new(file_name).file_stem().and_then(|s| s.to_str()).unwrap_or(file_name).to_owned();

    let pdf = |f| loaded.and_then(|l| l.pdf.as_ref()).and_then(|p| p.get(f)).map(str::to_owned);
    use crate::fs::archive::pdf::PdfInfoField;
    let title = nonempty(json.and_then(|j| j.title_japanese.clone()))
        .or_else(|| comic("Title"))
        .or_else(|| pdf(PdfInfoField::Title))
        .unwrap_or(stem);
    let author = json
        .and_then(|j| joined(&j.artists))
        .or_else(|| comic("Writer"))
        .or_else(|| comic("Penciller"))
        .or_else(|| pdf(PdfInfoField::Author));
    let group = json.and_then(|j| joined(&j.groups)).or_else(|| comic("Publisher"));
    let language = json.and_then(|j| joined(&j.languages)).or_else(|| comic("LanguageISO"));
    let pages = if db.page_count > 0 {
        Some(db.page_count.to_string())
    } else {
        loaded.filter(|l| l.image_count > 0).map(|l| l.image_count.to_string())
    };
    let rating = db.rating.map(|r| {
        if r.rating_half == 0 { t.rating_unrated().to_owned() } else { format!("★{:.1}", f32::from(r.rating_half) / 2.0) }
    });
    let visits = db.rating.map(|r| r.visit_count.to_string());
    let source_rating = loaded
        .and_then(|l| l.detail.info_rating)
        .or(match db.source_rating {
            crate::neko_dir::SourceRating::Value(x) => Some(x),
            _ => None,
        })
        .map(meta::format_source_rating);
    vec![
        row("title", Some(title)),
        row("author", author),
        row("group", group),
        row("language", language),
        row("pages", pages),
        row("rating", rating),
        row("visits", visits),
        row("source_rating", source_rating),
        row("mtime", (!db.mtime_text.is_empty()).then(|| db.mtime_text.clone())),
        row("size", Some(db.size_text.clone())),
        row("format", (!format.is_empty()).then(|| format.to_owned())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_state_round_trips() {
        let st = DetailModeState { left_ratio: 0.4, top_ratio: 0.6, strip_h: Some(120.0), meta_ratio: 0.5, ..Default::default() };
        let back = DetailModeState::from_state_str(&st.as_state_str());
        assert_eq!((back.left_ratio, back.top_ratio, back.strip_h, back.meta_ratio), (0.4, 0.6, Some(120.0), 0.5));
        // P1の3項目の保存値も読める（メタの比は既定）
        assert_eq!(DetailModeState::from_state_str("0.4,0.6,120").meta_ratio, META_RATIO_DEFAULT);
        // 5項目目（しおりに反映させない）。無ければOFF
        let st = DetailModeState { ignore_bookmark: true, ..Default::default() };
        assert!(DetailModeState::from_state_str(&st.as_state_str()).ignore_bookmark);
        assert!(!DetailModeState::from_state_str("0.4,0.6,120,0.5").ignore_bookmark);
    }

    #[test]
    fn default_strip_is_saved_as_empty_and_read_back_as_default() {
        let st = DetailModeState::default();
        assert!(st.as_state_str().contains(",,"));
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

    fn db(page_count: u32) -> DbVals {
        DbVals {
            rating: None,
            page_count,
            source_rating: crate::neko_dir::SourceRating::Unknown,
            mtime_text: String::new(),
            size_text: "1 MB".into(),
        }
    }

    fn loaded(json: Option<JsonMeta>, comic: &[(&'static str, &str)], image_count: usize, info_rating: Option<u32>) -> LoadedMeta {
        let comic_info = (!comic.is_empty()).then(|| crate::fs::archive::meta::ComicInfo {
            fields: comic.iter().map(|(k, v)| (*k, (*v).to_owned())).collect(),
        });
        LoadedMeta {
            detail: DetailMeta { comic_info, info_rating, ..Default::default() },
            json,
            image_count,
            sections: Vec::new(),
            pdf: None,
        }
    }

    fn get<'a>(rows: &'a [Row], key: &str) -> &'a str {
        rows.iter().find(|r| r.key == key).unwrap().value.as_str()
    }

    #[test]
    fn json_wins_over_comic_info_and_comic_info_over_file_name() {
        let json = JsonMeta { title_japanese: Some("題J".into()), artists: vec!["A1".into(), "A2".into()], ..Default::default() };
        let l = loaded(Some(json), &[("Title", "題C"), ("Writer", "W"), ("Publisher", "P"), ("LanguageISO", "ja")], 0, None);
        let rows = summary_rows("x.zip", "ZIP", Some(&l), &db(0));
        assert_eq!(get(&rows, "title"), "題J");
        assert_eq!(get(&rows, "author"), "A1, A2");
        assert_eq!(get(&rows, "group"), "P");
        assert_eq!(get(&rows, "language"), "ja");
        let l = loaded(None, &[("Penciller", "Pen")], 0, None);
        let rows = summary_rows("本の名前.zip", "ZIP", Some(&l), &db(0));
        assert_eq!(get(&rows, "title"), "本の名前");
        assert_eq!(get(&rows, "author"), "Pen");
        assert_eq!(get(&rows, "group"), NONE_TEXT);
    }

    #[test]
    fn pdf_info_fills_title_author_and_pages_and_lists_all_fields() {
        use crate::fs::archive::pdf::{PdfInfo, PdfInfoField as F};
        let info = PdfInfo {
            fields: vec![(F::Title, "題P".into()), (F::Author, "著P".into()), (F::Keywords, "k1, k2".into())],
            page_count: 12,
            version: "1.7".into(),
        };
        let l = LoadedMeta::from_pdf(info);
        let rows = summary_rows("x.pdf", "PDF", Some(&l), &db(0));
        assert_eq!(get(&rows, "title"), "題P");
        assert_eq!(get(&rows, "author"), "著P");
        assert_eq!(get(&rows, "pages"), "12");
        assert_eq!(get(&rows, "format"), "PDF");
        // 「メタデータ」は「PDF情報」1つ。統合表に無い Keywords と版もここに出る。
        assert_eq!(l.sections.len(), 1);
        let PaneBody::Fields(f) = &l.sections[0].1 else { panic!("項目の表") };
        assert_eq!(f.len(), 4);
        assert_eq!(f[2].1, "k1, k2");
        assert_eq!(f[3].1, "1.7");
        // 題名が無ければファイル名。
        let l = LoadedMeta::from_pdf(PdfInfo { page_count: 1, version: "1.4".into(), ..Default::default() });
        assert_eq!(get(&summary_rows("本.pdf", "PDF", Some(&l), &db(0)), "title"), "本");
    }

    #[test]
    fn pages_prefer_db_then_image_count_and_public_rating_prefers_info_txt() {
        let l = loaded(None, &[], 33, Some(482));
        let rows = summary_rows("x.zip", "ZIP", Some(&l), &db(40));
        assert_eq!(get(&rows, "pages"), "40");
        // info.txt の値（482）が、DBの記録より優先される
        let mut d = db(40);
        d.source_rating = crate::neko_dir::SourceRating::Value(300);
        let rows = summary_rows("x.zip", "ZIP", Some(&l), &d);
        assert_eq!(get(&rows, "source_rating"), meta::format_source_rating(482));
        let rows = summary_rows("x.zip", "ZIP", Some(&l), &db(0));
        assert_eq!(get(&rows, "pages"), "33");
        let rows = summary_rows("x.7z", "7Z", None, &d);
        assert_eq!(get(&rows, "source_rating"), meta::format_source_rating(300));
        let rows = summary_rows("x.7z", "7Z", None, &db(0));
        assert_eq!(get(&rows, "pages"), NONE_TEXT);
    }

    #[test]
    fn selector_starts_at_the_bookmark_or_the_first_page() {
        let list: Vec<PageEntry> = ["a/01.jpg", "a/02.jpg", "a/03.jpg"]
            .iter()
            .enumerate()
            .map(|(i, n)| PageEntry { entry_name: (*n).into(), display_name: (*n).into(), original_index: i })
            .collect();
        assert_eq!(initial_selector(&list, Some("a/03.jpg"), false), (2, Some(2)));
        assert_eq!(initial_selector(&list, Some("消えた.jpg"), false), (0, None));
        assert_eq!(initial_selector(&list, None, false), (0, None));
        // 反映させない設定: 先頭から始めるが、しおりの印の位置は返す
        assert_eq!(initial_selector(&list, Some("a/03.jpg"), true), (0, Some(2)));
    }

    #[test]
    fn thumb_size_stays_between_min_and_card_size_and_never_inverts() {
        assert_eq!(thumb_size(None, 256.0), 256.0);
        assert_eq!(thumb_size(Some(100.0), 256.0), 100.0);
        assert_eq!(thumb_size(Some(10.0), 256.0), THUMB_MIN_PX);
        // カード設定が下がったら、保存値は最大に収まる
        assert_eq!(thumb_size(Some(200.0), 128.0), 128.0);
        // カード設定が最小より小さくても、最小と最大が逆転しない
        assert_eq!(thumb_range(40.0), (40.0, 40.0));
        assert_eq!(thumb_size(Some(10.0), 40.0), 40.0);
    }

    #[test]
    fn thumb_px_round_trips_and_empty_means_follow_card() {
        let st = DetailModeState { thumb_px: Some(120.0), ..Default::default() };
        assert_eq!(DetailModeState::from_state_str(&st.as_state_str()).thumb_px, Some(120.0));
        assert_eq!(DetailModeState::from_state_str(&DetailModeState::default().as_state_str()).thumb_px, None);
        assert_eq!(DetailModeState::from_state_str("0.4,0.6,120,0.5,1").thumb_px, None);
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

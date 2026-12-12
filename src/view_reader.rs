use crate::gui_config::{SlideshowManualBehavior, ThumbbarPos, TransitionKind, ViewerConfig};
use crate::controller::{ViewerNav, ViewerOutput};
use crate::i18n;
use crate::log_key;
use crate::types::ReaderSortKey as ViewerSortKey;
pub use crate::types::{PageMode, ViewerEntry};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::cache::{AnimationFrameDiagnostic, AnimationInstanceId, PageCache, PageContent};
use crate::gui_config::WindowSlot;
use crate::fs::archive;
use crate::spread_offset::SpreadOffset;
use crate::rotation::{self, RotationState};
use crate::toolbar::{BarGroup, ViewerBarItem};
use crate::keymap::{Keymap, ReaderAction, MouseAction, MouseCombo};

/// 自動ハイドのメニューバーが、ホバーを外れてから引っ込むまでの待機(秒)。
const MENUBAR_HIDE_WAIT_SEC: f64 = 1.0;
/// 自動ハイドのメニューバーの保持域の余白(px)。バー高にこれを足した範囲は、ポインタが乗っている間バーが残る。
/// ツールボックスをバーの下へ押し下げるときの隙間にも同じ値を使う（保持域の外に出して、掴めるようにする）。
const MENUBAR_KEEP_MARGIN: f32 = 10.0;
/// 仮想タイトル帯が、ホバーを外れてから隠れるまでの待機(秒)。
const TITLE_BAND_HIDE_WAIT_SEC: f64 = 3.0;

const SCROLL_THRESHOLD: f32 = 50.0;
/// アニメ専用パイプラインへ一度に許可するデコード先行幅。
/// UIが可視アニメをtickしている間だけ、到達のたびに次の範囲を追加する。
const ANIM_DECODE_AHEAD_FRAMES: usize = 8;
/// content_px の初回フレーム前プレースホルダ。draw() 冒頭で毎フレーム実測値に
/// 上書きされるため、実際のデコードターゲットには事実上使われない。
const CONTENT_PX_PLACEHOLDER: (u32, u32) = (1920, 1080);
/// 実測前のGPUテクスチャ1辺の上限（egui-wgpu の既定デバイス上限）。
const MAX_TEXTURE_SIDE_FALLBACK: usize = 8192;

/// デコード目標の1辺を、GPUテクスチャの1辺上限へ収める。
/// 上限を超えたテクスチャはwgpuの検証エラーになるため、見開きの2倍やGUI設定の上限値
/// （最大7680の2倍=15360）が上限を超えないよう、デコード目標の段階で切る。
pub(crate) fn clamp_decode_edge(edge: u32, max_texture_side: usize) -> u32 {
    edge.min(max_texture_side.min(u32::MAX as usize) as u32).max(1)
}
/// 虫眼鏡中のデコード目標（縦横比を保って収める箱）。通常は1辺 `max_decode_edge` の正方形（長辺がその値まで）。
/// 幅フィットは溢れる縦を、高さフィットは溢れる横を、GPUテクスチャの1辺上限まで広げる。
/// 長辺基準のままだと、縦長のウェブトゥーン（例 800x20000）が幅 160px まで縮められてぼやけるため。
/// 上限（約8192px）を超える超長尺は、それでも縮む（タイル分割はしない方針）。
pub(crate) fn magnifier_decode_target(max_decode_edge: u32, max_texture_side: usize, fit_mode: crate::magnifier::FitMode) -> (u32, u32) {
    use crate::magnifier::FitMode;
    let edge = clamp_decode_edge(max_decode_edge, max_texture_side);
    let long = clamp_decode_edge(u32::MAX, max_texture_side);
    match fit_mode {
        FitMode::Contain => (edge, edge),
        FitMode::Width => (edge, long),
        FitMode::Height => (long, edge),
    }
}

/// サムネイルバー: 現在ページを中心にこの枚数分だけ先取り要求する（暫定固定値）。
/// フェーズ2で実際の可視範囲ベースに置き換え予定。
const THUMBBAR_ENQUEUE_WINDOW: i32 = 40;
const FULL_UV: egui::Rect =
    egui::Rect { min: egui::pos2(0.0, 0.0), max: egui::pos2(1.0, 1.0) };

/// 実行中のオフセット方向を、ファイル先頭から復帰するための保存値へ正規化する。
/// ±1 はどちらも同じ1ページずれを表すため、先頭実ページを欠落させない -1 に揃える。
pub(crate) fn normalize_saved_spread_offset(offset: i32) -> i32 {
    if offset == 0 { 0 } else { -1 }
}

fn next_anim_decode_request(
    displayed_frame: usize,
    requested_through: usize,
    ring_capacity: usize,
) -> usize {
    // producerの到達位置を基準にすると、描画が止まっていても要求が自己増殖し、
    // 厳密に待っている次フレームをリングから追い出してしまう。
    let ahead = ANIM_DECODE_AHEAD_FRAMES.min(ring_capacity.max(1));
    requested_through.max(displayed_frame.saturating_add(ahead))
}

/// 1ページだけずれる見開き遷移を、退場・共通・入場ページへ分解する。
/// 共通ページを旧/新の両見開きで二重描画しないため、テクスチャではなく論理ページ番号で判定する。
fn offset_transition_pages(from_lo: i32, to_lo: i32) -> Option<(i32, i32, i32)> {
    if (to_lo - from_lo).abs() != 1 {
        return None;
    }
    let old = [from_lo, from_lo + 1];
    let new = [to_lo, to_lo + 1];
    let old_only = old.into_iter().find(|page| !new.contains(page))?;
    let shared = old.into_iter().find(|page| new.contains(page))?;
    let new_only = new.into_iter().find(|page| !old.contains(page))?;
    Some((old_only, shared, new_only))
}

fn visual_spread_pages(lo: i32, right_binding: bool) -> [i32; 2] {
    if right_binding { [lo + 1, lo] } else { [lo, lo + 1] }
}

fn lerp_rect(from: egui::Rect, to: egui::Rect, t: f32) -> egui::Rect {
    egui::Rect::from_min_max(
        from.min + (to.min - from.min) * t,
        from.max + (to.max - from.max) * t,
    )
}

fn place_next_to(rect: egui::Rect, anchor: egui::Rect, on_left: bool) -> egui::Rect {
    let center_x = if on_left {
        anchor.left() - rect.width() / 2.0
    } else {
        anchor.right() + rect.width() / 2.0
    };
    egui::Rect::from_center_size(egui::pos2(center_x, anchor.center().y), rect.size())
}

fn animation_instance_changed(
    previous: Option<AnimationInstanceId>,
    current: AnimationInstanceId,
) -> bool {
    previous.is_some_and(|previous| previous != current)
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// リングバッファ上の指定フレームをテクスチャとして登録する。
/// フレームが手に入らない（エビクト済み等）場合は None。
fn upload_ring_frame(
    ctx: &egui::Context,
    orig_i: usize,
    ring: &crate::cache::RingAnimation,
    index: usize,
) -> Option<egui::TextureHandle> {
    let (w, h, raw) = ring.try_with_frame(index, |f| {
        (f.image.width(), f.image.height(), f.image.as_raw().clone())
    })?;
    let color_image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &raw);
    Some(ctx.load_texture(
        format!("page_{orig_i}"),
        color_image,
        egui::TextureOptions::LINEAR,
    ))
}

fn log_anim_texture_upload(
    archive_path: &std::path::Path,
    orig_i: usize,
    previous_generation: Option<u64>,
    generation: u64,
    frame_index: usize,
    visible: bool,
    generation_changed: bool,
    elapsed: Duration,
) {
    if generation_changed || elapsed >= Duration::from_millis(8) {
        crate::log_perf!(
            "[diag/anim-texture] archive={:?} page={} previous_generation={:?} generation={} frame={} visible={} reason={} upload={:.1}ms",
            archive_path,
            orig_i,
            previous_generation,
            generation,
            frame_index,
            visible,
            if generation_changed { "generation-change" } else { "frame-update" },
            elapsed.as_secs_f64() * 1000.0,
        );
    }
}

/// `bounds` の中に `img_size` を縦横比を保ったまま収める（contain-fit）矩形を返す。
/// サムネイルバーの正方形枠に、実際のサムネイル画像(縦長/横長)を収めるのに使う。
pub(crate) fn fit_rect_contain(bounds: egui::Rect, img_size: egui::Vec2) -> egui::Rect {
    if img_size.x <= 0.0 || img_size.y <= 0.0 {
        return bounds;
    }
    let scale = (bounds.width() / img_size.x).min(bounds.height() / img_size.y);
    let size = img_size * scale;
    egui::Rect::from_center_size(bounds.center(), size)
}

/// GIF等アニメーション再生状態（ページごとに保持）
struct AnimState {
    instance_id: AnimationInstanceId,
    frame_index: usize,
    requested_through: usize,
    last_frame_at: Instant,
    /// 非可視ページとして凍結中か。フレーム送り(UIスレッド同期デコード)は可視ページ
    /// 限定のため、裏に回ったアニメはこのフラグを立てて位置を凍結し、再可視化時に
    /// 基準時刻を取り直して続きから再開する（凍結中の経過時間を追走させない）。
    paused: bool,
    /// 同じ欠落状態を毎tick出力しないための異常ログ抑止。
    missing_frame_logged: bool,
}

/// show() の先頭で ctx.input を1回だけ呼び、フレーム全体で使い回す入力スナップショット
struct FrameInput {
    // キー入力
    key_left: bool,
    key_right: bool,
    key_up: bool,
    key_down: bool,
    key_space: bool,
    esc: bool,
    zoom_key: bool,
    fs_key: bool,
    mode1: bool,
    mode2: bool,
    mode3: bool,
    shift4: bool,
    shift5: bool,
    shift_nav_up: bool,
    shift_nav_down: bool,
    key_home: bool,
    key_end: bool,
    slot_apply: Option<usize>,
    /// このフレームで割り当てキーが押されたツールボックス機能のID（keymap の palette 割り当て）。
    palette_keys: Vec<String>,
    // スクロール
    scroll_delta: f32,
    shift_scroll_delta: f32,
    /// 虫眼鏡モード用のホイール量（ノッチ単位・正=上回し）。ページ送りと同じ修飾キー割り当てを
    /// 使うが、スムージング前のイベントから拾う（100%スナップがノッチ単位で効くように）。
    wheel_notches: f32,
    /// 虫眼鏡の拡大縮小の割り当て（既定 Shift+ホイール）のホイール量（ノッチ単位・正=上回し）。
    /// モードのON/OFFに関わらず拾う。
    zoom_wheel_notches: f32,
    /// 幅/高さフィットのホイールスクロール量（points・正=上回し）。ページ送りと同じ割り当てのホイールを
    /// 画像のスクロールへ回すときだけ、`scroll_delta` から移される（それ以外は 0）。
    wheel_scroll_px: f32,
    // ポインタ
    hover_pos: Option<egui::Pos2>,
    middle_clicked: bool,
    primary_clicked: bool,
    // viewport
    outer_rect: Option<egui::Rect>,
    inner_rect: Option<egui::Rect>,
    monitor_size: Option<egui::Vec2>,
    viewport_rect: egui::Rect,
    // Wayland 専用: OS ネイティブ最大化を擬似フルスクへ合流させる判定に使う。
    // Windows では参照しないため dead_code 警告を抑制する。
    #[cfg_attr(windows, allow(dead_code))]
    os_maximized: bool,
    close_requested: bool,
    // 時刻
    dt: f32,
    time: f64,
}

impl FrameInput {
    /// モーダル（キー割当ダイアログ）表示中に、背面のビューアーへ操作が抜けないよう
    /// キー・ホイール・クリックを無効化する。
    fn suppress_for_modal(&mut self) {
        let Self {
            key_left, key_right, key_up, key_down, key_space, esc, zoom_key, fs_key,
            mode1, mode2, mode3, shift4, shift5, shift_nav_up, shift_nav_down, key_home, key_end,
            slot_apply, palette_keys, scroll_delta, shift_scroll_delta, wheel_notches, zoom_wheel_notches,
            middle_clicked, primary_clicked, ..
        } = self;
        for b in [key_left, key_right, key_up, key_down, key_space, esc, zoom_key, fs_key,
                  mode1, mode2, mode3, shift4, shift5, shift_nav_up, shift_nav_down, key_home, key_end,
                  middle_clicked, primary_clicked] {
            *b = false;
        }
        *slot_apply = None;
        palette_keys.clear();
        for f in [scroll_delta, shift_scroll_delta, wheel_notches, zoom_wheel_notches] {
            *f = 0.0;
        }
    }

    /// キー・マウス判定はキーアサイン設定(TODO項目J、[keymap.rs](../keymap.rs))経由。
    /// ホイールは「PagePrev/PageNextのマウス割り当て」「FileNavPrevAlt/NextAltのマウス割り当て」
    /// それぞれの修飾キー条件が現在の入力状態と一致するかを見て、一致した方に生delta(sd.y、
    /// shift成分ありなら+sd.x)を渡す。PagePrev/PageNextは対で同じ条件を持つ想定のため、
    /// 片方から拾えれば十分（Prev側優先、無ければNext側）。
    fn collect(ctx: &egui::Context, keymap: &Keymap) -> Self {
        ctx.input(|i| {
            // 原寸表示中も含め、ホイールは常にページ送りへ渡す（原寸時の画像内スクロールは
            // ScrollAreaのドラッグ/スクロールバー操作に譲り、ホイールとは役割を分離する）。
            let sd = i.smooth_scroll_delta();
            let wheel_amount = |m: MouseCombo| -> f32 {
                if !m.modifiers_match(i) { return 0.0; }
                if m.ctrl {
                    // egui は Ctrl+ホイールを「ズーム」として扱い、スクロール量(smooth_scroll_delta)を
                    // 0にする。Ctrl割り当てのホイールはイベントから直接、同じ単位(points)で拾う。
                    return wheel_event_amount(i, m.shift, WHEEL_LINE_POINTS, 1.0, WHEEL_LINE_POINTS * 10.0);
                }
                sd.y + if m.shift { sd.x } else { 0.0 }
            };
            let wheel_notches_of = |m: MouseCombo| -> f32 {
                if !m.modifiers_match(i) { return 0.0; }
                wheel_event_amount(i, m.shift, 1.0, 1.0 / SCROLL_THRESHOLD, 1.0)
            };
            let act = |a: ReaderAction| keymap.reader_binding(a).key_pressed(i);
            let mouse_of = |a: ReaderAction| keymap.reader_binding(a).effective_mouse();
            let page_mouse = mouse_of(ReaderAction::PagePrev).or_else(|| mouse_of(ReaderAction::PageNext));
            let file_mouse = mouse_of(ReaderAction::FileNavPrevAlt).or_else(|| mouse_of(ReaderAction::FileNavNextAlt));
            // 虫眼鏡の拡大縮小（既定 Shift+ホイール）。他のアクションと割り当てが競合している間は無効
            // （競合を解消できなかった場合に、ファイル移動などと同時に発火しないため）。
            let zoom_mouse = [ReaderAction::MagnifierZoomIn, ReaderAction::MagnifierZoomOut].into_iter()
                .find_map(|a| mouse_of(a).filter(|m| keymap.find_reader_mouse_conflict(*m, a).is_none()));
            let middle_clicked = mouse_of(ReaderAction::ToggleFullscreen)
                .is_some_and(|m| m.action == MouseAction::MiddleClick && m.modifiers_match(i))
                && i.pointer.button_clicked(egui::PointerButton::Middle);
            let slot_apply =
                if      act(ReaderAction::ApplySlot1) { Some(0) }
                else if act(ReaderAction::ApplySlot2) { Some(1) }
                else if act(ReaderAction::ApplySlot3) { Some(2) }
                else if act(ReaderAction::ApplySlot4) { Some(3) }
                else { None };
            let vp = i.viewport();
            Self {
                key_left:           act(ReaderAction::FileNavPrev),
                key_right:          act(ReaderAction::FileNavNext),
                key_up:             act(ReaderAction::PagePrev),
                key_down:           act(ReaderAction::PageNext),
                key_space:          act(ReaderAction::PageAdvanceSpace),
                esc:                act(ReaderAction::CloseOrExitFullscreen),
                zoom_key:           act(ReaderAction::ToggleZoomActual),
                fs_key:             act(ReaderAction::ToggleFullscreen),
                mode1:              act(ReaderAction::PageModeSingle),
                mode2:              act(ReaderAction::PageModeSpreadLeft),
                mode3:              act(ReaderAction::PageModeSpreadRight),
                shift4:             act(ReaderAction::SpreadOffsetPrev),
                shift5:             act(ReaderAction::SpreadOffsetNext),
                shift_nav_up:       act(ReaderAction::FileNavPrevAlt),
                shift_nav_down:     act(ReaderAction::FileNavNextAlt),
                key_home:           act(ReaderAction::JumpFirstPage),
                key_end:            act(ReaderAction::JumpLastPage),
                slot_apply,
                palette_keys:       keymap.palette_bindings()
                    .filter(|(_, kb)| kb.pressed(i))
                    .map(|(id, _)| id.to_string())
                    .collect(),
                scroll_delta:       page_mouse.map(wheel_amount).unwrap_or(0.0),
                shift_scroll_delta: file_mouse.map(wheel_amount).unwrap_or(0.0),
                wheel_notches:      page_mouse.map(wheel_notches_of).unwrap_or(0.0),
                zoom_wheel_notches: zoom_mouse.map(wheel_notches_of).unwrap_or(0.0),
                wheel_scroll_px:    0.0,
                hover_pos:          i.pointer.hover_pos(),
                middle_clicked,
                primary_clicked:    i.pointer.button_clicked(egui::PointerButton::Primary),
                outer_rect:         vp.outer_rect,
                inner_rect:         vp.inner_rect,
                monitor_size:       vp.monitor_size,
                viewport_rect:      i.viewport_rect(),
                os_maximized:       vp.maximized.unwrap_or(false),
                close_requested:    vp.close_requested(),
                dt:                 i.stable_dt.min(0.1),
                time:               i.time,
            }
        })
    }
}

/// egui の既定のホイール1行あたりのポイント数（`line_scroll_speed`、ネイティブ）。
const WHEEL_LINE_POINTS: f32 = 40.0;

/// このフレームのホイールイベントの縦成分（`include_x` ならShift+ホイールの横成分も）を、
/// 単位ごとの係数で換算して合計する。egui が Ctrl+ホイールなどで scroll_delta を空にしても拾える。
fn wheel_event_amount(i: &egui::InputState, include_x: bool, line: f32, point: f32, page: f32) -> f32 {
    i.events.iter().map(|e| match e {
        egui::Event::MouseWheel { unit, delta, .. } => {
            let d = delta.y + if include_x { delta.x } else { 0.0 };
            d * match unit {
                egui::MouseWheelUnit::Line => line,
                egui::MouseWheelUnit::Point => point,
                egui::MouseWheelUnit::Page => page,
            }
        }
        _ => 0.0,
    }).sum()
}

/// ソート条件メニューの選択肢ボタン。未選択でも薄いグレー背景と枠を付けてボタンと分かるようにし、
/// 選択中は `selected_fill` で塗る。エクスプローラー側のソートメニューと共用。
pub(crate) fn sort_choice_button(
    ui: &mut egui::Ui,
    selected: bool,
    text: impl Into<String>,
    selected_fill: egui::Color32,
) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    let (fill, border, text_color) = if selected {
        (selected_fill, selected_fill, egui::Color32::WHITE)
    } else if dark {
        (egui::Color32::from_gray(64), egui::Color32::from_gray(100), ui.visuals().text_color())
    } else {
        (egui::Color32::from_gray(222), egui::Color32::from_gray(180), ui.visuals().text_color())
    };
    ui.add(
        egui::Button::new(egui::RichText::new(sort_label_plain(&text.into()).to_string()).color(text_color))
            .fill(fill)
            .stroke(egui::Stroke::new(1.0, border)),
    )
}

/// 昇順/降順の矢印グリフ。豆腐チェック（glyph_audit）の対象。
pub(crate) const SORT_ASC_ARROW: &str = "↑";
pub(crate) const SORT_DESC_ARROW: &str = "↓";

/// `[昇順]` 形式のi18nラベルから角括弧を外す。ソートメニューでは文字だけで表示する。
pub(crate) fn sort_label_plain(s: &str) -> &str {
    s.trim_matches(['[', ']'])
}

/// 昇順/降順の切り替えボタン。キー選択（グレー塗り）と同列に見えないよう、
/// 塗りなし＋青系の枠線＋矢印付きで描く。
pub(crate) fn sort_order_button(ui: &mut egui::Ui, ascending: bool) -> egui::Response {
    let t = i18n::t();
    let (arrow, word) = if ascending { (SORT_ASC_ARROW, t.sort_asc()) } else { (SORT_DESC_ARROW, t.sort_desc()) };
    let accent = if ui.visuals().dark_mode {
        egui::Color32::from_rgb(110, 160, 235)
    } else {
        egui::Color32::from_rgb(30, 100, 200)
    };
    ui.add(
        egui::Button::new(egui::RichText::new(format!("{arrow} {}", sort_label_plain(word))).color(accent))
            .fill(egui::Color32::TRANSPARENT)
            .stroke(egui::Stroke::new(1.5, accent)),
    )
}

/// 選択中のソート選択肢の塗り色（ビューアー側・エクスプローラー基本キー側）。
pub(crate) const SORT_CHOICE_SELECTED: egui::Color32 = egui::Color32::from_rgb(30, 100, 200);

/// 自然数ソート比較: 数字列は数値として比較、それ以外は文字列として比較
fn nat_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(ac), Some(bc)) => {
                if ac.is_ascii_digit() && bc.is_ascii_digit() {
                    let na = eat_digits(&mut ai);
                    let nb = eat_digits(&mut bi);
                    let ord = na.cmp(&nb);
                    if ord != std::cmp::Ordering::Equal { return ord; }
                } else {
                    ai.next();
                    bi.next();
                    let ord = ac.cmp(&bc);
                    if ord != std::cmp::Ordering::Equal { return ord; }
                }
            }
        }
    }
}

/// ファイル名末尾（拡張子の直前）の半角 ` (n)` を層番号として切り出す。
/// 戻り値は (層番号, 層表記を除いた名前)。無印は層0。` (n)` の前の空白は1つまで取り除く。
/// 括弧しかない名前（`(2).jpg`）や数字以外の括弧（`(a)`）は層なし扱い。
pub(crate) fn split_layer(name: &str) -> (u64, String) {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    if let Some(inner) = stem.strip_suffix(')') {
        if let Some(open) = inner.rfind('(') {
            let digits = &inner[open + 1..];
            let before = &inner[..open];
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) && !before.trim_end().is_empty() {
                let before = before.strip_suffix(' ').unwrap_or(before);
                let layer = digits.parse::<u64>().unwrap_or(u64::MAX);
                return (layer, format!("{before}{ext}"));
            }
        }
    }
    (0, name.to_string())
}

/// 層番号優先の自然順比較: 層番号 → 層表記を除いた名前の自然順 → 元の名前の自然順（決定性のため）。
fn nat_layer_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (la, ba) = split_layer(a);
    let (lb, bb) = split_layer(b);
    la.cmp(&lb)
        .then_with(|| nat_cmp(&ba, &bb))
        .then_with(|| nat_cmp(a, b))
}

fn eat_digits(iter: &mut std::iter::Peekable<std::str::Chars<'_>>) -> u64 {
    let mut n = 0u64;
    while let Some(&c) = iter.peek() {
        if c.is_ascii_digit() {
            iter.next();
            n = n.saturating_mul(10).saturating_add(c as u64 - b'0' as u64);
        } else {
            break;
        }
    }
    n
}

struct RenderFrame {
    tex_lo:      Option<egui::TextureHandle>,
    tex_hi:      Option<egui::TextureHandle>,
    prev_tex_lo: Option<egui::TextureHandle>,
    prev_tex_hi: Option<egui::TextureHandle>,
    animating:   bool,
    t:           f32,
    anim_dir_f:  f32,
    anim_from_lo: i32,
    current_lo:  i32,
    page_mode:   PageMode,
    zoom_actual: bool,
    /// 虫眼鏡モードが有効（ON かつ 単ページ・回転なし・テクスチャ取得済み）。
    /// 有効な間、ホイールは拡縮に使われ、ページ送りには渡さない。
    magnifier:   bool,
    monitor:     Option<egui::Vec2>,
    /// TODO項目B: シングルページ表示に適用する手動回転角度(0/90/180/270)
    rotation_angle: i32,
    /// スライドショー設定のトランジション種類。アニメ中の描画分岐に使う。
    transition_kind: TransitionKind,
    /// 画像情報表示用: 先頭ページ（`spread_lo`）とその次ページの元寸法。範囲外・未デコードなら None。
    page_metas: [Option<crate::cache::PageMeta>; 2],
    /// 画像情報表示用: 表示ページがアニメ情報をもつか（ページ数の「A」）。
    page_animated: bool,
}

/// 右クリック「ファイル詳細」ダイアログの状態。開いた瞬間の情報をスナップショットして保持する
/// （以後のページ送りには追従しない）。
#[derive(Clone)]
struct FileDetailDialogState {
    /// 親アーカイブのファイル名。生ファイル表示中（アーカイブなし）はNone（空白表示）
    archive_name: Option<String>,
    /// 画面右側ページのファイル名（見開きでなければ「ファイル名」欄そのもの）
    right_name: Option<String>,
    /// 画面左側ページのファイル名。見開きでなければNone
    left_name: Option<String>,
}

/// コマ移動のアニメーション（補間）状態。開始時刻は次のフレームの描画で確定する。
/// 倍率か窓寸法が変わったら、オフセットの意味が変わるので打ち切る。
#[derive(Clone, Copy, Debug)]
struct KomaTween {
    from: egui::Vec2,
    to: egui::Vec2,
    scale: f32,
    viewport: egui::Vec2,
    start: Option<f64>,
}

/// コマモードの、超過分の自動縮小のしきい値（割合。チェックがOFFの軸は None）。
fn koma_shrink_thresholds(cfg: &crate::magnifier::MagnifierConfig) -> (Option<f32>, Option<f32>) {
    let threshold = |on: bool, pct: u32| on.then_some(pct as f32 / 100.0);
    (
        threshold(cfg.koma_shrink_x(), cfg.koma_shrink_x_pct()),
        threshold(cfg.koma_shrink_y(), cfg.koma_shrink_y_pct()),
    )
}

/// ユーザーの倍率 `raw`（基準倍率から決めた、または拡縮で選んだ倍率）に、超過分の自動縮小の査定をかけた倍率。
/// 査定の契機は、ページを開く・窓寸法の変更・拡縮。縮小後は範囲（最小倍率）へ丸める。
/// `zoomed_from` は拡縮操作の直前の倍率で、拡大方向（`raw` がそれより大きい）で、縮小すると
/// 拡大を打ち消してしまう（操作前以下に戻る）場合は縮小しない（拡大が進まなくなるのを避ける）。
fn koma_assessed_scale(
    cfg: &crate::magnifier::MagnifierConfig,
    raw: f32,
    zoomed_from: Option<f32>,
    img: egui::Vec2,
    viewport: egui::Vec2,
    range: (f32, f32),
) -> f32 {
    let (x, y) = koma_shrink_thresholds(cfg);
    let plan = crate::koma::plan_auto_shrink(raw, img, viewport, x, y);
    if !plan.applies() {
        return raw;
    }
    let shrunk = plan.scale.clamp(range.0, range.1);
    match zoomed_from {
        // 浮動小数の丸め誤差で「操作前ちょうどに戻る」判定が外れないよう、相対の余裕を持たせる。
        Some(before) if raw > before && shrunk <= before * (1.0 + 1e-4) => raw,
        _ => shrunk,
    }
}

pub struct ViewerState {
    archive_path: PathBuf,
    entries: Vec<ViewerEntry>,
    /// 見開き基点ページ（常に偶数。単ページ時はそのままページ番号）
    spread_base: i32,
    /// オフセット状態。spread_lo() = spread_base + offset.value()
    offset: SpreadOffset,
    /// 見開きオフセット循環ボタン（ツールパレット）用: 次に0から動くなら-方向か
    spread_offset_cycle_negative_next: bool,
    textures: HashMap<usize, egui::TextureHandle>,
    /// 各GPUテクスチャがどのデコード世代から作られたか。
    texture_generations: HashMap<usize, u64>,
    open: bool,
    page_mode: PageMode,
    scroll_acc: f32,
    /// アニメーション検出用: 前フレームの spread_lo()
    prev_spread_lo: i32,
    /// アニメーション開始時点の旧 spread_lo（退場側テクスチャ取得用）
    anim_from_lo: i32,
    /// +1=新ページが右からIN（左綴じ前進）、-1=左からIN（右綴じ前進）
    anim_dir: i32,
    /// アニメーション進捗 0.0=開始 1.0=完了
    anim_progress: f32,
    anim_active: bool,
    /// ウィンドウ位置・サイズスロット（F5〜F8 で適用、ボタンで保存）
    slots: [Option<WindowSlot>; 4],
    /// conf 由来の既定スロット index（0..3）。None = デフォルト無し
    default_slot: Option<usize>,
    /// 既定スロットの初回フレーム適用を一度だけ行うためのフラグ
    default_slot_applied: bool,
    /// ツールパレットのスロット循環ボタン用: 直前に適用したスロット番号（0..3）。None = 未定義
    palette_slot_cycle_index: Option<usize>,
    /// 「ウィンドウ位置」メニューで記録済みスロットへの上書き確認待ちの番号（0..3）
    window_pos_overwrite_pending: Option<usize>,
    /// 「開いたとき自動展開」チェックの変更を app 側へ渡すための待ち（外側 Some = 変更あり）
    pending_default_slot_change: Option<Option<usize>>,
    /// 「次回起動時の XWayland / Wayland」チェックの変更を app 側へ渡すための待ち
    pending_launch_x11_change: Option<bool>,
    /// 自動テスト用の制御口から届いたスロット操作コマンド（test-control feature のみ）
    #[cfg(feature = "test-control")]
    test_cmds: std::collections::VecDeque<crate::test_control::Cmd>,
    /// スロット保存後に app 側へ永続化を要求するフラグ
    /// 前フレームの outer_rect 左上座標（保存用、1フレーム遅れ許容）
    outer_pos: Option<egui::Pos2>,
    /// 左エントリリストパネルの表示状態（マウスホバーで on/off）
    entry_list_visible: bool,
    /// 左右端ページ送りマーカーのホバー状態: (左端か, ホバー開始時刻)。
    /// フェードインのアルファ計算に使う。ゾーン外に出る/送り不可になると None に戻る。
    edge_turn_hover: Option<(bool, f64)>,
    /// 左エントリリストを最後に現在地へスクロールした spread_lo。
    /// 非表示中は更新せず、再表示時またはページ変更時だけ現在行を中央へ寄せる。
    entry_list_scrolled_lo: Option<i32>,
    /// 直近フレームで出ていたエントリリスト本体の矩形（出ていなければ None）。
    /// リスト上のホイールをページ送りへ渡さない（リストのスクロール専用にする）判定に使う。
    entry_list_rect: Option<egui::Rect>,
    /// このフレームでエントリリストが開いたばかりか（表示開始の初期位置は即時、以降のページ変更は滑らかに追従）。
    entry_list_just_opened: bool,
    /// リスト上で押したマウスボタンを押しっぱなしか（スワイプ中にポインターがリスト外へ出ても隠さないため）。
    entry_list_press_in: bool,
    /// フルスクリーン時ソートバーの表示状態（上端ホバーで on/off）
    fs_sort_bar_visible: bool,
    /// 仮想タイトル帯を隠す時刻（`FrameInput::time` 基準）。None = まだ初回フレームを迎えていない。
    title_band_hide_at: Option<f64>,
    /// 自動ハイド時のオーバーレイ・メニューバーの表示状態と、引っ込める時刻・直近の高さ。
    menubar_visible: bool,
    menubar_hide_at: Option<f64>,
    menubar_overlay_h: f32,
    /// フルスクリーン時ソートバー右端のクローズボタンが押された（process_misc_input で消費）
    fs_close_clicked: bool,
    sort_key: ViewerSortKey,
    sort_ascending: bool,
    /// アニメーションページの再生状態（original_index → AnimState）
    anim_states: HashMap<usize, AnimState>,
    /// true のとき生画像ファイルを直接表示中（見開きモード封印）
    is_raw_file: bool,
    /// true のとき「フォルダ本アクセス」による仮想アーカイブ表示中。
    /// 各種保存系メニュー（見開き/ソート/しおり/サムネ登録/お気に入り/評価）を無効化する。
    is_virtual_book: bool,
    /// Shift+スクロールの蓄積値（ファイル間ナビゲーション用）
    shift_scroll_acc: f32,
    /// トーストメッセージ: (テキスト, 消去予定のegui時刻) None=非表示
    toast: Option<(String, Option<f64>)>,
    /// 評価オーバーレイに出す半星値 0=未評価 / 1..=10。open_viewerがDB保存値で初期化し、
    /// ★クリックで即更新する（DBへの書込みは pending_rating_action 経由でapp側が行う）。
    rating_half: u8,
    /// app側へ渡す評価の保存要求（1フレームに最後の操作だけ保持）
    pending_rating_action: Option<crate::controller::RatingSaveAction>,
    /// 評価オーバーレイをXで閉じた（このビューアを開いている間は再表示しない）
    rating_overlay_dismissed: bool,
    /// フェーズ6: 直近フレームで観測したウィンドウ描画領域サイズ（物理px）。
    /// リサイズ再デコードのターゲットサイズ算出に使う。
    content_px: (u32, u32),
    /// アーカイブ内サムネイルバー用テクスチャ(original_index → texture)。
    /// メインの textures とは別解像度で保持するため独立させる。
    thumb_textures: HashMap<usize, egui::TextureHandle>,
    /// サムネイル読み込み要求済み・未完了の original_index 集合（重複要求防止）。
    thumb_pending: HashSet<usize>,
    /// サムネイル生成に失敗した original_index 集合。失敗を記録しないと
    /// thumbbar_missing_indices が毎フレーム同じエントリを再要求し、
    /// デコードワーカーが失敗デコードを永久に繰り返す（破損画像等への保険）。
    thumb_failed: HashSet<usize>,
    /// 読み込みに失敗した表示中のページ（original_index）。描画の直前に、持ち主が `set_failed_pages` で毎フレーム入れる。
    failed_pages: Vec<usize>,
    /// サムネイルバー自動非表示用: ポインターが最後にバー上にあった（または表示を強制した）時刻。バーを出てからの待機時間の起点。
    thumbbar_last_activity: Instant,
    /// サムネイルバーを最後にセンタリングした spread_lo。ページが実際に変わった
    /// フレームでだけ scroll_to_rect を呼ぶための重複防止フラグ（毎フレーム呼ぶと
    /// クリップ矩形サイズが不安定な瞬間に delta が収束せず request_repaint が
    /// 連打され続ける恐れがあるため）。
    thumbbar_scrolled_lo: Option<i32>,
    /// 見開き原寸表示で最後にスクロール位置を初期化した spread_lo。
    /// 見開きが実際に切り替わった最初のフレームでだけ scroll_offset を
    /// 明示セットするための重複防止フラグ（毎フレームセットすると
    /// ユーザーのドラッグ/ホイール操作を毎回上書きしてしまう）。
    spread_actual_scrolled_lo: Option<i32>,
    /// フェーズ2: 直近フレームで実描画したサムネイルバーの可視インデックス範囲
    /// (原始インデックス、両端含む)。enqueue の優先範囲としても使う。
    /// None の間は仮想化描画がまだ一度も走っていない（起動直後の1フレーム分）。
    thumbbar_visible_range: Option<(i32, i32)>,
    /// 保存済み見開き状態のキャッシュ（app側がopen_viewer時にセット/操作後に更新）
    saved_spread: Option<(PageMode, i32)>,
    /// 保存済みソート条件のキャッシュ。None は保存OFFを表す。
    saved_sort: Option<(ViewerSortKey, bool)>,
    /// 保存メニューでのユーザー操作要求（1フレームで消費してViewerOutputへ渡す）
    pending_spread_action: Option<crate::controller::SpreadSaveAction>,
    /// ソート保存メニューでのユーザー操作要求（1フレームで消費）
    pending_sort_action: Option<crate::controller::SortSaveAction>,
    /// しおり保存の有効/無効状態のキャッシュ（app側がopen_viewer時にセット/操作後に更新）
    saved_bookmark_enabled: bool,
    /// しおり保存メニューでのユーザー操作要求（1フレームで消費）
    pending_bookmark_action: Option<crate::controller::BookmarkSaveAction>,
    /// 最後に右クリック座標から解決した実ページ(entry_name, display_name)。
    thumbnail_context_entry: Option<(String, String)>,
    /// DBから復元した登録サムネイル。Noneはデフォルト。
    saved_thumbnail_selection: Option<crate::spread_state::ThumbnailSelection>,
    pending_thumbnail_action: Option<crate::controller::ThumbnailSaveAction>,
    /// 右クリックメニュー「お気に入りに追加」が押されたか（1フレームで消費）
    pending_favorite_add: bool,
    /// 右クリックメニュー「ファイル詳細」が押されたか（1フレームで消費）
    pending_open_file_detail: bool,
    /// 右クリックメニュー「スライドショー」チェックボックスが操作されたか（1フレームで消費）
    pending_slideshow_toggle: bool,
    /// 右クリックメニュー「ブルーライトカット」チェックボックス表示用。show()冒頭でcfgから
    /// 同期する（真の状態はViewerConfig.image_filter.color_filter_modeが持つ）。
    blc_active: bool,
    /// 右クリックメニュー「ブルーライトカット」チェックボックスが操作されたか（1フレームで消費）
    pending_blc_toggle: bool,
    /// ファイル詳細ダイアログの状態。Some の間、draw_file_detail_dialogが表示する
    file_detail_dialog: Option<FileDetailDialogState>,
    /// OCR/翻訳子ウィンドウが現在開いているか。show()呼び出し時に外部(NekoviewApp)から
    /// 渡され、ツールバーのトグルボタン表示にのみ使う（真の状態はapp側が持つ）。
    translate_window_open: bool,
    /// ツールバーの翻訳トグルボタンを押せる状態か（疎通確認済み・翻訳モデル選択済み等）。
    translate_toggle_enabled: bool,
    /// ツールバーの翻訳トグルボタンが押されたか（1フレームで消費してViewerOutputへ渡す）
    pending_toggle_translate_window: bool,
    /// TODO項目B: 現在ページの手動回転状態。rotation_carry_over が true の間は
    /// この値ではなく ViewerConfig::rotation_session_angle を使う（呼び出し側判断）。
    rotation: RotationState,
    /// ページ送りの待ち時間の計測（perf ログ専用。挙動には影響しない）。
    flip_tracker: crate::flip_wait::FlipTracker,
    /// TODO項目D相当のダミーフラグ。D本体（設定UI・永続化）は未実装のため常時true固定
    /// （EXIF自動回転は既にデコード時にピクセルへ焼き込み済みのため、Bの範囲では
    /// このフラグを実際の分岐には使わない）。
    #[allow(dead_code)]
    exif_enabled: bool,
    /// スライドショー実行中か（非永続・実行時のみ）。
    slideshow_active: bool,
    /// 次に自動ページ送りするまでの基準時刻。start_slideshow/手動リセット/tick成功のたびに更新。
    slideshow_last_advance: Instant,
    /// tick_slideshow がページを送った直後だけ true。update_animation の変化検知で
    /// 「今回のページ変化はスライドショー自身によるものか」を判定するためのワンショットフラグ。
    slideshow_auto_advance_pending: bool,
    /// ビューアー内ツールパレット（オーバーレイ）の実行時状態。座標・LOCK・透過度・
    /// 可視性・マス内容。cfg.tool_paletteとの同期はpoll_tool_palette_debounce参照。
    tool_palette: crate::tool_palette::PaletteState,
    /// 展開中のDialog型マスのindex。Noneなら閉じている。同じマスを再クリックするか
    /// 展開領域外をクリックすると閉じる（1個の状態のみ保持＝同時に開けるのは1マス分）。
    tool_palette_open_dialog: Option<usize>,
    /// マスの右クリックメニュー「キー割当」が押されたマスのindex。フレーム末尾でダイアログを開く。
    tool_palette_key_assign_request: Option<usize>,
    /// 表示中のキー割当ダイアログ。開いている間はビューアーのキー・ホイール・クリック操作を止める。
    tool_palette_key_assign: Option<crate::tool_palette::KeyAssignDialog>,
    /// 起動後の初回フレームで cfg.tool_palette から self.tool_palette を読み込んだか。
    tool_palette_initialized: bool,
    /// self.tool_palette が最後に変化した時刻。PERSIST_DEBOUNCE_MS 経過したら
    /// cfg.tool_palette へ確定反映し、ViewerOutput経由でapp側にpersist_state()を促す。
    tool_palette_last_changed: Option<Instant>,
    /// 自動ハイドが確定する時刻（ポインタがパレット外へ出た時刻＋猶予）。
    /// Noneはポインタがパレット内／ロック中／ダイアログ展開中でタイマー無効。
    tool_palette_auto_hide_at: Option<f64>,
    /// true = 自動ハイドにより現在無描画状態。ポインタがパレット矩形に戻ると解除される。
    tool_palette_auto_hidden: bool,
    /// true = マス右クリックメニューのいずれかが展開中（前フレーム時点）。
    /// 展開中はポインタがパレット矩形の外に出ても自動ハイドタイマーを止め、
    /// かつパレット外でのクリック（メニューを閉じるためのクリック）を
    /// ページ送り／画像クリック／サムネ選択メニュー起動へ伝播させないためのガードに使う。
    tool_palette_menu_open: bool,
    /// 虫眼鏡モード（ホイール拡縮）の表示状態。モードOFF・非対応の表示（見開き・回転）・
    /// テクスチャ未取得の間は None。
    magnifier_view: Option<crate::magnifier::MagnifierView>,
    /// `magnifier_view` を作った対象ページ。ページが変わったらフィット表示から作り直す。
    magnifier_key: Option<crate::magnifier::MagnifierKey>,
    /// フィット表示のまま（窓サイズ変更にフィット倍率で追従する）か。
    magnifier_at_fit: bool,
    /// いま虫眼鏡が使っているフィット基準軸（コマモード中は contain）。バー側の停止点・目盛りが参照する。
    magnifier_fit_mode: crate::magnifier::FitMode,
    /// `cfg.fit_mode` を最後に整合させた書庫。書庫が変わったら contain へ戻す。
    fit_mode_archive: Option<PathBuf>,
    /// このフレームで ScrollArea へ scroll_offset を押し込む必要があるか（拡縮・作り直し・追従した）。
    magnifier_offset_dirty: bool,
    /// `magnifier_view` に反映済みのテクスチャ寸法。原寸デコードへの差し替えで寸法が変わったとき、
    /// 画面上の見た目の大きさを保つよう倍率を換算するために使う。
    magnifier_ref_len: f32,
    /// スライダーバーを最後に操作・ホバーした時刻（自動ハイドの起点）。None = 作り直し直後で、
    /// 次の描画でその時刻を起点にする（モードON直後・ページ送り直後は必ず見える）。
    magnifier_bar_active_at: Option<f64>,
    /// ノッチ倍率／目盛りの詳細・簡易、またはサムネバー配置（パレットの切替ボタン）を変えた。
    /// 次の `ViewerOutput` で保存を促して下ろす（`magnifier_settings_changed` 経由で永続化）。
    magnifier_settings_dirty: bool,
    /// 前フレームまでにコマモードがONだったか（ONの立ち上がり検出用。基準倍率の取り込みに使う）。
    koma_was_on: bool,
    /// 直近のフレームの虫眼鏡の幾何（コンテンツの原寸外接サイズ, ビューポート寸法）。
    /// コマ送りは描画の後段（process_navigation・パレット）で行うので、格子を組むためにここへ残す。
    koma_geom: Option<(egui::Vec2, egui::Vec2)>,
    /// コマ送り/戻しでページを跨いだ直後の到着位置。true=最終コマ（戻り）、false=先頭コマ（進み）。
    /// 次に虫眼鏡ビューを作り直すときに一度だけ使う。
    koma_arrive_last: bool,
    /// コマ送りで状態を動かした（次フレームの描画で反映させるため、再描画を要求する）。
    koma_moved: bool,
    /// 進行中のコマ移動アニメーション。完了までコマ送り・手動の拡縮/ドラッグは受け付けない。
    koma_tween: Option<KomaTween>,
    /// ページ送りで引き継ぐ倍率（フィット相対 = 倍率 ÷ フィット倍率）。次ページのテクスチャが届くまで
    /// 虫眼鏡が一時的に非アクティブになっても失われないよう、`magnifier_view` とは別に持つ。
    /// モードOFFで破棄する。
    magnifier_carry_rel: Option<f32>,
    /// 虫眼鏡カーソルの画像キャッシュ（一辺のpxごと）。egui-winit は Arc のポインタで
    /// 同一画像を判定して再アップロードを避けるので、毎フレーム作り直さない。
    magnifier_cursor: Option<(u32, egui::CustomCursorImage)>,
    /// GPUテクスチャの1辺上限（毎フレーム ctx から取り込む）。デコード目標のクランプに使う。
    max_texture_side: usize,
    /// ツールパレットのファイル送りボタンから要求されたナビゲーション。
    /// draw_central_panel（パレット実行）は process_navigation より先に走るため、
    /// 一旦ここへ保持し process_navigation の戻り値へ合流させる。
    palette_nav_request: Option<ViewerNav>,
    /// サムネバー／左エントリリストのクリックで要求された、任意ページ（実ページ番号 0始まり）へのジャンプ。
    /// 描画側（draw_thumbbar_contents / draw_entry_list）は process_navigation より先に走るため、
    /// 一旦ここへ保持し process_navigation 内で `jump_to_page` に渡す。
    jump_page_request: Option<i32>,
    /// サムネバーをオーバーレイ表示するとき、パレットが実際に描かれている矩形（なければ None）。
    /// オーバーレイはパレットより後に登録されるため、重なり部分ではパレットを最上位として扱い、
    /// サムネバー側のクリック・ドラッグ・ホイールを受け付けないために使う。
    thumbbar_palette_block: Option<egui::Rect>,
    /// サムネバーが今出ているか（ポインター侵入で出て、バーを出てから待機時間後に消える）。
    thumbbar_visible: bool,
    /// 直近フレームで出ていたサムネバーの矩形（出ていなければ None）。エントリリストなど、
    /// サムネバーより先に処理される側が「バー上では開かない」を判定するのに使う。
    thumbbar_shown_rect: Option<egui::Rect>,
    /// バー上で押したマウスボタンを押しっぱなしか（スワイプ中にポインターがバー外へ出ても消さないため）。
    thumbbar_press_in_bar: bool,
    /// 上配置のサムネバーが優先する矩形（出ていればバー、隠れていれば発火域）。この上ではメニューバー・
    /// ファイル名バーを新規に出さない。前フレームの値を使う（メニュー側の判定がバー判定より先に走るため）。
    thumbbar_menu_guard: Option<egui::Rect>,
    /// 直近フレームでファイル名バー（仮想タイトル帯）が出ていたか。上配置のバーの押し下げ量に使う。
    title_band_shown: bool,
}

/// 横に並ぶページの数。
fn spots_per_row(mode: PageMode) -> f32 {
    if mode == PageMode::Single { 1.0 } else { 2.0 }
}

impl ViewerState {
    // ── 読み取り専用アクセサ ─────────────────────────────────────────────────
    pub fn archive_path(&self) -> &PathBuf { &self.archive_path }
    pub fn entries(&self) -> &[ViewerEntry] { &self.entries }
    pub fn is_raw_file(&self) -> bool { self.is_raw_file }
    pub fn is_virtual_book(&self) -> bool { self.is_virtual_book }

    /// 表示中のページのうち、読み込みに失敗したものを渡す（空白のままにせず、その旨を出すため）。
    pub fn set_failed_pages(&mut self, pages: Vec<usize>) {
        self.failed_pages = pages;
    }

    /// 読み込みに失敗したページの場所に、その旨を重ねて描く。見開きは失敗した側だけ。
    /// 以前の画像がまだ出ているページ（作り直しだけが失敗した）には出さない。
    /// `rating_band` は最終ページの評価の帯（出ていれば）。中央で重なるので、その上に出す。
    fn paint_failed_pages(&self, painter: &egui::Painter, frame: &RenderFrame, area: egui::Rect, rating_band: Option<egui::Rect>) {
        let failed = |tex: &Option<egui::TextureHandle>, i: i32| {
            tex.is_none()
                && usize::try_from(i).ok().and_then(|i| self.entries.get(i)).is_some_and(|e| self.failed_pages.contains(&e.original_index))
        };
        let (lo, hi) = (failed(&frame.tex_lo, frame.current_lo), failed(&frame.tex_hi, frame.current_lo + 1));
        let y = rating_band.map_or(area.center().y, |band| band.top() - 40.0);
        let spots: Vec<egui::Pos2> = match frame.page_mode {
            PageMode::Single => lo.then(|| egui::pos2(area.center().x, y)).into_iter().collect(),
            PageMode::SpreadLeft | PageMode::SpreadRight => {
                let (left, right) = if frame.page_mode == PageMode::SpreadLeft { (lo, hi) } else { (hi, lo) };
                // 回転・拡大・原寸では置き場所が変わるので、画面の左右の半分の中央にする（おおよその位置でよい）。
                let (tex_l, tex_r) = if frame.page_mode == PageMode::SpreadLeft { (&frame.tex_lo, &frame.tex_hi) } else { (&frame.tex_hi, &frame.tex_lo) };
                let (xl, xr) = if frame.rotation_angle == 0 && !frame.magnifier && !frame.zoom_actual {
                    let (l, r) = Self::spread_rects(area.size(), area.min, tex_l, tex_r, frame.monitor);
                    (l.center().x, r.center().x)
                } else {
                    (area.left() + area.width() * 0.25, area.left() + area.width() * 0.75)
                };
                [(left, egui::pos2(xl, y)), (right, egui::pos2(xr, y))].into_iter().filter(|(f, _)| *f).map(|(_, p)| p).collect()
            }
        };
        for center in spots {
            let galley = painter.layout(
                i18n::t().viewer_page_failed().to_owned(),
                egui::FontId::proportional(16.0),
                egui::Color32::from_gray(210),
                (area.width() / spots_per_row(frame.page_mode) - 32.0).max(60.0),
            );
            // 回転・拡大中の見開きでは隣のページに重なることがあるので、下地を敷いて読めるようにする。
            let rect = egui::Rect::from_center_size(center, galley.size());
            painter.rect_filled(rect.expand2(egui::vec2(12.0, 8.0)), 4.0, egui::Color32::from_black_alpha(170));
            painter.galley(rect.min, galley, egui::Color32::from_gray(210));
        }
    }

    /// フェーズ6: 現在表示中のページ(見開き時は2枚)の original_index を返す。
    pub fn visible_original_indices(&self) -> Vec<usize> {
        let lo = self.spread_lo();
        let total = self.entries.len() as i32;
        let hi = if self.page_mode == PageMode::Single { lo } else { lo + 1 };
        (lo..=hi)
            .filter(|&i| i >= 0 && i < total)
            .map(|i| self.entries[i as usize].original_index)
            .collect()
    }

    /// サムネイルバー用: 現在ページ近傍でまだテクスチャが無く、要求も出していない
    /// original_index 一覧。開いた直後や大きくジャンプした直後に全ページ分を一括で
    /// キューへ積まないよう、直近フレームで実描画した可視範囲(`thumbbar_visible_range`)
    /// に絞る。まだ一度も描画されていない最初のフレームは `THUMBBAR_ENQUEUE_WINDOW`
    /// を暫定の窓として使う。
    pub fn thumbbar_missing_indices(&self) -> Vec<usize> {
        let lo = self.spread_lo();
        let total = self.entries.len() as i32;
        let (win_lo, win_hi) = self.thumbbar_visible_range.unwrap_or((
            lo - THUMBBAR_ENQUEUE_WINDOW,
            lo + THUMBBAR_ENQUEUE_WINDOW,
        ));
        let win_lo = win_lo.max(0);
        let win_hi = win_hi.min(total - 1);
        if win_lo > win_hi {
            return Vec::new();
        }
        (win_lo..=win_hi)
            .map(|i| self.entries[i as usize].original_index)
            .filter(|i| {
                !self.thumb_textures.contains_key(i)
                    && !self.thumb_pending.contains(i)
                    && !self.thumb_failed.contains(i)
            })
            .collect()
    }

    /// サムネイルバー用: 指定 original_index に対応する entry_name を引く（要求作成用）。
    pub fn entry_name_for(&self, original_index: usize) -> Option<&str> {
        self.entries.iter()
            .find(|e| e.original_index == original_index)
            .map(|e| e.entry_name.as_str())
    }

    /// サムネイルバー用: 要求送信済みとしてマークする（重複送信防止）。
    pub fn mark_thumb_pending(&mut self, original_index: usize) {
        self.thumb_pending.insert(original_index);
    }

    /// サムネイルバー用: ワーカーからの結果を反映する。デコード失敗時(None)は
    /// 失敗として記録し、以降は再要求しない（グレーカードのまま表示を継続する）。
    pub fn set_thumb_result(&mut self, ctx: &egui::Context, original_index: usize, rgba: Option<image::RgbaImage>) {
        self.thumb_pending.remove(&original_index);
        if rgba.is_none() {
            self.thumb_failed.insert(original_index);
        }
        if let Some(img) = rgba {
            let color_image = egui::ColorImage::from_rgba_unmultiplied(
                [img.width() as usize, img.height() as usize],
                img.as_raw(),
            );
            let tex = ctx.load_texture(
                format!("thumb_{original_index}"),
                color_image,
                egui::TextureOptions::LINEAR,
            );
            self.thumb_textures.insert(original_index, tex);
        }
    }

    /// サムネイルバー描画用: original_index に対応するテクスチャ（未取得なら None）。
    pub fn thumb_texture(&self, original_index: usize) -> Option<&egui::TextureHandle> {
        self.thumb_textures.get(&original_index)
    }

    /// フェーズ6: リサイズ/zoom_actual切替後の再デコード先ターゲットサイズ。
    /// zoom_actual時は `max_decode_edge`（見開き中はその2倍）を長辺上限にする、
    /// それ以外は直近の描画領域サイズ(物理px)を上限にする。
    /// （旧実装は zoom_actual 時に None=無制限を返しており、"原寸時に許容する最大長辺幅"
    /// 設定が「ウィンドウ追従」ON時には効かないままになる抜け穴があったため統一した）
    pub fn current_decode_target(&self, zoom_actual: bool, max_decode_edge: u32, magnifier_on: bool, fit_mode: crate::magnifier::FitMode) -> Option<(u32, u32)> {
        if zoom_actual {
            let edge = self.actual_decode_edge(max_decode_edge);
            Some((edge, edge))
        } else if magnifier_on {
            // 虫眼鏡: 単ページ・見開きとも、見開きの2倍は掛けず、1ページを max_decode_edge までデコードする。
            Some(magnifier_decode_target(max_decode_edge, self.max_texture_side, fit_mode))
        } else {
            let (w, h) = self.content_px;
            Some((clamp_decode_edge(w, self.max_texture_side), clamp_decode_edge(h, self.max_texture_side)))
        }
    }

    /// 基準解像度が「原寸」のときの常時デコード目標（ガードレール）。通常は1辺 `actual_decode_edge` の正方形で、
    /// 虫眼鏡の幅/高さフィット中は溢れる軸をテクスチャ上限まで広げる（縦長・横長がぼやけないように）。
    pub fn guardrail_decode_target(&self, max_decode_edge: u32, fit_mode: crate::magnifier::FitMode) -> (u32, u32) {
        magnifier_decode_target(self.actual_decode_edge(max_decode_edge), self.max_texture_side, fit_mode)
    }

    /// GPU テクスチャの1辺の上限（P8: これを超える元画像は縮小をスキップしない）。
    pub fn max_texture_side(&self) -> usize { self.max_texture_side }

    /// 「原寸」のデコード長辺上限。見開き中は2倍にし、GPUテクスチャの1辺上限で頭打ちにする。
    pub fn actual_decode_edge(&self, max_decode_edge: u32) -> u32 {
        let edge = if self.page_mode != PageMode::Single {
            max_decode_edge.saturating_mul(2)
        } else {
            max_decode_edge
        };
        clamp_decode_edge(edge, self.max_texture_side)
    }

    /// 世代非依存アニメのリサイズ切替で保持すべき、現在表示中のフレーム番号。
    pub(crate) fn animation_frame_index(&self, original_index: usize) -> usize {
        self.anim_states
            .get(&original_index)
            .map_or(0, |state| state.frame_index)
    }

    /// フェーズ6: 再デコード発火時に、指定ページのテクスチャ・アニメ再生状態を破棄する。
    /// 次の update_textures() で PageCache から作り直させる（アニメはフレーム0から再生し直す）。
    /// 項目(D): Exif Orientation ON/OFF切替時に、開いているアーカイブの全ページのテクスチャ・
    /// アニメ再生状態を破棄する。`invalidate_pages`(可視ページのみ)と違い、先読みウィンドウ内
    /// (update_textures の表示ウィンドウ)で既にテクスチャを持つ裏ページも古いOrientationの
    /// まま残ってしまうため、開いているアーカイブ全体を対象にする。
    pub fn invalidate_all_pages(&mut self) {
        self.textures.clear();
        self.texture_generations.clear();
        self.anim_states.clear();
    }

    /// 画像処理フィルター変更時の再デコード用。`anim_states`に登録済み（＝アニメーションとして
    /// 再生中）のページは textures/texture_generations も保持し、静止画ページのぶんだけを
    /// 無効化する。`anim_states`自体は一切クリアしない（クリアするとframe_indexが失われ、
    /// 再生位置が先頭へ戻ってしまうため）。見開きで片方が静止画・片方がアニメの場合でも、
    /// 静止画側だけが対象になる。
    pub fn invalidate_static_pages(&mut self) {
        let animated_pages = &self.anim_states;
        self.textures.retain(|orig_i, _| animated_pages.contains_key(orig_i));
        self.texture_generations.retain(|orig_i, _| animated_pages.contains_key(orig_i));
    }

    pub fn new(archive_path: PathBuf, slots: [Option<WindowSlot>; 4], default_slot: Option<usize>) -> Option<Self> {
        let image_entries = archive::list_images(&archive_path);
        if image_entries.is_empty() {
            return None;
        }
        let is_virtual_book = archive_path.is_dir();
        Some(Self::from_image_entries(archive_path, image_entries, slots, default_slot, is_virtual_book))
    }

    /// 一覧取得済みの`ImageEntry`から構築する。非同期（進捗通知つき）で
    /// `archive::list_images_with_progress`を実行した結果を渡すための経路。
    /// 呼び出し側は事前に`image_entries`が空でないことを確認しておくこと。
    pub fn from_image_entries(
        archive_path: PathBuf,
        image_entries: Vec<archive::ImageEntry>,
        slots: [Option<WindowSlot>; 4],
        default_slot: Option<usize>,
        is_virtual_book: bool,
    ) -> Self {
        let entries: Vec<ViewerEntry> = image_entries
            .into_iter()
            .enumerate()
            .map(|(i, e)| ViewerEntry {
                entry_name: e.entry_name,
                display_name: e.display_name,
                date_key: e.date_key,
                original_index: i,
                stored_index: e.stored_index,
            })
            .collect();
        Self {
            archive_path,
            entries,
            spread_base: 0,
            offset: SpreadOffset::new(),
            spread_offset_cycle_negative_next: true,
            textures: HashMap::new(),
            texture_generations: HashMap::new(),
            open: true,
            page_mode: PageMode::Single,
            scroll_acc: 0.0,
            prev_spread_lo: 0,
            anim_from_lo: 0,
            anim_dir: 1,
            anim_progress: 1.0,
            anim_active: false,
            slots,
            default_slot,
            default_slot_applied: false,
            palette_slot_cycle_index: None,
            window_pos_overwrite_pending: None,
            pending_default_slot_change: None,
            pending_launch_x11_change: None,
            #[cfg(feature = "test-control")]
            test_cmds: std::collections::VecDeque::new(),
            outer_pos: None,
            entry_list_visible: false,
            edge_turn_hover: None,
            entry_list_scrolled_lo: None,
            entry_list_rect: None,
            entry_list_just_opened: false,
            entry_list_press_in: false,
            fs_sort_bar_visible: false,
            title_band_hide_at: None,
            menubar_visible: false,
            menubar_hide_at: None,
            menubar_overlay_h: 0.0,
            fs_close_clicked: false,
            sort_key: ViewerSortKey::Name,
            sort_ascending: true,
            anim_states: HashMap::new(),
            is_raw_file: false,
            is_virtual_book,
            shift_scroll_acc: 0.0,
            toast: None,
            rating_half: 0,
            pending_rating_action: None,
            rating_overlay_dismissed: false,
            content_px: CONTENT_PX_PLACEHOLDER,
            thumb_textures: HashMap::new(),
            thumb_pending: HashSet::new(),
            thumb_failed: HashSet::new(),
            failed_pages: Vec::new(),
            thumbbar_last_activity: Instant::now(),
            thumbbar_scrolled_lo: None,
            spread_actual_scrolled_lo: None,
            thumbbar_visible_range: None,
            saved_spread: None,
            saved_sort: None,
            pending_spread_action: None,
            pending_sort_action: None,
            saved_bookmark_enabled: false,
            pending_bookmark_action: None,
            thumbnail_context_entry: None,
            saved_thumbnail_selection: None,
            pending_thumbnail_action: None,
            pending_favorite_add: false,
            pending_open_file_detail: false,
            pending_slideshow_toggle: false,
            blc_active: false,
            pending_blc_toggle: false,
            file_detail_dialog: None,
            translate_window_open: false,
            translate_toggle_enabled: false,
            pending_toggle_translate_window: false,
            rotation: RotationState::new(),
            flip_tracker: Default::default(),
            exif_enabled: true,
            slideshow_active: false,
            slideshow_last_advance: Instant::now(),
            slideshow_auto_advance_pending: false,
            tool_palette: crate::tool_palette::PaletteState::default(),
            tool_palette_open_dialog: None,
            tool_palette_key_assign_request: None,
            tool_palette_key_assign: None,
            tool_palette_initialized: false,
            tool_palette_last_changed: None,
            tool_palette_auto_hide_at: None,
            tool_palette_auto_hidden: false,
            tool_palette_menu_open: false,
            magnifier_view: None,
            magnifier_key: None,
            magnifier_at_fit: true,
            magnifier_fit_mode: crate::magnifier::FitMode::Contain,
            fit_mode_archive: None,
            magnifier_offset_dirty: false,
            magnifier_ref_len: 0.0,
            magnifier_bar_active_at: None,
            magnifier_settings_dirty: false,
            koma_was_on: false,
            koma_geom: None,
            koma_arrive_last: false,
            koma_moved: false,
            koma_tween: None,
            magnifier_carry_rel: None,
            magnifier_cursor: None,
            max_texture_side: MAX_TEXTURE_SIDE_FALLBACK,
            palette_nav_request: None,
            jump_page_request: None,
            thumbbar_palette_block: None,
            thumbbar_visible: false,
            thumbbar_shown_rect: None,
            thumbbar_press_in_bar: false,
            thumbbar_menu_guard: None,
            title_band_shown: false,
        }
    }

    /// 生画像ファイル（ZIP非対応・1ファイル固定）用コンストラクタ
    pub fn new_raw(path: PathBuf, slots: [Option<WindowSlot>; 4], default_slot: Option<usize>) -> Self {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("image")
            .to_string();
        let entries = vec![ViewerEntry {
            entry_name: String::new(),
            display_name: name,
            date_key: 0,
            original_index: 0,
            stored_index: 0,
        }];
        Self {
            archive_path: path,
            entries,
            spread_base: 0,
            offset: SpreadOffset::new(),
            spread_offset_cycle_negative_next: true,
            textures: HashMap::new(),
            texture_generations: HashMap::new(),
            open: true,
            page_mode: PageMode::Single,
            scroll_acc: 0.0,
            prev_spread_lo: 0,
            anim_from_lo: 0,
            anim_dir: 1,
            anim_progress: 1.0,
            anim_active: false,
            slots,
            default_slot,
            default_slot_applied: false,
            palette_slot_cycle_index: None,
            window_pos_overwrite_pending: None,
            pending_default_slot_change: None,
            pending_launch_x11_change: None,
            #[cfg(feature = "test-control")]
            test_cmds: std::collections::VecDeque::new(),
            outer_pos: None,
            entry_list_visible: false,
            edge_turn_hover: None,
            entry_list_scrolled_lo: None,
            entry_list_rect: None,
            entry_list_just_opened: false,
            entry_list_press_in: false,
            fs_sort_bar_visible: false,
            title_band_hide_at: None,
            menubar_visible: false,
            menubar_hide_at: None,
            menubar_overlay_h: 0.0,
            fs_close_clicked: false,
            sort_key: ViewerSortKey::Name,
            sort_ascending: true,
            anim_states: HashMap::new(),
            is_raw_file: true,
            is_virtual_book: false,
            shift_scroll_acc: 0.0,
            toast: None,
            rating_half: 0,
            pending_rating_action: None,
            rating_overlay_dismissed: false,
            content_px: CONTENT_PX_PLACEHOLDER,
            thumb_textures: HashMap::new(),
            thumb_pending: HashSet::new(),
            thumb_failed: HashSet::new(),
            failed_pages: Vec::new(),
            thumbbar_last_activity: Instant::now(),
            thumbbar_scrolled_lo: None,
            spread_actual_scrolled_lo: None,
            thumbbar_visible_range: None,
            saved_spread: None,
            saved_sort: None,
            pending_spread_action: None,
            pending_sort_action: None,
            saved_bookmark_enabled: false,
            pending_bookmark_action: None,
            thumbnail_context_entry: None,
            saved_thumbnail_selection: None,
            pending_thumbnail_action: None,
            pending_favorite_add: false,
            pending_open_file_detail: false,
            pending_slideshow_toggle: false,
            blc_active: false,
            pending_blc_toggle: false,
            file_detail_dialog: None,
            translate_window_open: false,
            translate_toggle_enabled: false,
            pending_toggle_translate_window: false,
            rotation: RotationState::new(),
            flip_tracker: Default::default(),
            exif_enabled: true,
            slideshow_active: false,
            slideshow_last_advance: Instant::now(),
            slideshow_auto_advance_pending: false,
            tool_palette: crate::tool_palette::PaletteState::default(),
            tool_palette_open_dialog: None,
            tool_palette_key_assign_request: None,
            tool_palette_key_assign: None,
            tool_palette_initialized: false,
            tool_palette_last_changed: None,
            tool_palette_auto_hide_at: None,
            tool_palette_auto_hidden: false,
            tool_palette_menu_open: false,
            magnifier_view: None,
            magnifier_key: None,
            magnifier_at_fit: true,
            magnifier_fit_mode: crate::magnifier::FitMode::Contain,
            fit_mode_archive: None,
            magnifier_offset_dirty: false,
            magnifier_ref_len: 0.0,
            magnifier_bar_active_at: None,
            magnifier_settings_dirty: false,
            koma_was_on: false,
            koma_geom: None,
            koma_arrive_last: false,
            koma_moved: false,
            koma_tween: None,
            magnifier_carry_rel: None,
            magnifier_cursor: None,
            max_texture_side: MAX_TEXTURE_SIDE_FALLBACK,
            palette_nav_request: None,
            jump_page_request: None,
            thumbbar_palette_block: None,
            thumbbar_visible: false,
            thumbbar_shown_rect: None,
            thumbbar_press_in_bar: false,
            thumbbar_menu_guard: None,
            title_band_shown: false,
        }
    }

    /// トーストメッセージをセット（3秒後に自動消去）
    pub fn set_toast(&mut self, msg: String) {
        self.toast = Some((msg, None));
    }

    /// 現在の表示基点インデックス（spread_base + offset）
    pub fn spread_lo(&self) -> i32 {
        self.spread_base + self.offset.value()
    }

    /// 現在表示中の先頭ページのentry_name（しおり保存用）。範囲外（先頭仮想ページ等）は None。
    pub fn current_bookmark_entry_name(&self) -> Option<&str> {
        let idx = self.spread_lo();
        if idx < 0 {
            return None;
        }
        self.entries.get(idx as usize).map(|e| e.entry_name.as_str())
    }

    /// しおり復帰：entry_nameが現在の一覧（ソート確定後）に見つかれば該当ページへ
    /// ジャンプしてtrueを返す。見つからなければ何もせずfalseを返す
    /// （呼び出し側でしおりデータ初期化＋失敗トーストへ）。
    pub fn restore_bookmark_position(&mut self, entry_name: &str) -> bool {
        let Some(idx) = self.entries.iter().position(|e| e.entry_name == entry_name) else {
            return false;
        };
        self.spread_base = idx as i32;
        self.offset.reset();
        self.anim_active = false;
        self.anim_progress = 1.0;
        self.prev_spread_lo = self.spread_base;
        self.rotation.reset();
        true
    }

    /// オフセットがずれているか（UI表示用）
    pub fn can_shift_forward(&self) -> bool {
        self.offset.can_advance()
            && self.spread_lo() + 1 <= self.entries.len() as i32 - 1
    }

    pub fn can_shift_backward(&self) -> bool {
        self.offset.can_retreat() && self.spread_lo() - 1 >= -1
    }

    pub fn shift_offset_forward(&mut self) {
        if self.can_shift_forward() {
            self.offset.advance();
        }
    }

    pub fn shift_offset_backward(&mut self) {
        if self.can_shift_backward() {
            self.offset.retreat();
        }
    }

    /// 現在のオフセット値をトースト表示する（値が変わったときに呼ぶ導線側の共通ヘルパー）。
    fn toast_spread_offset(&mut self) {
        let msg = match self.offset.value() {
            v if v < 0 => i18n::t().toast_spread_offset_minus_one(),
            0 => i18n::t().toast_spread_offset_zero(),
            _ => i18n::t().toast_spread_offset_plus_one(),
        };
        self.set_toast(msg.to_string());
    }

    /// shift_offset_forward に加えて、値が変化した場合のみトースト表示する。
    /// 既存メニューボタン（+1P）・キーボード（5キー）両方の導線から呼ぶ。
    pub fn shift_offset_forward_and_toast(&mut self) {
        let before = self.offset.value();
        self.shift_offset_forward();
        if self.offset.value() != before { self.toast_spread_offset(); }
    }

    /// shift_offset_backward に加えて、値が変化した場合のみトースト表示する。
    /// 既存メニューボタン（-1P）・キーボード（4キー）両方の導線から呼ぶ。
    pub fn shift_offset_backward_and_toast(&mut self) {
        let before = self.offset.value();
        self.shift_offset_backward();
        if self.offset.value() != before { self.toast_spread_offset(); }
    }

    /// ツールパレット循環ボタン用: -1→0→+1→0→-1…と往復する（+1から-1への直接ジャンプはしない）。
    /// 0にいるときにどちら方向へ動くかは spread_offset_cycle_negative_next で記憶し、
    /// 実際に動けた方向（境界でガードされ動けなかった場合は逆側を試す）に応じて次回の方向を更新する。
    pub fn cycle_spread_offset_and_toast(&mut self) {
        let before = self.offset.value();
        match before {
            0 => {
                if self.spread_offset_cycle_negative_next {
                    self.shift_offset_backward();
                    if self.offset.value() == before { self.shift_offset_forward(); }
                } else {
                    self.shift_offset_forward();
                    if self.offset.value() == before { self.shift_offset_backward(); }
                }
            }
            v if v > 0 => self.shift_offset_backward(),
            _ => self.shift_offset_forward(),
        }
        match self.offset.value() {
            v if v < 0 => self.spread_offset_cycle_negative_next = false,
            v if v > 0 => self.spread_offset_cycle_negative_next = true,
            _ => {}
        }
        if self.offset.value() != before { self.toast_spread_offset(); }
    }

    /// 次の見開き/ページへ進めるか（オフセットを保持したまま次のspread_baseが範囲内か）。
    /// 通常のキー/ホイール送りと左右端クリック送りの両方から共有される判定。
    fn can_advance_page(&self, step: i32, total: i32) -> bool {
        self.spread_base + step + self.offset.value() <= total - 1
    }

    /// 前の見開き/ページへ戻れるか
    fn can_retreat_page(&self, is_spread: bool, step: i32) -> bool {
        let min_lo = if is_spread { -1 } else { 0 };
        self.spread_base - step + self.offset.value() >= min_lo
    }

    /// 次の見開き/ページへ進む（不可能な場合は何もしない）
    fn advance_page(&mut self, step: i32, total: i32) {
        if self.can_advance_page(step, total) {
            self.spread_base += step;
        }
    }

    // ── スライドショー ───────────────────────────────────────────────────────
    // 右クリックメニュー・将来のビューアー直接操作ボタンなど複数経路から呼ばれる
    // ことを想定し、advance_spread_step と同様にコントローラ層を介さず ViewerState に
    // 直接 pub メソッドとして生やす（永続化を伴わないランタイム操作のため）。

    /// スライドショーが実行中か
    pub fn is_slideshow_active(&self) -> bool {
        self.slideshow_active
    }

    /// スライドショーを開始する（タイマーを今から起算）
    pub fn start_slideshow(&mut self) {
        self.slideshow_active = true;
        self.slideshow_last_advance = Instant::now();
    }

    /// スライドショーを停止する
    pub fn stop_slideshow(&mut self) {
        self.slideshow_active = false;
    }

    /// 実行中なら停止、停止中なら開始する
    pub fn toggle_slideshow(&mut self) {
        if self.slideshow_active {
            self.stop_slideshow();
        } else {
            self.start_slideshow();
        }
    }

    /// 毎フレーム呼ぶ。実行中かつ間隔が経過していたら1ページ分自動で送る。
    /// 送れない（終端到達）場合はスライドショーを自動停止する。
    /// 実際に送った場合は slideshow_auto_advance_pending を立て、次の
    /// update_animation でのページ変化検知が「手動操作」と誤認しないようにする。
    fn tick_slideshow(&mut self, ctx: &egui::Context, cfg: &ViewerConfig, total: usize) {
        if !self.slideshow_active {
            return;
        }
        let interval = Duration::from_millis(cfg.slideshow_interval_ms);
        let elapsed = self.slideshow_last_advance.elapsed();
        if elapsed < interval {
            ctx.request_repaint_after(interval - elapsed);
            return;
        }
        let is_spread = self.page_mode != PageMode::Single;
        let step = if is_spread { 2i32 } else { 1i32 };
        let total_i = total as i32;
        if self.can_advance_page(step, total_i) {
            self.advance_page(step, total_i);
            self.slideshow_auto_advance_pending = true;
            self.slideshow_last_advance = Instant::now();
            ctx.request_repaint();
        } else {
            // 終端到達: 自動停止
            self.slideshow_active = false;
        }
    }

    /// 手動でのページ変化を検知したときの処理（update_animation から呼ばれる）。
    /// 設定に応じてタイマーをリセットして継続するか、スライドショー自体を止める。
    fn on_manual_page_change(&mut self, cfg: &ViewerConfig) {
        if !self.slideshow_active {
            return;
        }
        match cfg.slideshow_manual_behavior {
            SlideshowManualBehavior::ResetTimer => {
                self.slideshow_last_advance = Instant::now();
            }
            SlideshowManualBehavior::Stop => {
                self.slideshow_active = false;
            }
        }
    }

    /// 現在有効なトランジション種類。スライドショー実行中は専用設定、それ以外は通常設定を使う。
    fn effective_transition_kind(&self, cfg: &ViewerConfig) -> TransitionKind {
        if self.slideshow_active { cfg.slideshow_transition_kind } else { cfg.transition_kind }
    }

    /// 現在有効なトランジション遷移時間(ms)。判定基準は effective_transition_kind と同じ。
    fn effective_transition_duration_ms(&self, cfg: &ViewerConfig) -> u64 {
        if self.slideshow_active { cfg.slideshow_transition_duration_ms } else { cfg.transition_duration_ms }
    }

    /// 前の見開き/ページへ戻る（不可能な場合は何もしない）
    fn retreat_page(&mut self, is_spread: bool, step: i32) {
        if self.can_retreat_page(is_spread, step) {
            self.spread_base -= step;
        }
    }

    /// OCR/翻訳子ウィンドウ用: 見開きを1組ぶん(step)実際に送る/戻す。
    /// オフセット(-1/0/+1)には一切触れない（4/5キーの見開き内シフトとは無関係）。
    /// 呼び出し側（子ウィンドウ）が「見開き内の2ページを見終わった」と判定した時にだけ
    /// 呼ぶことで、子2回操作＝親1回送りを実現する（シングルページモードはstep=1で毎回呼ぶ）。
    pub fn advance_spread_step(&mut self, total: usize, forward: bool) {
        let is_spread = self.page_mode != PageMode::Single;
        let step: i32 = if is_spread { 2 } else { 1 };
        let total_i = total as i32;
        let off = self.offset.value();

        if forward {
            let next_base = self.spread_base + step;
            if next_base + off <= total_i - 1 { self.spread_base = next_base; }
        } else {
            let prev_base = self.spread_base - step;
            let min_lo = if is_spread { -1 } else { 0 };
            if prev_base + off >= min_lo { self.spread_base = prev_base; }
        }
        self.offset.update_virtual_right(is_spread && self.spread_lo() + 1 >= total_i);
    }

    /// ページモードを切り替え、spread_base とオフセットを整合させる
    pub fn set_page_mode(&mut self, mode: PageMode, _cfg: &mut ViewerConfig) {
        match mode {
            PageMode::Single => {
                self.page_mode = mode;
                self.spread_base = self.spread_lo().max(0);
                self.offset.reset();
            }
            PageMode::SpreadLeft | PageMode::SpreadRight => {
                // 生ファイル表示中は見開き封印
                if self.is_raw_file { return; }
                if self.page_mode != mode {
                    self.page_mode = mode;
                    self.spread_base = self.spread_lo().max(0) & !1;
                    self.offset.reset();
                }
            }
        }
    }

    /// set_page_mode に加えて、切替結果をトースト表示する（オリジナル切替ボタン・
    /// キーボードショートカット・ツールパレットの循環ボタン、全導線がここを通る）。
    /// 生ファイル表示中の見開き封印時（set_page_mode が何もしない）はトーストも出さない。
    pub fn set_page_mode_and_toast(&mut self, mode: PageMode, cfg: &mut ViewerConfig) {
        if self.is_raw_file && mode != PageMode::Single { return; }
        self.set_page_mode(mode, cfg);
        let msg = match self.page_mode {
            PageMode::Single => i18n::t().toast_page_mode_single(),
            PageMode::SpreadLeft => i18n::t().toast_page_mode_spread_left(),
            PageMode::SpreadRight => i18n::t().toast_page_mode_spread_right(),
        };
        self.set_toast(msg.to_string());
    }

    /// 保存済み見開き状態を復元する（ビューアを開いた直後に一度だけ呼ぶ想定）。
    /// 復帰は常にファイル先頭固定で、保存されたオフセット値だけを先頭に適用する。
    pub fn restore_saved_spread(&mut self, mode: PageMode, offset_value: i32, cfg: &mut ViewerConfig) {
        if self.is_raw_file || mode == PageMode::Single { return; }
        self.set_page_mode(mode, cfg);
        self.spread_base = 0;
        match normalize_saved_spread_offset(offset_value) {
            -1 => self.offset.force_virtual_left(),
            _ => self.offset.reset(),
        }
    }

    pub fn set_saved_spread(&mut self, v: Option<(PageMode, i32)>) { self.saved_spread = v; }

    /// 現在の表示状態を保存キー用の (mode, offset) 形式で返す
    pub fn current_spread_snapshot(&self) -> (PageMode, i32) {
        (self.page_mode, self.offset.value())
    }

    /// 保存トグル（チェックボックス）を操作可能か（Single中は保存対象外）
    pub fn spread_save_toggle_enabled(&self) -> bool {
        self.page_mode != PageMode::Single
    }

    pub fn spread_save_toggle_on(&self) -> bool {
        self.saved_spread.is_some()
    }

    /// 「上書き保存」ボタンを操作可能か（保存済みかつ現在のmode/offsetが保存値と異なる場合のみ）
    pub fn spread_overwrite_enabled(&self) -> bool {
        match self.saved_spread {
            None => false,
            Some((mode, offset)) => {
                mode != self.page_mode
                    || normalize_saved_spread_offset(offset)
                        != normalize_saved_spread_offset(self.offset.value())
            }
        }
    }

    /// 現在のソート条件を保存値と同じ形式で返す。
    pub fn current_sort_snapshot(&self) -> (ViewerSortKey, bool) {
        (self.sort_key, self.sort_ascending)
    }

    /// 保存済みソートをビューアー生成直後に適用する。
    /// レコードがない場合は呼ばれないため、従来の初期化経路には介入しない。
    pub fn restore_saved_sort(&mut self, key: ViewerSortKey, ascending: bool) {
        if self.is_raw_file || self.current_sort_snapshot() == (key, ascending) {
            return;
        }
        // 格納順が使えないもの（フォルダ等）は名前順のまま開く。保存値・既定設定は触らない。
        if key == ViewerSortKey::Stored && !self.stored_sort_available() {
            return;
        }
        self.sort_key = key;
        self.sort_ascending = ascending;
        self.sort_entries();
    }

    /// app側がDBの読み込み・保存結果をViewerStateへ反映する。
    pub fn set_saved_sort(&mut self, value: Option<(ViewerSortKey, bool)>) {
        self.saved_sort = value;
    }

    pub fn sort_save_toggle_on(&self) -> bool {
        self.saved_sort.is_some()
    }

    pub fn sort_save_toggle_enabled(&self) -> bool {
        !self.is_raw_file
    }

    /// 保存ONで、現在値が保存済み値から変わっている場合だけtrue。
    pub fn sort_save_changed(&self) -> bool {
        self.saved_sort.is_some_and(|saved| {
            // 格納順が使えないものでは名前順で開くため、保存値との差を「変更あり」と数えない
            if saved.0 == ViewerSortKey::Stored && !self.stored_sort_available() {
                return false;
            }
            saved != self.current_sort_snapshot()
        })
    }

    /// 保存を解除する。現在のソート条件とページ位置は変更しない。
    pub fn clear_saved_sort(&mut self) {
        self.saved_sort = None;
    }

    pub fn take_sort_action(&mut self) -> Option<crate::controller::SortSaveAction> {
        self.pending_sort_action.take()
    }

    /// app側がDBの読み込み・保存結果をViewerStateへ反映する。
    pub fn set_saved_bookmark_enabled(&mut self, enabled: bool) {
        self.saved_bookmark_enabled = enabled;
    }

    pub fn bookmark_save_toggle_on(&self) -> bool {
        self.saved_bookmark_enabled
    }

    pub fn bookmark_save_toggle_enabled(&self) -> bool {
        !self.is_raw_file
    }

    pub fn take_bookmark_action(&mut self) -> Option<crate::controller::BookmarkSaveAction> {
        self.pending_bookmark_action.take()
    }

    /// open_viewerがDBの保存値で評価表示を初期化する。
    pub fn set_saved_rating(&mut self, rating_half: u8) {
        self.rating_half = rating_half.min(crate::rating_overlay::MAX_HALF);
    }

    /// 評価オーバーレイでの操作を反映する。表示値は即時に更新し、保存はapp側へ要求する。
    /// 値は絶対値なので、連打・押し直しでも結果は同じ（冪等）。
    fn apply_rating_event(&mut self, event: crate::rating_overlay::RatingEvent) {
        use crate::controller::RatingSaveAction;
        use crate::rating_overlay::RatingEvent;
        match event {
            RatingEvent::None => {}
            RatingEvent::Set(half) => {
                self.rating_half = half.min(crate::rating_overlay::MAX_HALF);
                self.pending_rating_action = Some(RatingSaveAction::Set(self.rating_half));
            }
            RatingEvent::Unset => {
                self.rating_half = 0;
                self.pending_rating_action = Some(RatingSaveAction::Clear);
            }
            RatingEvent::Close => self.rating_overlay_dismissed = true,
        }
    }

    pub fn take_rating_action(&mut self) -> Option<crate::controller::RatingSaveAction> {
        self.pending_rating_action.take()
    }

    pub fn set_saved_thumbnail_selection(
        &mut self,
        selection: Option<crate::spread_state::ThumbnailSelection>,
    ) {
        self.saved_thumbnail_selection = selection;
    }

    pub fn take_thumbnail_action(&mut self) -> Option<crate::controller::ThumbnailSaveAction> {
        self.pending_thumbnail_action.take()
    }

    /// メニュー操作で立てられた保存要求を取り出す（1フレームで消費）
    pub fn take_spread_action(&mut self) -> Option<crate::controller::SpreadSaveAction> {
        self.pending_spread_action.take()
    }

    /// 右クリックメニュー「お気に入りに追加」の要求を取り出す（1フレームで消費）
    pub fn take_favorite_add_request(&mut self) -> bool {
        std::mem::take(&mut self.pending_favorite_add)
    }

    /// 右クリックメニュー「ブルーライトカット」チェックボックス表示用の現在状態。
    fn is_blc_active(&self) -> bool {
        self.blc_active
    }

    /// ツールバーの翻訳トグルボタンが押された要求を取り出す（1フレームで消費）
    fn take_translate_toggle_request(&mut self) -> bool {
        std::mem::take(&mut self.pending_toggle_translate_window)
    }

    /// spread_lo を基に lo/hi テクスチャを返す（original_index でキャッシュ参照）
    /// 右下オーバーレイの解像度部分の文字列。ページ毎に「表示W*H (オリジナルW*H)」を画面の左→右の順に並べ、
    /// 虫眼鏡中は末尾に倍率を1つだけ添える。画面上の左右と寸法の左右は綴じ順に依らず固定で、
    /// テクスチャの無い側（仮想ページ・未取得）は省略する。ページ数（`n/total`）は先頭ページのみ。
    fn info_resolution_text(&self, frame: &RenderFrame, viewport_rect: egui::Rect, ppp: f32) -> String {
        use crate::image_info::{compose_resolution_text, fitted_display_px, info_mode, join_page_texts, magnified_display_px, orig_relative_scale, rect_size_px, InfoMode};
        let mode = info_mode(frame.magnifier, frame.zoom_actual, frame.rotation_angle);
        let vp = viewport_rect.size();
        let tex_px = |t: &Option<egui::TextureHandle>| t.as_ref().map(|t| { let [w, h] = t.size(); (w as u32, h as u32) });
        let [meta_lo, meta_hi] = frame.page_metas;

        // 画面の左→右に並ぶページ: (テクスチャ, オリジナル寸法, フィット時の実描画寸法)。
        let pages: Vec<(&Option<egui::TextureHandle>, Option<(u32, u32)>, Option<(u32, u32)>)> = match self.page_mode {
            PageMode::Single => {
                let fitted = frame.tex_lo.as_ref().and_then(|t| {
                    let [w, h] = t.size();
                    fitted_display_px(vp, egui::vec2(w as f32, h as f32), frame.rotation_angle, ppp)
                });
                vec![(&frame.tex_lo, meta_lo.map(|m| m.orig), fitted)]
            }
            PageMode::SpreadLeft | PageMode::SpreadRight => {
                // 左右の配置は描画側（render_spread の呼び出し）と同じ。SpreadRight は次ページが左。
                let (left, right, m_left, m_right) = if self.page_mode == PageMode::SpreadLeft {
                    (&frame.tex_lo, &frame.tex_hi, meta_lo, meta_hi)
                } else {
                    (&frame.tex_hi, &frame.tex_lo, meta_hi, meta_lo)
                };
                let (rl, rr) = Self::spread_rects(vp, viewport_rect.min, left, right, frame.monitor);
                let fit = |t: &Option<egui::TextureHandle>, r: egui::Rect| t.as_ref().and_then(|_| rect_size_px(r.size(), ppp));
                vec![
                    (left, m_left.map(|m| m.orig), fit(left, rl)),
                    (right, m_right.map(|m| m.orig), fit(right, rr)),
                ]
            }
        };
        let parts: Vec<String> = pages
            .iter()
            .map(|(tex, orig, fitted)| {
                if tex.is_none() {
                    return String::new();
                }
                // 虫眼鏡中の描画寸法は、基準の高さ×倍率にページ毎の縦横比を掛けたもの。
                let magnified = self
                    .magnifier_view
                    .filter(|_| mode == InfoMode::Magnifier)
                    .and_then(|v| magnified_display_px(tex_px(tex)?, self.magnifier_ref_len, v.scale));
                compose_resolution_text(mode, *fitted, magnified, *orig, tex_px(tex))
            })
            .collect();

        // 虫眼鏡の倍率（テクスチャ基準）を元寸法基準へ換算する。基準は先頭ページ（仮想ページなら
        // 実在する側）。対象ページの描画高さ（基準ページの高さ × 倍率）÷ そのページの元の高さ。
        let start_orig = if self.spread_lo() >= 0 { meta_lo } else { meta_hi }.map(|m| m.orig);
        let rel_scale = self.magnifier_view.filter(|_| mode == InfoMode::Magnifier).map(|v| {
            orig_relative_scale(v.scale, self.magnifier_ref_len, start_orig.map_or(0.0, |o| o.1 as f32))
        });
        join_page_texts(&parts, rel_scale)
    }

    /// 表示モードの印（ラベルと色）。原寸は橙で目立たせ、追従は淡い灰色。虫眼鏡は出さない
    /// （マウスカーソルの虫眼鏡で分かるため）。
    fn info_mode_badge(mode: crate::image_info::InfoMode) -> Option<(&'static str, egui::Color32)> {
        use crate::image_info::InfoMode;
        match mode {
            InfoMode::Fit => Some((i18n::t().image_info_mode_fit(), egui::Color32::from_gray(190))),
            InfoMode::Actual => Some((i18n::t().image_info_mode_actual(), egui::Color32::from_rgb(255, 170, 60))),
            InfoMode::Magnifier => None,
        }
    }

    /// 画像情報表示用: 先頭ページ（`lo`）とその次ページの付帯情報と、ページ数の「A」用に
    /// 表示ページ（仮想ページなら実在の先頭ページ）がアニメ情報をもつか。
    /// 1フレームのアニメでも meta の `animated` で拾う。
    fn info_page_meta(&self, page_cache: &PageCache, lo: i32) -> ([Option<crate::cache::PageMeta>; 2], bool) {
        let meta_at = |i: i32| {
            let entry = self.entries.get(usize::try_from(i).ok()?)?;
            page_cache.page_meta(&self.archive_path, entry.original_index)
        };
        let animated = self.entries.get(lo.max(0) as usize).is_some_and(|e| {
            meta_at(lo.max(0)).is_some_and(|m| m.animated) || self.anim_states.contains_key(&e.original_index)
        });
        ([meta_at(lo), meta_at(lo + 1)], animated)
    }

    fn page_textures_for(&self, lo: i32) -> (Option<egui::TextureHandle>, Option<egui::TextureHandle>) {
        let total = self.entries.len() as i32;
        let get = |idx: i32| -> Option<egui::TextureHandle> {
            if idx >= 0 && idx < total {
                let orig = self.entries[idx as usize].original_index;
                self.textures.get(&orig).cloned()
            } else {
                None
            }
        };
        (get(lo), get(lo + 1))
    }

    /// 「格納順」ソートが使えるか。フォルダ（仮想本）は列挙順がFS依存、単一画像は1枚のみで、
    /// どちらも「格納順」の概念が無いため使えない（ボタンはグレーアウト）。
    pub fn stored_sort_available(&self) -> bool {
        !self.is_raw_file && !self.is_virtual_book
    }

    fn sort_entries(&mut self) {
        let asc = self.sort_ascending;
        match self.sort_key {
            ViewerSortKey::Stored if !self.stored_sort_available() => {
                // 使えない状況で保存値・既定値が来ても名前順に読み替える（保存値自体は書き換えない）
                self.entries.sort_by(|a, b| {
                    let c = a.display_name.cmp(&b.display_name);
                    if asc { c } else { c.reverse() }
                });
            }
            ViewerSortKey::Stored => {
                self.entries.sort_by(|a, b| {
                    let c = a.stored_index.cmp(&b.stored_index);
                    if asc { c } else { c.reverse() }
                });
            }
            ViewerSortKey::Name => {
                self.entries.sort_by(|a, b| {
                    let c = a.display_name.cmp(&b.display_name);
                    if asc { c } else { c.reverse() }
                });
            }
            ViewerSortKey::Natural => {
                self.entries.sort_by(|a, b| {
                    let c = nat_cmp(&a.display_name, &b.display_name);
                    if asc { c } else { c.reverse() }
                });
            }
            ViewerSortKey::NaturalLayer => {
                self.entries.sort_by(|a, b| {
                    let c = nat_layer_cmp(&a.display_name, &b.display_name);
                    if asc { c } else { c.reverse() }
                });
            }
            ViewerSortKey::Date => {
                self.entries.sort_by(|a, b| {
                    let c = a.date_key.cmp(&b.date_key)
                        .then_with(|| a.display_name.cmp(&b.display_name));
                    if asc { c } else { c.reverse() }
                });
            }
        }
        // ソート変更時は先頭に戻してアニメーションもリセット
        self.spread_base = 0;
        self.offset.reset();
        self.anim_active = false;
        self.anim_progress = 1.0;
        self.prev_spread_lo = 0;
        // 表示ページが変わるため手動回転もリセット（carry_over中はcfg側の共有角度を使うため無害）
        self.rotation.reset();
    }

    /// TODO項目B: carry_overトグルの状態に応じて「今どちらの回転値が有効か」を切り替える。
    fn manual_rotation_angle(&self, cfg: &ViewerConfig) -> i32 {
        rotation::manual_angle(cfg.rotation_carry_over, &self.rotation, cfg.rotation_session_angle)
    }

    fn rotate_cw(&mut self, cfg: &mut ViewerConfig) {
        rotation::rotate(cfg.rotation_carry_over, &mut self.rotation, &mut cfg.rotation_session_angle, true);
    }

    fn rotate_ccw(&mut self, cfg: &mut ViewerConfig) {
        rotation::rotate(cfg.rotation_carry_over, &mut self.rotation, &mut cfg.rotation_session_angle, false);
    }

    /// 項目(D)OFF→ON切替時: 「EXIF値のみを見る」という意思表示になるため、
    /// 手動回転の加算分を破棄する（carry_over中はセッション共有角度も0に戻す）。
    pub fn on_exif_orientation_enabled(&mut self, cfg: &mut ViewerConfig) {
        self.rotation.on_exif_enabled();
        cfg.rotation_session_angle = 0;
    }

    /// 項目(D)ON→OFF切替時: デコード時のEXIF焼き込みが無くなる分、見た目維持のため
    /// EXIF回転角度ぶんを手動回転角度へ加算補正する（carry_over中はセッション共有角度側）。
    pub fn on_exif_orientation_disabled(&mut self, cfg: &mut ViewerConfig, exif_deg: i32) {
        if cfg.rotation_carry_over {
            cfg.rotation_session_angle = rotation::normalize_360(cfg.rotation_session_angle + exif_deg);
        } else {
            self.rotation.on_exif_disabled(exif_deg);
        }
    }

    /// 項目(D)ON→OFF切替の角度補正で基準にするページの(original_index, entry_name)。
    /// 見開き時のEXIF基準点決定（仮想ページでない方を優先→両方実ページならインデックスが
    /// 若い方）と同じ優先順位を使う（Bの確定仕様）。
    pub fn rotation_correction_reference_page(&self) -> Option<(usize, String)> {
        let total = self.entries.len() as i32;
        if total == 0 {
            return None;
        }
        let lo = self.spread_lo();
        let pick = |i: i32| -> Option<(usize, String)> {
            if i < 0 || i >= total { return None; }
            self.entries.get(i as usize).map(|e| (e.original_index, e.entry_name.clone()))
        };
        if self.page_mode == PageMode::Single {
            return pick(lo.clamp(0, total - 1));
        }
        let hi = lo + 1;
        let virtual_left = lo < 0 || lo >= total;
        let virtual_right = hi < 0 || hi >= total;
        match (virtual_left, virtual_right) {
            (true, true) => None,
            (true, false) => pick(hi),
            (false, true) => pick(lo),
            (false, false) => pick(lo), // lo < hi は常に成立するので若い方=lo
        }
    }

    pub fn title(&self) -> String {
        self.archive_path.file_name().and_then(|n| n.to_str()).unwrap_or(i18n::t().viewer_fallback()).to_string()
    }

    /// 右クリック「ファイル詳細」が押された1フレーム後、開いた瞬間の情報をスナップショットして
    /// ダイアログ状態を確定する（以後のページ送りには追従しない）。
    fn maybe_open_file_detail_dialog(&mut self) {
        if !std::mem::take(&mut self.pending_open_file_detail) {
            return;
        }
        if self.is_raw_file {
            self.file_detail_dialog = Some(FileDetailDialogState {
                archive_name: None,
                right_name: Some(self.title()),
                left_name: None,
            });
            return;
        }
        let total = self.entries.len() as i32;
        let get = |i: i32| -> Option<String> {
            if i < 0 || i >= total { return None; }
            self.entries.get(i as usize).map(|e| e.entry_name.clone())
        };
        let lo = self.spread_lo();
        // 画面上の左右位置基準（SpreadRight=右綴じでは lo が画面右側に来る。render_spread の
        // 実際の引数順（tex_left, tex_right）と揃える）。
        let (right_name, left_name) = match self.page_mode {
            PageMode::Single => (get(lo.clamp(0, total - 1)), None),
            PageMode::SpreadLeft => (get(lo + 1), get(lo)),
            PageMode::SpreadRight => (get(lo), get(lo + 1)),
        };
        self.file_detail_dialog = Some(FileDetailDialogState {
            archive_name: Some(self.title()),
            right_name,
            left_name,
        });
    }

    /// ファイル詳細ダイアログを描画する（ビューアー窓自身のCtx内、表示のみ・編集不可）。
    fn draw_file_detail_dialog(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.file_detail_dialog.clone() else {
            return;
        };
        let t = i18n::t();
        let mut close = false;
        egui::Window::new(t.file_detail_dialog_title())
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .max_width(420.0)
            .show(ctx, |ui| {
                ui.label(t.file_detail_archive_label());
                ui.add(egui::Label::new(dialog.archive_name.as_deref().unwrap_or("")).wrap());
                ui.add_space(8.0);
                if let Some(left_name) = &dialog.left_name {
                    ui.label(t.file_detail_entry_right_label());
                    ui.add(egui::Label::new(dialog.right_name.as_deref().unwrap_or("")).wrap());
                    ui.add_space(4.0);
                    ui.label(t.file_detail_entry_left_label());
                    ui.add(egui::Label::new(left_name.as_str()).wrap());
                } else {
                    ui.label(t.file_detail_entry_label());
                    ui.add(egui::Label::new(dialog.right_name.as_deref().unwrap_or("")).wrap());
                }
                ui.add_space(12.0);
                ui.vertical_centered(|ui| {
                    if ui.button(t.file_detail_close()).clicked() {
                        close = true;
                    }
                });
            });
        if close {
            self.file_detail_dialog = None;
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        page_cache: &mut PageCache,
        active_generation: u64,
        preparing_generation: Option<u64>,
        cfg: &mut ViewerConfig,
        keymap: &Keymap,
        translate_window_open: bool,
        translate_toggle_enabled: bool,
    ) -> ViewerOutput {
        self.translate_window_open = translate_window_open;
        self.translate_toggle_enabled = translate_toggle_enabled;
        let ctx = ui.ctx().clone();
        let viewer_style = ui.style().clone();
        if !self.open || self.entries.is_empty() {
            return ViewerOutput { nav: ViewerNav::None, close_requested: !self.open, save_slots: None, default_slot_change: None, launch_x11_change: None, spread_save_action: None, sort_save_action: None, thumbnail_save_action: None, bookmark_save_action: None, rating_save_action: None, favorite_add_requested: false, toggle_translate_window: false, tool_palette_changed: false, magnifier_settings_changed: false, palette_key_assign: None };
        }

        // ── フレーム入力を一括収集（ctx.input はこの1回のみ）────────────────
        let mut input = FrameInput::collect(&ctx, keymap);
        // 文字入力中（マスの名称変更など）は、ツールボックスの割り当てキーを発火させない。
        if ctx.egui_wants_keyboard_input() {
            input.palette_keys.clear();
        }
        if self.tool_palette_key_assign.is_some() {
            input.suppress_for_modal();
        }

        // フェーズ6: リサイズ再デコードのターゲットサイズ算出用に、現在の描画領域サイズ（物理px）を記録する。
        let screen = ctx.content_rect().size() * ctx.pixels_per_point();
        self.content_px = (screen.x.max(1.0) as u32, screen.y.max(1.0) as u32);
        self.max_texture_side = ctx.input(|i| i.max_texture_side);

        // 既定スロットを初回フレームで一度だけ適用（クランプ付き）。
        self.apply_default_slot(&ctx, input.monitor_size);

        // ツールパレットの状態を初回フレームで一度だけ cfg から読み込む（起動時の復元）。
        if !self.tool_palette_initialized {
            self.tool_palette_initialized = true;
            self.tool_palette = cfg.tool_palette.clone();
        }

        // 右クリックメニューのスライドショーチェックボックス操作を反映する。
        if self.pending_slideshow_toggle {
            self.pending_slideshow_toggle = false;
            self.toggle_slideshow();
        }

        // 右クリックメニューのブルーライトカットチェックボックス操作を反映する。ON/OFFの
        // 切り替えのみ行い、色温度の数値(cfg.image_filter.blc_color_temperature_k)には触れない
        // （次にONへ戻したとき直前の値がそのまま復元される）。
        if self.pending_blc_toggle {
            self.pending_blc_toggle = false;
            cfg.image_filter.color_filter_mode = if cfg.image_filter.color_filter_mode
                == crate::image_filter::ColorFilterMode::BlueLightCut
            {
                crate::image_filter::ColorFilterMode::None
            } else {
                crate::image_filter::ColorFilterMode::BlueLightCut
            };
        }
        self.blc_active = cfg.image_filter.color_filter_mode == crate::image_filter::ColorFilterMode::BlueLightCut;

        // スライドショーのタイマー送りは update_animation より先に行い、同一フレームで
        // ページ変化検知（アニメ起動・手動/自動の判定）が反映されるようにする。
        self.tick_slideshow(&ctx, cfg, self.entries.len());

        let (animating, t) = self.update_animation(&ctx, input.dt, cfg);

        self.update_textures(
            &ctx,
            page_cache,
            active_generation,
            preparing_generation,
            &cfg.texture_window,
        );

        let total = self.entries.len();
        let current_lo = self.spread_lo();
        let (tex_lo, tex_hi) = self.page_textures_for(current_lo);
        let (page_metas, page_animated) = self.info_page_meta(page_cache, current_lo);
        let (prev_tex_lo, prev_tex_hi) = if animating {
            self.page_textures_for(self.anim_from_lo)
        } else {
            (None, None)
        };

        // outer_rect の左上座標を毎フレーム記録（保存ボタン用、1フレーム遅れ許容）
        if let Some(outer) = input.outer_rect {
            self.outer_pos = Some(outer.min);
        }

        // OSネイティブの最大化（タイトルバーあり最大化）を検知したら擬似フルスクに合流する。
        // Wayland は Fullscreen 中に Close を無視する上、本物のFullscreenはGNOME等で
        // 専用ワークスペースへ移動する挙動があり他窓へフォーカスを移すとビューアーが
        // 消えて見える（実験2で確認）。Maximized(true)+Decorations(false)の擬似フルスクに
        // 統一してこれらを避ける。Wayland固有の問題のためWindowsでは行わない。
        #[cfg(not(windows))]
        if input.os_maximized && !cfg.fullscreen {
            cfg.fullscreen = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false));
        }

        // ── 入力読み取り（FrameInput から展開）────────────────────────────────
        let key_left         = input.key_left;
        let key_right        = input.key_right;
        let key_up           = input.key_up;
        let key_down         = input.key_down;
        let key_space        = input.key_space;
        let esc              = input.esc;
        let zoom_key         = input.zoom_key;
        let fs_key           = input.fs_key;
        let mode1            = input.mode1;
        let mode2            = input.mode2;
        let mode3            = input.mode3;
        let shift4           = input.shift4;
        let shift5           = input.shift5;
        let shift_nav_up     = input.shift_nav_up;
        let shift_nav_down   = input.shift_nav_down;
        let scroll_delta_raw = input.scroll_delta;
        let shift_scroll_delta = input.shift_scroll_delta;
        let scroll_delta = scroll_delta_raw;

        if key_left || key_right || key_up || key_down || key_space || esc || zoom_key || fs_key
            || mode1 || mode2 || mode3 || shift4 || shift5
            || shift_nav_up || shift_nav_down || input.key_home || input.key_end
            || scroll_delta != 0.0 || shift_scroll_delta != 0.0
        {
            log_key!(
                "[key] left={} right={} up={} down={} space={} esc={} zoom={} fs={} \
                 mode1={} mode2={} mode3={} shift4={} shift5={} \
                 shift_nav_up={} shift_nav_down={} home={} end={} scroll={:.1} shift_scroll={:.1}",
                key_left, key_right, key_up, key_down, key_space, esc, zoom_key, fs_key,
                mode1, mode2, mode3, shift4, shift5,
                shift_nav_up, shift_nav_down, input.key_home, input.key_end, scroll_delta, shift_scroll_delta
            );
        }

        // ── ページモード切り替え ──────────────────────────────────────────────
        if mode1 { self.set_page_mode_and_toast(PageMode::Single, cfg); }
        // 生ファイル表示中は見開きキーを無効化（set_page_mode 内でも封印済みだが念のため）
        if !self.is_raw_file {
            if mode2 { self.set_page_mode_and_toast(PageMode::SpreadLeft, cfg); }
            if mode3 { self.set_page_mode_and_toast(PageMode::SpreadRight, cfg); }
        }

        let is_spread = self.page_mode != PageMode::Single;
        let step = if is_spread { 2i32 } else { 1i32 };

        // OSネイティブのタイトルバーは固定の英字文字列にする（Wayland/GNOME環境の
        // CSDフォールバック描画がCJKグリフを持たないシステムフォントに解決されると
        // 豆腐になるため。実ファイル名は右クリック「ファイル詳細」で確認できる）。
        ctx.send_viewport_cmd(egui::ViewportCommand::Title("Nekoviewer - Imageview".to_owned()));

        let save_slots = self.draw_top_bar(ui, &ctx, &input, &viewer_style, cfg, keymap);

        // 左エントリリストは本画像の前面にオーバーレイ表示する（領域を確保しない＝画像は縮まない）。
        // 表示判定・描画は draw_central_panel 内（サムネバーと同様、パレットより先に描く）。

        // ── アーカイブ内サムネイルバー ────────────────────────────────────────
        // 表示の可否・矩形は draw_central_panel 内（ポインター侵入トリガー）で決めて描く。
        // 単一ファイル/1ファイル格納アーカイブでは常に非表示（設定に関わらず）。
        let viewport_before_central = ui.max_rect();

        // ── 既定動作（ホイールの拡大割り当て・既定 Shift+ホイール）での虫眼鏡モード入場 ─────
        // 拡大・縮小どちらの方向でも入る（縮小はフィットより小さく縮められる）。画像領域の上に限り、
        // パレットやダイアログの上では入らない。この回のホイール量は、下で拡縮にそのまま使われる。
        if !cfg.magnifier_on
            && input.zoom_wheel_notches != 0.0
            && self.file_detail_dialog.is_none()
            && !self.tool_palette_menu_open
            && input.hover_pos.is_some_and(|p| {
                viewport_before_central.contains(p)
                    && !self.thumbbar_shown_rect.is_some_and(|r| r.contains(p))
                    && !self.entry_list_rect.is_some_and(|r| r.contains(p))
                    && !self.tool_palette_rect(viewport_before_central).is_some_and(|r| r.contains(p))
            })
        {
            cfg.magnifier_on = true;
        }

        // コマモードは虫眼鏡の上のサブモード。虫眼鏡がOFFの間（終了ボタン・トグル・入場前）は常にOFF。
        if !cfg.magnifier_on {
            cfg.koma_on = false;
            // 幅/高さフィットも虫眼鏡の上のサブモード。虫眼鏡が切れたら全体へ戻す（終了ボタン・トグル）。
            cfg.fit_mode = crate::magnifier::FitMode::Contain;
            cfg.fit_entered_magnifier = false;
        }

        // 幅/高さフィットは書庫単位のセッション状態。書庫が変わったら contain へ戻す（ページ送りでは維持）。
        // 虫眼鏡に入る前の設定も消さないよう、虫眼鏡の有無によらず毎フレームここで整合させる。
        if self.fit_mode_archive.as_deref() != Some(self.archive_path.as_path()) {
            cfg.set_fit_mode(crate::magnifier::FitMode::Contain);
            self.fit_mode_archive = Some(self.archive_path.clone());
        }

        let rotation_angle = self.manual_rotation_angle(cfg);
        // 虫眼鏡: 単ページ・見開きとも回転可（見開きは2ページを1つの剛体として回す）。
        let magnifier_active = cfg.magnifier_on
            && if is_spread {
                tex_lo.is_some() || tex_hi.is_some()
            } else {
                tex_lo.is_some()
            };
        // 幅/高さフィット中でスクロール指定のときは、ページ送りと同じ割り当てのホイールを画像のスクロールへ回す
        // （拡縮は専用の割り当て=既定Shift+ホイールだけが担う）。それ以外は従来どおりホイール=拡縮。
        let wheel_scrolls = magnifier_active && Self::wheel_scroll_effective(cfg);
        if magnifier_active {
            // ホイールはページ送りではなく拡縮（またはスクロール）へ回す。専用の拡大縮小の割り当てぶんも足す。
            if wheel_scrolls {
                input.wheel_scroll_px = input.scroll_delta;
                input.wheel_notches = input.zoom_wheel_notches;
            } else {
                input.wheel_notches += input.zoom_wheel_notches;
            }
            input.scroll_delta = 0.0;
        } else {
            input.wheel_notches = 0.0;
        }
        let frame = RenderFrame {
            tex_lo, tex_hi, prev_tex_lo, prev_tex_hi,
            animating,
            t,
            anim_dir_f:  self.anim_dir as f32,
            anim_from_lo: self.anim_from_lo,
            current_lo,
            page_mode:   self.page_mode,
            zoom_actual: cfg.zoom_actual,
            magnifier:   magnifier_active,
            monitor:     input.monitor_size,
            rotation_angle,
            transition_kind: self.effective_transition_kind(cfg),
            page_metas,
            page_animated,
        };
        let tool_palette_before = self.tool_palette.clone();
        let (double_clicked, _single_clicked) = self.draw_central_panel(ui, &frame, &input, is_spread, step, total, cfg, keymap);
        if self.tool_palette != tool_palette_before {
            self.tool_palette_last_changed = Some(Instant::now());
        }
        let tool_palette_changed = self.poll_tool_palette_debounce(cfg, &ctx);

        // サムネバー・エントリリスト上のホイールは、それぞれの表示位置を動かす専用（ScrollArea が処理する）。
        // ページ送り・ファイル送りへは渡さない（ページ送りはその外でのみ）。
        let wheel_over = |r: Option<egui::Rect>| r.zip(input.hover_pos).is_some_and(|(r, p)| r.contains(p));
        if wheel_over(self.thumbbar_shown_rect) || wheel_over(self.entry_list_rect) {
            input.scroll_delta = 0.0;
            input.shift_scroll_delta = 0.0;
        }
        let nav = self.process_navigation(&input, is_spread, step, total, frame.magnifier && cfg.koma_on);
        if std::mem::take(&mut self.koma_moved) {
            ctx.request_repaint();
        }

        let close_self = self.process_misc_input(&ctx, &input, double_clicked, cfg);

        self.tick_toast(&ctx, input.time);

        let spread_save_action = self.take_spread_action();
        let sort_save_action = self.take_sort_action();
        let thumbnail_save_action = self.take_thumbnail_action();
        let bookmark_save_action = self.take_bookmark_action();
        let rating_save_action = self.take_rating_action();
        let favorite_add_requested = self.take_favorite_add_request();
        let toggle_translate_window = self.take_translate_toggle_request();
        self.maybe_open_file_detail_dialog();
        self.draw_file_detail_dialog(&ctx);
        let palette_key_assign = self.draw_tool_palette_key_assign(&ctx, keymap);
        ViewerOutput { nav, close_requested: close_self, save_slots, default_slot_change: self.pending_default_slot_change.take(), launch_x11_change: self.pending_launch_x11_change.take(), spread_save_action, sort_save_action, thumbnail_save_action, bookmark_save_action, rating_save_action, favorite_add_requested, toggle_translate_window, tool_palette_changed, magnifier_settings_changed: std::mem::take(&mut self.magnifier_settings_dirty), palette_key_assign }
    }

    /// ツールパレットの変更確定処理。image_filterのpoll_image_filter_debounceと同じ考え方で、
    /// cfg.tool_palette.visible の外部変更（エクスプローラーメニューのトグル等）をライブ反映する。
    /// self.tool_palette 全体ではなくvisibleのみ同期する（ドラッグ中の座標やマス内容など、
    /// ローカルで編集中かもしれない他フィールドを巻き戻さないため）。
    pub fn sync_tool_palette_visible(&mut self, visible: bool) {
        self.tool_palette.visible = visible;
    }

    /// self.tool_palette が最後に変化してからPERSIST_DEBOUNCE_MS経過したらcfgへ書き込む
    /// （ドラッグ中の連続した座標変化のたびにディスク書き込みが走るのを防ぐ）。
    /// 確定した瞬間だけtrueを返し、呼び出し元(app側)にpersist_state()を促す。
    fn poll_tool_palette_debounce(&mut self, cfg: &mut ViewerConfig, ctx: &egui::Context) -> bool {
        let Some(changed_at) = self.tool_palette_last_changed else { return false };
        let debounce = Duration::from_millis(crate::tool_palette::PERSIST_DEBOUNCE_MS);
        let elapsed = changed_at.elapsed();
        if elapsed >= debounce {
            cfg.tool_palette = self.tool_palette.clone();
            self.tool_palette_last_changed = None;
            true
        } else {
            ctx.request_repaint_after(debounce - elapsed);
            false
        }
    }

    /// ウィンドウ位置・サイズスロットを実際にウィンドウへ適用する共通処理。
    /// 画面外に出ないよう、全モニターを見て `clamp_slot_position` で補正してから送る。
    fn apply_window_slot(ctx: &egui::Context, slot: WindowSlot, monitor_size: Option<egui::Vec2>) -> (i32, i32) {
        let monitors = Self::slot_monitors(ctx, monitor_size);
        let (cx, cy) = crate::monitor_geom::clamp_slot_position(slot.x, slot.y, slot.w, slot.h, &monitors);
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(
            egui::pos2(cx as f32, cy as f32),
        ));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(
            egui::vec2(slot.w as f32, slot.h as f32),
        ));
        (cx, cy)
    }

    /// スロットの補正・番号逆算に使うモニター一覧。取得できないときは、いまいるモニターを
    /// 原点に置いた1枚として扱う（旧実装と同じ挙動）。それも無ければ空（補正しない）。
    /// 一部の X サーバーが返す極小のダミーモニター（1x1 等）は、補正が全部の窓を押し潰すので無視する。
    fn slot_monitors(ctx: &egui::Context, monitor_size: Option<egui::Vec2>) -> Vec<crate::monitor_geom::MonitorRect> {
        let v = crate::winit_app::monitor_rects(ctx);
        if !v.is_empty() {
            return v;
        }
        monitor_size
            .filter(|m| m.x >= 200.0 && m.y >= 200.0)
            .map(|m| vec![crate::monitor_geom::MonitorRect { x: 0, y: 0, w: m.x as u32, h: m.y as u32 }])
            .unwrap_or_default()
    }

    /// ビューアーを開いた直後（初回フレーム）に conf 既定スロットを一度だけ適用する。
    fn apply_default_slot(&mut self, ctx: &egui::Context, monitor_size: Option<egui::Vec2>) {
        if self.default_slot_applied {
            return;
        }
        self.default_slot_applied = true;

        let Some(slot) = crate::controller::resolve_default_slot(self.default_slot, &self.slots)
        else { return };

        let (cx, cy) = Self::apply_window_slot(ctx, slot, monitor_size);
        log_key!("[slot] apply default → pos=({},{}) size={}x{}", cx, cy, slot.w, slot.h);
    }

    /// ツールパレットのスロット個別ボタン用: idx（0..3）のスロットを適用し、成功時のみトースト表示する。
    /// 未保存のスロット（None）を押した場合は何もしない。
    pub fn apply_window_slot_and_toast(&mut self, ctx: &egui::Context, idx: usize) {
        let Some(slot) = self.slots[idx] else { return };
        let monitor_size = ctx.input(|i| i.viewport().monitor_size);
        let (cx, cy) = Self::apply_window_slot(ctx, slot, monitor_size);
        log_key!("[slot] apply slot{} (palette) → pos=({},{}) size={}x{}", idx + 1, cx, cy, slot.w, slot.h);
        self.set_toast(i18n::t().toast_slot_applied(idx + 1));
    }

    /// ツールパレットのスロット循環ボタン用: 未定義→1→2→3→4→1…と巡回しながら適用する。
    /// スロット番号の巡回自体は、そのスロットが未保存（None）でも進む。
    pub fn cycle_apply_slot_and_toast(&mut self, ctx: &egui::Context) {
        let next = match self.palette_slot_cycle_index {
            Some(3) | None => 0,
            Some(i) => i + 1,
        };
        self.palette_slot_cycle_index = Some(next);
        self.apply_window_slot_and_toast(ctx, next);
    }

    fn update_animation(&mut self, ctx: &egui::Context, dt: f32, cfg: &ViewerConfig) -> (bool, f32) {
        let current_lo = self.spread_lo();
        if current_lo != self.prev_spread_lo {
            let delta = current_lo - self.prev_spread_lo;
            self.anim_dir = match self.page_mode {
                PageMode::SpreadRight => if delta > 0 { -1 } else { 1 },
                _                     => if delta > 0 {  1 } else { -1 },
            };
            self.anim_from_lo = self.prev_spread_lo;
            self.prev_spread_lo = current_lo;
            // 表示画像が差し替わったので手動回転をリセット（角度引き継ぎトグルONの間は
            // cfg側の共有角度をそのまま使い続けるため、ここではリセットしない）
            if !cfg.rotation_carry_over {
                self.rotation.reset();
            }
            if self.effective_transition_kind(cfg) == TransitionKind::None {
                // トランジション無し設定：アニメーションを起動せず即時切り替えにする
                self.anim_progress = 1.0;
                self.anim_active = false;
            } else {
                self.anim_progress = 0.0;
                self.anim_active = true;
            }

            // スライドショー: 今回のページ変化が tick_slideshow 自身による送りでなければ
            // 手動操作とみなす（ワンショットフラグを見て消費する）。
            if self.slideshow_auto_advance_pending {
                self.slideshow_auto_advance_pending = false;
            } else {
                self.on_manual_page_change(cfg);
            }
        }

        if self.anim_active {
            let transition_secs = (self.effective_transition_duration_ms(cfg) as f32 / 1000.0).max(0.001);
            self.anim_progress = (self.anim_progress + dt / transition_secs).min(1.0);
            if self.anim_progress >= 1.0 { self.anim_active = false; }
            ctx.request_repaint();
        }

        (self.anim_active, ease_out(self.anim_progress))
    }

    fn draw_top_bar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        input: &FrameInput,
        style: &egui::Style,
        cfg: &mut ViewerConfig,
        keymap: &Keymap,
    ) -> Option<[Option<WindowSlot>; 4]> {
        let mut save_slots = None;

        #[cfg(feature = "test-control")]
        self.run_test_cmds(ctx, input, &mut save_slots);

        // ── スロット適用（F5〜F8）────────────────────────────────────────────
        if let Some(idx) = input.slot_apply {
            if let Some(slot) = self.slots[idx] {
                let (cx, cy) = Self::apply_window_slot(ctx, slot, input.monitor_size);
                log_key!("[slot] apply slot{} → pos=({},{}) size={}x{}", idx + 1, cx, cy, slot.w, slot.h);
                self.set_toast(i18n::t().toast_slot_applied(idx + 1));
            }
        }

        // ── メニューバー（フルスクリーン時は非表示）────────────────────────────
        // 自動ハイドOFF: 従来どおり常時表示のパネル。ON: 画像の上に重ねるオーバーレイで、
        // 上端ホバーで出て、外れて MENUBAR_HIDE_WAIT_SEC 後に引っ込む。
        if !cfg.fullscreen {
            if cfg.menubar_autohide {
                self.draw_overlay_menubar(ctx, input, style, cfg, keymap, &mut save_slots);
            } else {
                self.menubar_overlay_h = 0.0;
                egui::Panel::top("slot_bar")
                    .frame(egui::Frame::side_top_panel(style))
                    .show(ui, |ui| {
                        self.draw_menubar_row(ui, ctx, input, cfg, keymap, &mut save_slots);
                    });
            }
        } else {
            self.menubar_overlay_h = 0.0;
        }

        // ── ウィンドウ位置の上書き確認 ──────────────────────────────────────
        if let Some(idx) = self.window_pos_overwrite_pending {
            let t = i18n::t();
            let key = keymap.apply_slot_key_label(idx).unwrap_or_else(|| t.window_pos_key_none().to_owned());
            let outcome = crate::confirm_dialog::draw_confirm_dialog(
                ctx,
                crate::confirm_dialog::ConfirmDialogSpec {
                    id_salt: "window_pos_overwrite_confirm_window",
                    title: t.window_pos_overwrite_title(),
                    ok_label: t.window_pos_overwrite_ok(),
                    cancel_label: t.favorite_dialog_cancel(),
                    foreground: true,
                },
                |ui| { ui.label(t.window_pos_overwrite_body(&key)); },
            );
            match outcome {
                crate::confirm_dialog::ConfirmOutcome::Ok => {
                    self.window_pos_overwrite_pending = None;
                    self.record_window_slot(idx, input, &mut save_slots);
                }
                crate::confirm_dialog::ConfirmOutcome::Cancel => self.window_pos_overwrite_pending = None,
                crate::confirm_dialog::ConfirmOutcome::None => {}
            }
        }

        // ── フルスクリーン時ソートバー（上端ホバーでポップアップ）────────────
        if cfg.fullscreen {
            const FS_TRIGGER_H: f32 = 40.0;
            const FS_BAR_H: f32 = 32.0;
            const FS_HIDE_MARGIN: f32 = 10.0;

            let screen_top = input.viewport_rect.min.y;
            if let Some(pos) = input.hover_pos {
                if !self.fs_sort_bar_visible && pos.y < screen_top + FS_TRIGGER_H {
                    self.fs_sort_bar_visible = true;
                    ctx.request_repaint();
                } else if self.fs_sort_bar_visible && pos.y > screen_top + FS_BAR_H + FS_HIDE_MARGIN {
                    self.fs_sort_bar_visible = false;
                    ctx.request_repaint();
                }
            }

            if self.fs_sort_bar_visible {
                egui::Panel::top("fs_sort_bar")
                    .frame(egui::Frame::side_top_panel(style))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            self.draw_bar_items(ui, cfg);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if Self::draw_fs_close_button(ui).clicked() {
                                    self.fs_close_clicked = true;
                                }
                            });
                        });
                    });
            }
        }

        save_slots
    }

    /// 現在のビューアー位置・サイズをスロット idx（0..3）へ記録する。位置が未取得の間は何もしない。
    fn record_window_slot(&mut self, idx: usize, input: &FrameInput, save_slots: &mut Option<[Option<WindowSlot>; 4]>) {
        let (Some(pos), Some(inner)) = (self.outer_pos, input.inner_rect) else { return };
        self.slots[idx] = Some(WindowSlot {
            x: pos.x as i32,
            y: pos.y as i32,
            w: inner.width() as u32,
            h: inner.height() as u32,
        });
        *save_slots = Some(self.slots);
        log_key!("[slot] save slot{} → pos=({},{}) size={}x{}",
            idx + 1, pos.x as i32, pos.y as i32,
            inner.width() as u32, inner.height() as u32);
    }

    /// スロット idx（0..3）の記録を消す。自動展開の指定は外さない（空のまま残り、展開はno-op）。
    fn delete_window_slot(&mut self, idx: usize, save_slots: &mut Option<[Option<WindowSlot>; 4]>) {
        self.slots[idx] = None;
        *save_slots = Some(self.slots);
        log_key!("[slot] delete slot{}", idx + 1);
    }

    /// 「開いたとき自動展開」のスロットを変える（None = なし）。app 側への永続化は出力経由。
    fn set_auto_apply_slot(&mut self, next: Option<usize>) {
        self.default_slot = next;
        self.pending_default_slot_change = Some(next);
    }

    /// 自動テスト用: 溜めたコマンドを、メニュー操作と同じ関数経由で実行する。
    #[cfg(feature = "test-control")]
    fn run_test_cmds(&mut self, ctx: &egui::Context, input: &FrameInput, save_slots: &mut Option<[Option<WindowSlot>; 4]>) {
        use crate::test_control::Cmd;
        while let Some(cmd) = self.test_cmds.pop_front() {
            match cmd {
                Cmd::Apply(i) => self.apply_window_slot_and_toast(ctx, i),
                Cmd::Record(i) => self.record_window_slot(i, input, save_slots),
                Cmd::Delete(i) => self.delete_window_slot(i, save_slots),
                Cmd::Auto(v) => self.set_auto_apply_slot(v),
                Cmd::LaunchX11(v) => self.set_launch_x11(v),
                Cmd::Move { .. } | Cmd::Recover | Cmd::Close | Cmd::Dump => {}
            }
        }
    }

    #[cfg(feature = "test-control")]
    pub fn test_push_cmd(&mut self, cmd: crate::test_control::Cmd) {
        self.test_cmds.push_back(cmd);
    }

    #[cfg(feature = "test-control")]
    pub fn test_cmds_idle(&self) -> bool {
        self.test_cmds.is_empty()
    }

    /// メニュー最上段の、起動バックエンド（Wayland / XWayland）の案内と「次回起動時」のチェック。
    /// Wayland セッションでだけ出す。チェックは状態ではなく「次回に今のモードを変えたい」意思
    /// （[`crate::display_backend`]）。
    /// メニューバー1行分の中身（左: ツールバー項目 / 右端から: 自動ハイドトグル → ウィンドウ位置）。
    fn draw_menubar_row(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        input: &FrameInput,
        cfg: &mut ViewerConfig,
        keymap: &Keymap,
        save_slots: &mut Option<[Option<WindowSlot>; 4]>,
    ) {
        ui.horizontal(|ui| {
            self.draw_bar_items(ui, cfg);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let lang = i18n::t();
                // right_to_left の最初の要素が最右端になる。
                if ui
                    .selectable_label(cfg.menubar_autohide, lang.menubar_autohide_label())
                    .on_hover_text(lang.menubar_autohide_hint())
                    .clicked()
                {
                    cfg.menubar_autohide = !cfg.menubar_autohide;
                    ctx.request_repaint();
                }
                // 記録・削除は押しても閉じない（表示を更新するだけ）。展開は自分で ui.close() する。
                let config = egui::containers::menu::MenuConfig::new()
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
                egui::containers::menu::MenuButton::new(lang.window_pos_menu_label())
                    .config(config)
                    .ui(ui, |ui| self.draw_window_pos_menu(ui, ctx, input, keymap, save_slots));
            });
        });
    }

    /// 自動ハイドON時のオーバーレイ・メニューバー。表示状態と待機時間もここで更新する。
    #[allow(clippy::too_many_arguments)]
    fn draw_overlay_menubar(
        &mut self,
        ctx: &egui::Context,
        input: &FrameInput,
        style: &egui::Style,
        cfg: &mut ViewerConfig,
        keymap: &Keymap,
        save_slots: &mut Option<[Option<WindowSlot>; 4]>,
    ) {
        const TRIGGER_H: f32 = 40.0;
        const KEEP_MARGIN: f32 = MENUBAR_KEEP_MARGIN;
        let vp = input.viewport_rect;
        let bar_h = self.menubar_overlay_h;

        // ポップアップ(ウィンドウ位置メニュー等)や上書き確認の表示中は、ポインタが外れても引っ込めない。
        let engaged = egui::Popup::is_any_open(ctx) || self.window_pos_overwrite_pending.is_some();
        // 表示中の保持域は出現域(TRIGGER_H)より狭くしない。狭いと、その差の帯にポインタを置いたまま
        // 「出る→保持域外で待機切れ→引っ込む→出る」を繰り返してちらつく。
        let keep_h = if self.menubar_visible { (bar_h + KEEP_MARGIN).max(TRIGGER_H) } else { TRIGGER_H };
        // 上配置のサムネバーが優先する範囲では、メニューバーを新規に出さない（出ている間の保持には影響しない）。
        let blocked_by_thumbbar = |p: egui::Pos2| !self.menubar_visible && self.thumbbar_menu_guard.is_some_and(|g| g.contains(p));
        let hovering = input.hover_pos.is_some_and(|p| vp.contains(p) && p.y < vp.min.y + keep_h && !blocked_by_thumbbar(p));
        if hovering || (engaged && self.menubar_visible) {
            self.menubar_hide_at = Some(input.time + MENUBAR_HIDE_WAIT_SEC);
            self.menubar_visible = true;
        } else if self.menubar_visible && self.menubar_hide_at.is_none_or(|t| input.time >= t) {
            self.menubar_visible = false;
            self.menubar_hide_at = None;
            ctx.request_repaint();
        }
        if !self.menubar_visible {
            self.menubar_overlay_h = 0.0;
            return;
        }
        // 巻き込み: バーが見えている間はタイトル帯も出し続け、バーが引っ込んだ時点から通常の待機に入る。
        self.title_band_hide_at = Some(input.time + TITLE_BAND_HIDE_WAIT_SEC);
        ctx.request_repaint_after(Duration::from_millis(100));

        let area = egui::Area::new(egui::Id::new("menubar_overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(vp.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_width(vp.width());
                egui::Frame::side_top_panel(style).show(ui, |ui| {
                    ui.set_width(vp.width() - 2.0 * ui.spacing().window_margin.leftf());
                    self.draw_menubar_row(ui, ctx, input, cfg, keymap, save_slots);
                });
            });
        self.menubar_overlay_h = area.response.rect.height();
    }

    fn draw_backend_notice(&mut self, ui: &mut egui::Ui) {
        use crate::display_backend::{self as backend, Mode};
        let mode = backend::mode();
        if mode == Mode::NotWayland {
            return;
        }
        let t = i18n::t();
        ui.scope(|ui| {
            // 注意文の折り返し幅は、同じメニューのグリッド（キー行）の幅に合わせる。
            // グリッドの幅は前フレームの実測値（初回は既定値）。注意文の長さでメニューが広がらないようにする上限でもある。
            ui.set_max_width(Self::backend_notice_wrap_width(ui.ctx()));
            let next_label = match mode {
                Mode::XWayland => {
                    ui.label(t.backend_xwayland_running());
                    ui.weak(t.backend_xwayland_hint());
                    t.backend_next_wayland()
                }
                _ => {
                    ui.colored_label(ui.visuals().warn_fg_color, t.backend_wayland_warning());
                    t.backend_next_xwayland()
                }
            };
            if backend::x11_unavailable() {
                ui.colored_label(ui.visuals().error_fg_color, t.backend_xwayland_unavailable());
            }
            let mut pending = backend::switch_pending();
            if ui.checkbox(&mut pending, next_label).changed() {
                self.set_launch_x11(backend::next_launch_for_pending(mode, pending));
            }
            ui.separator();
        });
    }

    /// 注意文の折り返し幅の既定値（グリッド幅が未測定のとき）。
    const BACKEND_NOTICE_DEFAULT_WIDTH: f32 = 420.0;
    /// グリッド幅がこれより狭いときは、この幅まで確保する（極端に細く折り返さないため）。
    const BACKEND_NOTICE_MIN_WIDTH: f32 = 240.0;

    fn backend_notice_width_id() -> egui::Id {
        egui::Id::new("window_pos_menu_grid_width")
    }

    fn backend_notice_wrap_width(ctx: &egui::Context) -> f32 {
        ctx.data(|d| d.get_temp::<f32>(Self::backend_notice_width_id()))
            .map(|w| w.max(Self::BACKEND_NOTICE_MIN_WIDTH))
            .unwrap_or(Self::BACKEND_NOTICE_DEFAULT_WIDTH)
    }

    /// 実測したグリッド幅を覚える。値が変わったら、次フレームで折り返しを合わせ直すために再描画を要求する。
    fn remember_window_pos_grid_width(ctx: &egui::Context, width: f32) {
        let id = Self::backend_notice_width_id();
        let prev = ctx.data(|d| d.get_temp::<f32>(id));
        if prev.map_or(true, |p| (p - width).abs() > 0.5) {
            ctx.data_mut(|d| d.insert_temp(id, width));
            ctx.request_repaint();
        }
    }

    /// 「次回起動時に XWayland で起動する」を変える。app 側への永続化は出力経由。
    fn set_launch_x11(&mut self, next: bool) {
        crate::display_backend::set_next_launch_x11(next);
        self.pending_launch_x11_change = Some(next);
    }

    /// 「ウィンドウ位置」メニューの中身。1行=キー名・展開・記録内容・記録。
    fn draw_window_pos_menu(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        input: &FrameInput,
        keymap: &Keymap,
        save_slots: &mut Option<[Option<WindowSlot>; 4]>,
    ) {
        let t = i18n::t();
        self.draw_backend_notice(ui);
        let monitors = Self::slot_monitors(ctx, input.monitor_size);
        let grid = egui::Grid::new("window_pos_menu_grid").num_columns(6).show(ui, |ui| {
            for i in 0..4usize {
                let key = keymap.apply_slot_key_label(i).unwrap_or_else(|| t.window_pos_key_none().to_owned());
                let slot = self.slots[i];
                ui.label(key);
                if ui.add_enabled(slot.is_some(), egui::Button::new(t.window_pos_apply())).clicked() {
                    self.apply_window_slot_and_toast(ctx, i);
                    ui.close();
                }
                match slot {
                    Some(s) => {
                        let mon = crate::monitor_geom::monitor_index_for_slot(s.x, s.y, s.w, s.h, &monitors).map(|i| i + 1);
                        ui.label(t.window_pos_entry(mon, s.x, s.y, s.w, s.h));
                    }
                    None => { ui.weak(t.window_pos_empty()); }
                }
                if ui.button(t.window_pos_record()).clicked() {
                    if slot.is_some() {
                        self.window_pos_overwrite_pending = Some(i);
                    } else {
                        self.record_window_slot(i, input, save_slots);
                    }
                }
                // 削除は確認なし。自動展開に指定中でもチェックは外さない（空のまま残り、展開はno-op）。
                if ui.add_enabled(slot.is_some(), egui::Button::new(t.window_pos_delete())).clicked() {
                    self.delete_window_slot(i, save_slots);
                }
                let mut auto = self.default_slot == Some(i);
                if ui.checkbox(&mut auto, t.window_pos_auto_apply())
                    .on_hover_text(t.window_pos_auto_apply_hint())
                    .changed()
                {
                    self.set_auto_apply_slot(if auto { Some(i) } else { None });
                }
                ui.end_row();
            }
        });
        Self::remember_window_pos_grid_width(ctx, grid.response.rect.width());
    }

    /// フルスクリーン時ソートバーのクローズボタン。
    fn draw_fs_close_button(ui: &mut egui::Ui) -> egui::Response {
        const BTN_SIZE: f32 = 22.0;
        ui.add(crate::ui_widgets::close_x_button(egui::vec2(BTN_SIZE, BTN_SIZE)))
            .on_hover_text(i18n::t().fs_close_button_hint())
    }

    fn process_navigation(
        &mut self,
        input: &FrameInput,
        is_spread: bool,
        step: i32,
        total: usize,
        koma_on: bool,
    ) -> ViewerNav {
        // コマモード中は、ページ送りキー（Space/↓/↑）がコマ送り/戻しに置き換わる。
        // Shift+↑↓（ファイル送り系）は従来どおり。
        let key_next = (!koma_on && (input.key_space || input.key_down)) || input.shift_nav_down;
        let key_prev = (!koma_on && input.key_up) || input.shift_nav_up;
        let (shift_dec, shift_inc) = match self.page_mode {
            PageMode::SpreadRight => (input.shift5, input.shift4),
            _                     => (input.shift4, input.shift5),
        };

        // ── ファイル間ナビゲーション（Shift+↑↓ or Shift+スクロール）────────────
        self.shift_scroll_acc += input.shift_scroll_delta;
        let shift_scroll_prev = self.shift_scroll_acc >  SCROLL_THRESHOLD;
        let shift_scroll_next = self.shift_scroll_acc < -SCROLL_THRESHOLD;
        if shift_scroll_prev { self.shift_scroll_acc -= SCROLL_THRESHOLD; }
        if shift_scroll_next { self.shift_scroll_acc += SCROLL_THRESHOLD; }

        let total_i = total as i32;
        let off = self.offset.value();
        let at_first = self.spread_lo() <= if is_spread { -1 } else { 0 };
        let at_last  = self.spread_base + step + off > total_i - 1;

        let mut nav = ViewerNav::None;
        if (input.shift_nav_up   || shift_scroll_prev) && at_first { nav = ViewerNav::PrevFile; }
        if (input.shift_nav_down || shift_scroll_next) && at_last  { nav = ViewerNav::NextFile; }
        if input.key_left { nav = ViewerNav::PrevFile; }
        if input.key_right { nav = ViewerNav::NextFile; }

        // ── ページ送り ───────────────────────────────────────────────────────
        self.scroll_acc += input.scroll_delta;
        let scroll_next = self.scroll_acc < -SCROLL_THRESHOLD;
        let scroll_prev = self.scroll_acc >  SCROLL_THRESHOLD;
        if scroll_next { self.scroll_acc += SCROLL_THRESHOLD; }
        if scroll_prev { self.scroll_acc -= SCROLL_THRESHOLD; }

        if koma_on {
            if input.key_space || input.key_down {
                self.koma_step(true, is_spread, step, total_i);
            }
            if input.key_up {
                self.koma_step(false, is_spread, step, total_i);
            }
        }
        if key_next || scroll_next {
            self.advance_page(step, total_i);
        }
        if key_prev || scroll_prev {
            self.retreat_page(is_spread, step);
        }

        // ナビゲーション後の末尾仮想フラグ更新（オフセットシフト前に確定させる）
        self.offset.update_virtual_right(is_spread && self.spread_lo() + 1 >= total_i);

        // ── 見開き 1P シフト（4/5）──────────────────────────────────────────
        if is_spread {
            if shift_inc { self.shift_offset_forward_and_toast(); }
            if shift_dec { self.shift_offset_backward_and_toast(); }
            self.offset.update_virtual_right(self.spread_lo() + 1 >= total_i);
        }

        // ── Home/End: アーカイブ内先頭/末尾へ絶対ジャンプ ────────────────────
        if input.key_home {
            self.jump_to_first_page(is_spread, total_i);
        }
        if input.key_end {
            self.jump_to_last_page(is_spread, step, total_i);
        }

        // サムネバー／左エントリリストのクリックによる任意ページへのジャンプ。
        if let Some(page) = self.jump_page_request.take() {
            self.jump_to_page(page, is_spread, total_i);
        }

        // ツールパレットのファイル送りボタン（draw_central_panelで本関数より先に実行済み）の要求を合流。
        if let Some(req) = self.palette_nav_request.take() {
            nav = req;
        }

        nav
    }

    /// 実ページ `page`（0始まり）を含む表示位置を求める。戻り値は `(spread_base, force_virtual_left)`。
    /// - 単ページ: `spread_base = page`、offset は 0 に戻す。
    /// - 見開き: offset(-1/0/+1)は維持し、`page` を含む見開き（lo は offset と偶奇が一致）へ着地する。
    ///   offset=+1 で先頭ページ(0)が対象のときは lo=-1 となり +1 では表現できないため、仮想左（-1）へ倒す。
    fn jump_target(page: i32, offset: i32, is_spread: bool, total: i32) -> (i32, bool) {
        let page = page.clamp(0, (total - 1).max(0));
        if !is_spread {
            return (page, false);
        }
        let lo = if (page - offset).rem_euclid(2) == 0 { page } else { page - 1 };
        if lo < 0 {
            // lo == -1: 先頭仮想ページ付き（offset=-1）。spread_base は 0。
            return (0, true);
        }
        (lo - offset, false)
    }

    /// サムネバーの配置を次の状態へ進める（OFF→下→左→上→右→OFF）。設定は永続化する。
    /// 押した瞬間にその配置先へ実際に出し、自動非表示のタイマーもその時点から始める
    /// （自動非表示で消えていても、操作時刻を更新することで再び見える）。
    fn cycle_thumbbar_pos(&mut self, ctx: &egui::Context, cfg: &mut ViewerConfig) {
        cfg.thumbbar_pos = cfg.thumbbar_pos.next_cycle();
        // 押した瞬間にその配置先へ表示し、非表示タイマーもここから数え直す（ポインターがバー外ならそのまま待機時間で消える）。
        self.thumbbar_visible = true;
        self.thumbbar_last_activity = Instant::now();
        // 新しい配置先でも現在ページが中央に来るよう、センタリング済み記録を捨てる。
        self.thumbbar_scrolled_lo = None;
        self.magnifier_settings_dirty = true;
        ctx.request_repaint();
    }

    /// 任意の実ページへ絶対ジャンプ（サムネバー／エントリリストのクリック用）。
    /// 見開きは `page` を含む見開きに着地し、ページずれ(offset)は維持する。
    fn jump_to_page(&mut self, page: i32, is_spread: bool, total_i: i32) {
        self.scroll_acc = 0.0;
        self.shift_scroll_acc = 0.0;
        let (base, force_left) = Self::jump_target(page, self.offset.value(), is_spread, total_i);
        if !is_spread {
            self.offset.reset();
        } else if force_left {
            self.offset.force_virtual_left();
        }
        self.spread_base = base;
        self.offset.update_virtual_right(is_spread && self.spread_lo() + 1 >= total_i);
    }

    /// アーカイブ内先頭ページへ絶対ジャンプ。通常のページ送りを限界まで行った状態と
    /// 同じ内部状態を再現する（以降の戻る/進む操作が通常ナビゲーションと同様に振る舞うように）。
    /// キーボード（Home）とツールパレットのボタンの両方から呼ばれる。
    fn jump_to_first_page(&mut self, is_spread: bool, total_i: i32) {
        self.scroll_acc = 0.0;
        self.shift_scroll_acc = 0.0;
        self.spread_base = 0;
        if is_spread {
            // オフセットは維持する。ただし維持したままだと先頭実ページ(0)が
            // 欠落してしまう場合（ShiftedOne等）だけ、仮想左側に倒して補正する。
            if self.spread_lo() > 0 {
                self.offset.force_virtual_left();
            }
        } else {
            self.offset.reset();
        }
        self.offset.update_virtual_right(is_spread && self.spread_lo() + 1 >= total_i);
    }

    /// アーカイブ内末尾ページへ絶対ジャンプ。キーボード（End）とツールパレットのボタンの
    /// 両方から呼ばれる（jump_to_first_pageの対）。
    fn jump_to_last_page(&mut self, is_spread: bool, step: i32, total_i: i32) {
        self.scroll_acc = 0.0;
        self.shift_scroll_acc = 0.0;
        if is_spread {
            // オフセットは維持する。通常のページ送りを限界までやった時と同じ
            // spread_base（offsetを保ったまま到達できる最大値）を直接計算する。
            let off = self.offset.value();
            let target = total_i - 1 - off;
            let k = if target >= 0 { target / step } else { 0 };
            self.spread_base = (k * step).max(0);
        } else {
            self.spread_base = (total_i - 1).max(0);
            self.offset.reset();
        }
        self.offset.update_virtual_right(is_spread && self.spread_lo() + 1 >= total_i);
    }

    /// 自動ハイド：ポインタがパレット外へ出てからハイドが確定するまでの猶予(秒)。
    const TOOL_PALETTE_AUTO_HIDE_DELAY_SEC: f64 = 0.5;

    /// ツールパレットの自動ハイドを判定する。auto_hide_locked中／ポインタがパレット内
    /// （ミニUI展開中含む）／非表示中(visible=false)はタイマーを常にリセットし、
    /// それ以外でポインタが外れたまま TOOL_PALETTE_AUTO_HIDE_DELAY_SEC 秒経過したら
    /// 無描画状態（auto_hidden=true）に切り替える。
    fn tick_tool_palette_auto_hide(&mut self, ctx: &egui::Context, time: f64, pointer_in_palette: bool) {
        if !self.tool_palette.visible
            || self.tool_palette.auto_hide_locked
            || pointer_in_palette
            || self.tool_palette_open_dialog.is_some()
        {
            self.tool_palette_auto_hide_at = None;
            self.tool_palette_auto_hidden = false;
            return;
        }
        match self.tool_palette_auto_hide_at {
            None => {
                self.tool_palette_auto_hide_at = Some(time + Self::TOOL_PALETTE_AUTO_HIDE_DELAY_SEC);
                ctx.request_repaint_after(Duration::from_secs_f64(Self::TOOL_PALETTE_AUTO_HIDE_DELAY_SEC));
            }
            Some(at) if time >= at => {
                self.tool_palette_auto_hidden = true;
            }
            Some(at) => {
                ctx.request_repaint_after(Duration::from_secs_f64((at - time).max(0.0)));
            }
        }
    }

    // ── ツールパレット：見た目のサイズ定数（Phase1: 5x2固定グリッド） ──────
    const TOOL_PALETTE_GAP: f32 = 4.0;
    const TOOL_PALETTE_HEADER_H: f32 = 22.0;
    const TOOL_PALETTE_PAD: f32 = 6.0;
    const TOOL_PALETTE_BTN_W: f32 = 28.0;
    /// 透過度／サイズボタンの幅。数値を表示する通常時は広め、記号1文字だけの
    /// compact時（最小マスサイズ選択時）は他ボタンと同じ幅まで縮める。
    const TOOL_PALETTE_WIDE_BTN_W: f32 = Self::TOOL_PALETTE_BTN_W + 12.0;
    const TOOL_PALETTE_DRAG_MIN_W: f32 = 16.0;
    /// 行編集ボタン列（ロック／−／＋）の幅。グリッド左側に固定で確保する。
    const TOOL_PALETTE_ROW_BTN_W: f32 = 22.0;
    const TOOL_PALETTE_ROW_BTN_GAP: f32 = 3.0;

    /// true = 最小マスサイズ選択中。ヒントで詳細値を見られる前提で、ヘッダーの
    /// 透過度／サイズ表示を記号1文字だけに縮め、ヘッダー最小幅をさらに削る。
    fn tool_palette_header_compact(&self) -> bool {
        self.tool_palette.slot_size_idx == 0
    }

    fn tool_palette_header_min_w(&self) -> f32 {
        let mid_w = if self.tool_palette_header_compact() {
            Self::TOOL_PALETTE_BTN_W
        } else {
            Self::TOOL_PALETTE_WIDE_BTN_W
        };
        Self::TOOL_PALETTE_BTN_W * 3.0 + mid_w * 2.0 + Self::TOOL_PALETTE_DRAG_MIN_W
    }

    fn tool_palette_grid_size(&self) -> egui::Vec2 {
        let cols = crate::tool_palette::GRID_COLS as f32;
        let rows = self.tool_palette.visible_rows as f32;
        let slot = self.tool_palette.slot_size_px();
        let row_btn_col_w = Self::TOOL_PALETTE_ROW_BTN_W + Self::TOOL_PALETTE_ROW_BTN_GAP;
        let grid_w = Self::TOOL_PALETTE_PAD * 2.0 + row_btn_col_w + cols * slot + (cols - 1.0) * Self::TOOL_PALETTE_GAP;
        let grid_h = Self::TOOL_PALETTE_HEADER_H + Self::TOOL_PALETTE_PAD * 2.0 + rows * slot + (rows - 1.0) * Self::TOOL_PALETTE_GAP;
        egui::vec2(grid_w.max(self.tool_palette_header_min_w()), grid_h)
    }

    /// ツールパレット全体のスクリーン矩形（非表示なら None）。viewport 内に収まるよう
    /// 左上座標をクランプする（ドラッグで画面外に出た場合の保険）。
    fn tool_palette_rect(&self, viewport: egui::Rect) -> Option<egui::Rect> {
        if !self.tool_palette.visible {
            return None;
        }
        let size = self.tool_palette_grid_size();
        let max_x = (viewport.max.x - size.x).max(viewport.min.x);
        let max_y = (viewport.max.y - size.y).max(viewport.min.y);
        let raw = self.tool_palette.top_left(viewport, size);
        let min_x = raw.x.clamp(viewport.min.x, max_x);
        let min_y = raw.y.clamp(viewport.min.y, max_y);
        Some(egui::Rect::from_min_size(egui::pos2(min_x, min_y), size))
    }

    /// 自動ハイドのメニューバーが出ていて、ツールボックスの上端がバーに重なっているときだけ、
    /// ツールボックスをバーの下へ押し下げる（寄せ先は保ったまま offset を求め直すので、位置は保存される）。
    /// バーが出ていない間・重なっていない間は何もしない。バーはヘッダー（ドラッグの掴み場所）を覆い、
    /// しかも上端40pxに触れるだけで出てくるため、重なったまま放置するとツールボックスを掴めなくなる。
    fn push_palette_below_overlay_menubar(&mut self, viewport: egui::Rect) {
        let bar_h = self.menubar_overlay_h;
        if bar_h <= 0.0 {
            return;
        }
        let Some(rect) = self.tool_palette_rect(viewport) else {
            return;
        };
        if rect.min.y >= viewport.min.y + bar_h {
            return;
        }
        let target = egui::pos2(rect.min.x, viewport.min.y + bar_h + MENUBAR_KEEP_MARGIN);
        self.tool_palette.set_top_left_keep_anchor(viewport, rect.size(), target);
    }

    /// ツールパレットのオーバーレイ本体を描画する。子Ui＋Painter直描き方式
    /// （thumbbar_overlayと同じ流儀）。マスの登録内容の描画・実行はPhase2/3で追加する。
    fn draw_tool_palette(&mut self, ui: &mut egui::Ui, rect: egui::Rect, viewport: egui::Rect, is_spread: bool, step: i32, total: usize, cfg: &mut ViewerConfig, keymap: &Keymap) {
        let lang = crate::i18n::t();
        let bg_alpha = (self.tool_palette.opacity_pct as f32 / 100.0 * 220.0).round() as u8;
        ui.painter().rect_filled(rect, 6.0, egui::Color32::from_black_alpha(bg_alpha));

        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("tool_palette_child").max_rect(rect));
        // 背景は画像上の固定の暗色。ライト時も文字が読めるよう、中身はダークの見た目に固定する。
        crate::ui_theme::force_dark_visuals(&mut child);

        // パレット全体を覆う土台のinteract。マス間・ヘッダー余白などどの個別ウィジェットにも
        // 拾われない隙間のクリック／右クリックが背面（画像側の全面クリック領域）へ抜けて
        // 旧来の右クリックメニューが開いてしまうのを防ぐ。マス等の個別interactは後から
        // 登録されるためそちらが優先され、この土台は隙間だけを握りつぶす形になる。
        child.interact(rect, child.id().with("tp_backstop"), egui::Sense::click().union(egui::Sense::drag()));

        // ── ヘッダー帯：LOCK／透過度／自動ハイドLOCK／サイズ／ドラッグハンドル／✕ ──
        let compact = self.tool_palette_header_compact();
        let mid_w = if compact { Self::TOOL_PALETTE_BTN_W } else { Self::TOOL_PALETTE_WIDE_BTN_W };
        let header_rect = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), Self::TOOL_PALETTE_HEADER_H));
        let lock_rect = egui::Rect::from_min_size(header_rect.min, egui::vec2(Self::TOOL_PALETTE_BTN_W, Self::TOOL_PALETTE_HEADER_H));
        let opacity_rect = egui::Rect::from_min_size(lock_rect.right_top(), egui::vec2(mid_w, Self::TOOL_PALETTE_HEADER_H));
        let auto_hide_lock_rect = egui::Rect::from_min_size(opacity_rect.right_top(), egui::vec2(Self::TOOL_PALETTE_BTN_W, Self::TOOL_PALETTE_HEADER_H));
        let size_rect = egui::Rect::from_min_size(auto_hide_lock_rect.right_top(), egui::vec2(mid_w, Self::TOOL_PALETTE_HEADER_H));
        let close_rect = egui::Rect::from_min_size(
            egui::pos2(header_rect.max.x - Self::TOOL_PALETTE_BTN_W, header_rect.min.y),
            egui::vec2(Self::TOOL_PALETTE_BTN_W, Self::TOOL_PALETTE_HEADER_H),
        );
        let drag_min_x = size_rect.max.x;
        let drag_max_x = close_rect.min.x;
        if drag_max_x > drag_min_x && !self.tool_palette.locked {
            let drag_rect = egui::Rect::from_min_max(
                egui::pos2(drag_min_x, header_rect.min.y),
                egui::pos2(drag_max_x, header_rect.max.y),
            );
            let drag_resp = child
                .interact(drag_rect, child.id().with("tp_drag"), egui::Sense::drag())
                .on_hover_text(lang.tool_palette_drag_hint());
            if drag_resp.dragged() {
                // 加算基準は生値ではなく表示中（クランプ済み）の左上。クランプ中に生値へ
                // 移動量が蓄積して、逆方向へ動かしても長く追従しなくなるのを防ぐ。
                // 寄せ先はドラッグ中は固定し、offsetだけ動かす（離したときに寄せ先を決め直す）。
                let moved = rect.min + drag_resp.drag_delta();
                self.tool_palette.set_top_left_keep_anchor(viewport, rect.size(), moved);
            }
            if drag_resp.drag_stopped() {
                self.tool_palette.reanchor_at(viewport, rect.size(), rect.min);
            }
        }

        // システムボタン群（LOCK/透過度/サイズ/✕）自体も背景と同じ透過度に合わせる。
        // ヘッダーにポインタが乗っている間だけ不透明に戻し、操作時に見失わないようにする。
        let header_opacity = if child.rect_contains_pointer(header_rect) {
            1.0
        } else {
            self.tool_palette.opacity_pct as f32 / 100.0
        };
        child.scope(|ui| {
            ui.set_opacity(header_opacity);

            let lock_resp = ui
                .put(lock_rect, egui::Button::new(if self.tool_palette.locked { "🔒" } else { "🔓" }))
                .on_hover_text(lang.tool_palette_lock_hint());
            if lock_resp.clicked() {
                self.tool_palette.locked = !self.tool_palette.locked;
            }
            let opacity_label = if compact { "%".to_string() } else { format!("{}%", self.tool_palette.opacity_pct) };
            let opacity_resp = ui
                .put(opacity_rect, egui::Button::new(opacity_label))
                .on_hover_text(lang.tool_palette_opacity_hint(self.tool_palette.opacity_pct));
            if opacity_resp.clicked() {
                let next = self.tool_palette.opacity_pct + 10;
                self.tool_palette.opacity_pct = if next > crate::tool_palette::OPACITY_CEILING_PCT {
                    crate::tool_palette::OPACITY_FLOOR_PCT
                } else {
                    next
                };
            }
            let auto_hide_lock_resp = ui
                .put(auto_hide_lock_rect, egui::Button::new(if self.tool_palette.auto_hide_locked { "🔒" } else { "🔓" }))
                .on_hover_text(if self.tool_palette.auto_hide_locked {
                    lang.tool_palette_auto_hide_on_hint()
                } else {
                    lang.tool_palette_auto_hide_off_hint()
                });
            if auto_hide_lock_resp.clicked() {
                self.tool_palette.auto_hide_locked = !self.tool_palette.auto_hide_locked;
            }
            let size_px = self.tool_palette.slot_size_px() as i32;
            let size_label = if compact { "S".to_string() } else { format!("{size_px}px") };
            let size_resp = ui
                .put(size_rect, egui::Button::new(size_label))
                .on_hover_text(lang.tool_palette_size_hint(size_px));
            if size_resp.clicked() {
                self.tool_palette.cycle_slot_size();
            }
            let close_resp = ui
                .put(close_rect, crate::ui_widgets::close_x_button(close_rect.size()))
                .on_hover_text(lang.tool_palette_close_hint());
            if close_resp.clicked() {
                self.tool_palette.visible = false;
            }
        });

        // ── 行編集ボタン列：ロック／−／＋。グリッド左側に縦置きで固定幅を確保する ──
        let row_btn_col_w = Self::TOOL_PALETTE_ROW_BTN_W + Self::TOOL_PALETTE_ROW_BTN_GAP;
        let grid_area_top = rect.min.y + Self::TOOL_PALETTE_HEADER_H + Self::TOOL_PALETTE_PAD;
        let grid_area_h = (rect.height() - Self::TOOL_PALETTE_HEADER_H - Self::TOOL_PALETTE_PAD * 2.0).max(0.0);
        let row_btn_h = ((grid_area_h - Self::TOOL_PALETTE_ROW_BTN_GAP * 2.0) / 3.0).max(12.0);
        let row_btn_x = rect.min.x + Self::TOOL_PALETTE_PAD;
        let row_lock_rect = egui::Rect::from_min_size(egui::pos2(row_btn_x, grid_area_top), egui::vec2(Self::TOOL_PALETTE_ROW_BTN_W, row_btn_h));
        let row_minus_rect = egui::Rect::from_min_size(
            egui::pos2(row_btn_x, row_lock_rect.max.y + Self::TOOL_PALETTE_ROW_BTN_GAP),
            egui::vec2(Self::TOOL_PALETTE_ROW_BTN_W, row_btn_h),
        );
        let row_plus_rect = egui::Rect::from_min_size(
            egui::pos2(row_btn_x, row_minus_rect.max.y + Self::TOOL_PALETTE_ROW_BTN_GAP),
            egui::vec2(Self::TOOL_PALETTE_ROW_BTN_W, row_btn_h),
        );
        child.scope(|ui| {
            ui.set_opacity(header_opacity);
            let lock_resp = ui
                .put(row_lock_rect, egui::Button::new(if self.tool_palette.row_edit_locked { "🔒" } else { "🔓" }))
                .on_hover_text(lang.tool_palette_row_edit_lock_hint());
            if lock_resp.clicked() {
                self.tool_palette.row_edit_locked = !self.tool_palette.row_edit_locked;
            }
            ui.add_enabled_ui(self.tool_palette.can_remove_row(), |ui| {
                let minus_resp = ui.put(row_minus_rect, egui::Button::new("−")).on_hover_text(lang.tool_palette_row_remove_hint());
                if minus_resp.clicked() {
                    self.tool_palette.remove_row();
                }
            });
            ui.add_enabled_ui(self.tool_palette.can_add_row(), |ui| {
                let plus_resp = ui.put(row_plus_rect, egui::Button::new("＋")).on_hover_text(lang.tool_palette_row_add_hint());
                if plus_resp.clicked() {
                    self.tool_palette.add_row();
                }
            });
        });

        // ── グリッド：GRID_COLS×visible_rows。空欄マスは右クリックでToggle型を登録する ──
        let slot = self.tool_palette.slot_size_px();
        let grid_origin = rect.min + egui::vec2(Self::TOOL_PALETTE_PAD + row_btn_col_w, Self::TOOL_PALETTE_HEADER_H + Self::TOOL_PALETTE_PAD);
        let mut any_menu_open = false;
        for row in 0..self.tool_palette.visible_rows {
            for col in 0..crate::tool_palette::GRID_COLS {
                let idx = row * crate::tool_palette::GRID_COLS + col;
                let slot_min = grid_origin + egui::vec2(
                    col as f32 * (slot + Self::TOOL_PALETTE_GAP),
                    row as f32 * (slot + Self::TOOL_PALETTE_GAP),
                );
                let slot_rect = egui::Rect::from_min_size(slot_min, egui::vec2(slot, slot));
                let content = self.tool_palette.slots[idx];
                let custom_label = self.tool_palette.custom_labels[idx].as_deref();
                let shortcut = if content == crate::tool_palette::PaletteSlotContent::Empty {
                    None
                } else {
                    keymap.palette_keyboard(&crate::tool_palette::slot_content_to_id(content))
                };
                let slot_resp = child
                    .interact(slot_rect, child.id().with(("tp_slot", idx)), egui::Sense::click())
                    .on_hover_text(Self::tool_palette_slot_hover_text(content, custom_label, shortcut, lang));

                if slot_resp.context_menu_opened() {
                    any_menu_open = true;
                }
                egui::Popup::context_menu(&slot_resp)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        if Self::draw_tool_palette_slot_menu(ui, &mut self.tool_palette.slots[idx], &mut self.tool_palette.custom_labels[idx], lang) {
                            self.tool_palette_key_assign_request = Some(idx);
                        }
                    });

                // 左クリック: Toggle型は即時実行してViewerConfigへ反映する
                // （既存のpoll_image_filter_changeが差分検知して再デコードをトリガーする）。
                // Dialog型はミニUIの展開/折りたたみをトグルする（同時に開けるのは1マス分）。
                if slot_resp.clicked() {
                    self.execute_tool_palette_slot(child.ctx(), idx, is_spread, step, total, cfg);
                }

                child.painter().rect_stroke(
                    slot_rect,
                    4.0,
                    egui::Stroke::new(1.0, egui::Color32::from_white_alpha(60)),
                    egui::StrokeKind::Inside,
                );
                let default_label = crate::tool_palette::default_label(content, lang);
                // カスタム名称: 未設定ならデフォルトラベル、空文字での確定は「何も表示しない」。
                let slot_label: Option<String> = default_label.and_then(|default| {
                    match &self.tool_palette.custom_labels[idx] {
                        Some(custom) if custom.is_empty() => None,
                        Some(custom) => Some(custom.clone()),
                        None => Some(default.to_string()),
                    }
                });
                const LABEL_PAD: f32 = 3.0;
                // ヘッダーボタンと同じ考え方：ホバー中だけ不透明に戻し、それ以外は設定透過率に従う。
                // 名称・ON/OFF表示の両方で共有する。
                let label_opacity_pct = if slot_resp.hovered() { 100 } else { self.tool_palette.opacity_pct };
                let label_alpha = (label_opacity_pct as f32 / 100.0 * 255.0).round() as u8;
                if let Some(label) = slot_label {
                    let font_size = (slot * 0.28).clamp(8.0, 14.0);
                    let label_color = egui::Color32::from_white_alpha(label_alpha);
                    let galley = child.painter().layout_no_wrap(
                        label,
                        egui::FontId::proportional(font_size),
                        label_color,
                    );
                    let text_pos = slot_rect.min + egui::vec2(LABEL_PAD, LABEL_PAD);
                    child.painter().with_clip_rect(slot_rect).galley(text_pos, galley, label_color);
                }
                // Toggle型のみ：名称の下側にON/OFFを色分けして明示する。
                if let crate::tool_palette::PaletteSlotContent::Toggle(kind) = content {
                    let on = (crate::tool_palette::find_toggle_def(kind).get)(cfg);
                    let (r, g, b) = if on { (80, 220, 120) } else { (170, 170, 170) };
                    let state_color = egui::Color32::from_rgba_unmultiplied(r, g, b, label_alpha);
                    let state_font_size = (slot * 0.24).clamp(7.0, 12.0);
                    let state_galley = child.painter().layout_no_wrap(
                        if on { "ON".to_string() } else { "OFF".to_string() },
                        egui::FontId::proportional(state_font_size),
                        state_color,
                    );
                    let state_pos = egui::pos2(
                        slot_rect.center().x - state_galley.size().x / 2.0,
                        slot_rect.max.y - state_galley.size().y - LABEL_PAD,
                    );
                    child.painter().with_clip_rect(slot_rect).galley(state_pos, state_galley, state_color);
                }
                // Action型のみ：マス中央に矢印グリフを大きく表示する。
                // SlideshowToggleのみ現在の再生状態に応じてグリフ自体を切り替える
                // （再生中は□＝停止操作、停止中は▷＝再生操作を示す）。
                if let crate::tool_palette::PaletteSlotContent::Action(kind) = content {
                    let glyph_str = if kind == crate::tool_palette::ActionKind::SlideshowToggle {
                        if self.is_slideshow_active() { "□" } else { "▷" }
                    } else {
                        kind.glyph()
                    };
                    let glyph_color = egui::Color32::from_white_alpha(label_alpha);
                    let glyph_font_size = (slot * 0.4).clamp(12.0, 28.0);
                    let glyph_galley = child.painter().layout_no_wrap(
                        glyph_str.to_string(),
                        egui::FontId::proportional(glyph_font_size),
                        glyph_color,
                    );
                    let glyph_pos = slot_rect.center() - glyph_galley.size() / 2.0;
                    child.painter().with_clip_rect(slot_rect).galley(glyph_pos, glyph_galley, glyph_color);
                }
                // 状態を持つAction（ToggleFullscreen/SlideshowToggle）のみ：Toggle型と同じ
                // 見た目で現在のON/OFFを色分け表示する。SlideshowToggleは右クリックメニュー等
                // 他導線からの起動/停止もここでViewerState側の実値を読むだけで追従する
                // （ポーリングではなく、既存の再描画タイミングに乗るだけ）。
                let stateful_action_on = match content {
                    crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::ToggleFullscreen) => {
                        Some(cfg.fullscreen)
                    }
                    crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::SlideshowToggle) => {
                        Some(self.is_slideshow_active())
                    }
                    _ => None,
                };
                // サムネバー切替：現在の配置（TOP/BOTTOM/LEFT/RIGHT、または OFF）を文字で表示する。
                // OFF のみ灰色、表示中は緑（ON/OFF 表示と同じ配色）。
                if content == crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::CycleThumbbar) {
                    let on = cfg.thumbbar_pos != ThumbbarPos::None;
                    let (r, g, b) = if on { (80, 220, 120) } else { (170, 170, 170) };
                    let state_color = egui::Color32::from_rgba_unmultiplied(r, g, b, label_alpha);
                    let state_font_size = (slot * 0.24).clamp(7.0, 12.0);
                    let state_galley = child.painter().layout_no_wrap(
                        lang.tool_palette_thumbbar_state(cfg.thumbbar_pos).to_string(),
                        egui::FontId::proportional(state_font_size),
                        state_color,
                    );
                    let state_pos = egui::pos2(
                        slot_rect.center().x - state_galley.size().x / 2.0,
                        slot_rect.max.y - state_galley.size().y - LABEL_PAD,
                    );
                    child.painter().with_clip_rect(slot_rect).galley(state_pos, state_galley, state_color);
                }
                if let Some(on) = stateful_action_on {
                    let (r, g, b) = if on { (80, 220, 120) } else { (170, 170, 170) };
                    let state_color = egui::Color32::from_rgba_unmultiplied(r, g, b, label_alpha);
                    let state_font_size = (slot * 0.24).clamp(7.0, 12.0);
                    let state_galley = child.painter().layout_no_wrap(
                        if on { "ON".to_string() } else { "OFF".to_string() },
                        egui::FontId::proportional(state_font_size),
                        state_color,
                    );
                    let state_pos = egui::pos2(
                        slot_rect.center().x - state_galley.size().x / 2.0,
                        slot_rect.max.y - state_galley.size().y - LABEL_PAD,
                    );
                    child.painter().with_clip_rect(slot_rect).galley(state_pos, state_galley, state_color);
                }
                if self.tool_palette_open_dialog == Some(idx) {
                    child.painter().rect_filled(slot_rect, 4.0, egui::Color32::from_white_alpha(30));
                }
            }
        }
        self.tool_palette_menu_open = any_menu_open;

        // ── 展開中のDialog型ミニUI：パレット本体の直下に、Dialog自身が申告したサイズで表示 ──
        if let Some(open_idx) = self.tool_palette_open_dialog {
            if let crate::tool_palette::PaletteSlotContent::Dialog(kind) = self.tool_palette.slots[open_idx] {
                let dialog_rect = self.tool_palette_dialog_rect(rect, viewport, kind);
                ui.painter().rect_filled(dialog_rect, 6.0, egui::Color32::from_black_alpha(230));
                let mut dialog_child = ui.new_child(
                    egui::UiBuilder::new().id_salt("tool_palette_dialog_child").max_rect(dialog_rect.shrink(Self::TOOL_PALETTE_PAD)),
                );
                crate::ui_theme::force_dark_visuals(&mut dialog_child);
                let mut dialog = crate::tool_palette::create_dialog(kind);

                const CLOSE_BTN_W: f32 = 20.0;
                dialog_child.horizontal(|ui| {
                    ui.label(dialog.title(lang));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(crate::ui_widgets::close_x_button(egui::vec2(CLOSE_BTN_W, CLOSE_BTN_W)))
                            .on_hover_text(lang.tool_palette_dialog_close())
                            .clicked()
                        {
                            self.tool_palette_open_dialog = None;
                        }
                    });
                });
                dialog_child.separator();
                // 閉じるボタンで tool_palette_open_dialog が None になった後もこのフレームの
                // 残りは描画し続けて問題ない（次フレームで dialog_rect ごと消える）。
                dialog.render(&mut dialog_child, cfg);
            } else {
                // 登録内容が右クリックメニューで変更された等でDialogでなくなった場合は自動で閉じる。
                self.tool_palette_open_dialog = None;
            }
        }
    }

    /// 展開中のDialog型ミニUIの矩形。表示位置はパレット本体の直下のまま、サイズは
    /// ツールボックス幅に引っ張られずDialog自身の preferred_size を使う。viewport内に
    /// 収まるようクランプする（画面外へのはみ出し対策。パレット本体との重なりが起きても
    /// 右上のXボタンでいつでも閉じられる）。
    fn tool_palette_dialog_rect(&self, palette_rect: egui::Rect, viewport: egui::Rect, kind: crate::tool_palette::DialogKind) -> egui::Rect {
        let size = crate::tool_palette::create_dialog(kind).preferred_size();
        let anchor = palette_rect.left_bottom() + egui::vec2(0.0, Self::TOOL_PALETTE_GAP);
        let max_x = (viewport.max.x - size.x).max(viewport.min.x);
        let max_y = (viewport.max.y - size.y).max(viewport.min.y);
        let clamped_min = egui::pos2(anchor.x.clamp(viewport.min.x, max_x), anchor.y.clamp(viewport.min.y, max_y));
        egui::Rect::from_min_size(clamped_min, size)
    }

    /// ツールパレットのマスにマウスを乗せたときのヒント文言。
    fn tool_palette_slot_hover_text(
        content: crate::tool_palette::PaletteSlotContent,
        custom_label: Option<&str>,
        shortcut: Option<crate::keymap::KeyCombo>,
        lang: crate::i18n::Lang,
    ) -> String {
        use crate::tool_palette::PaletteSlotContent;
        match content {
            PaletteSlotContent::Empty => lang.tool_palette_slot_empty_hint().to_string(),
            PaletteSlotContent::Toggle(kind) => {
                let name = custom_label.unwrap_or_else(|| (crate::tool_palette::find_toggle_def(kind).label)(lang));
                Self::tool_palette_slot_hover_body(name, shortcut, lang)
            }
            PaletteSlotContent::Dialog(kind) => {
                let name = custom_label.unwrap_or_else(|| crate::tool_palette::create_dialog(kind).title(lang));
                Self::tool_palette_slot_hover_body(name, shortcut, lang)
            }
            PaletteSlotContent::Action(kind) => {
                let name = custom_label.unwrap_or_else(|| kind.label(lang));
                Self::tool_palette_slot_hover_body(name, shortcut, lang)
            }
        }
    }

    fn tool_palette_slot_hover_body(name: &str, shortcut: Option<crate::keymap::KeyCombo>, lang: crate::i18n::Lang) -> String {
        let shortcut_text = shortcut
            .map(crate::tool_palette::key_assign::combo_display)
            .unwrap_or_else(|| lang.tool_palette_slot_shortcut_none().to_string());
        format!(
            "{}{}\n{}{}\n{}",
            lang.tool_palette_slot_hover_name_label(),
            name,
            lang.tool_palette_slot_hover_shortcut_label(),
            shortcut_text,
            lang.tool_palette_slot_hover_change_hint(),
        )
    }

    /// マス毎のカスタム名称入力欄の文字数ソフト上限（見た目のはみ出し抑制用の目安）。
    const TOOL_PALETTE_LABEL_CHAR_LIMIT: usize = 8;

    /// マス右クリックの登録メニュー。先頭に名称変更（サブメニュー内TextEdit）、続けて
    /// ALL_CATEGORIES を走査してカテゴリ→項目の1段サブメニューを並べる（データ駆動：新規種の
    /// 追加時はtool_palette/category.rsのitemsに足すだけで、メニュー側の変更は不要）。
    /// ツールパレットのマス idx を実行する（左クリック・割り当てキー共通）。
    /// Toggle型は即時実行してViewerConfigへ反映する（既存のpoll_image_filter_changeが
    /// 差分検知して再デコードをトリガーする）。Dialog型はミニUIの展開/折りたたみをトグルする
    /// （同時に開けるのは1マス分）。キーから開いた場合に備え、パレット非表示なら表示に戻す。
    fn execute_tool_palette_slot(&mut self, ctx: &egui::Context, idx: usize, is_spread: bool, step: i32, total: usize, cfg: &mut ViewerConfig) {
        let content = self.tool_palette.slots[idx];
        match content {
            crate::tool_palette::PaletteSlotContent::Toggle(kind) => {
                crate::tool_palette::execute_toggle(cfg, kind);
            }
            crate::tool_palette::PaletteSlotContent::Dialog(_) => {
                self.tool_palette.visible = true;
                self.tool_palette_open_dialog = if self.tool_palette_open_dialog == Some(idx) {
                    None
                } else {
                    Some(idx)
                };
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::NextPage) => {
                self.advance_page(step, total as i32);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::PrevPage) => {
                self.retreat_page(is_spread, step);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::OpenFolder) => {
                let target = if self.archive_path.is_dir() {
                    self.archive_path.clone()
                } else {
                    self.archive_path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| self.archive_path.clone())
                };
                crate::translate::open_in_file_manager(&target);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::ToggleFullscreen) => {
                Self::toggle_fullscreen(ctx, cfg);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::SlideshowToggle) => {
                self.toggle_slideshow();
            }
            // コマ送り/コマ戻し。コマモードがOFFの間（拡大表示外を含む）は何もしない。
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::KomaNext) => {
                if cfg.koma_on && self.magnifier_view.is_some() {
                    self.koma_step(true, is_spread, step, total as i32);
                }
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::KomaPrev) => {
                if cfg.koma_on && self.magnifier_view.is_some() {
                    self.koma_step(false, is_spread, step, total as i32);
                }
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::FileNavPrev) => {
                self.palette_nav_request = Some(ViewerNav::PrevFile);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::FileNavNext) => {
                self.palette_nav_request = Some(ViewerNav::NextFile);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::JumpFirstPage) => {
                self.jump_to_first_page(is_spread, total as i32);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::JumpLastPage) => {
                self.jump_to_last_page(is_spread, step, total as i32);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::ToggleZoomActual) => {
                self.toggle_zoom_actual(cfg);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::CyclePageMode) => {
                let next = self.page_mode.next();
                self.set_page_mode_and_toast(next, cfg);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::CycleSpreadOffset) => {
                if is_spread {
                    self.cycle_spread_offset_and_toast();
                }
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::ApplySlot1) => {
                self.apply_window_slot_and_toast(ctx, 0);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::ApplySlot2) => {
                self.apply_window_slot_and_toast(ctx, 1);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::ApplySlot3) => {
                self.apply_window_slot_and_toast(ctx, 2);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::ApplySlot4) => {
                self.apply_window_slot_and_toast(ctx, 3);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::CycleThumbbar) => {
                self.cycle_thumbbar_pos(ctx, cfg);
            }
            crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::CycleApplySlot) => {
                self.cycle_apply_slot_and_toast(ctx);
            }
            crate::tool_palette::PaletteSlotContent::Empty => {}
        }
    }

    /// 戻り値: true =「キー割当」が押された（ダイアログは呼び出し側が開く）。
    fn draw_tool_palette_slot_menu(ui: &mut egui::Ui, content: &mut crate::tool_palette::PaletteSlotContent, custom_label: &mut Option<String>, lang: crate::i18n::Lang) -> bool {
        let mut key_assign_requested = false;
        use crate::tool_palette::PaletteSlotContent;
        ui.set_min_width(140.0);

        let has_content = !matches!(content, PaletteSlotContent::Empty);
        ui.add_enabled_ui(has_content, |ui| {
            ui.menu_button(lang.tool_palette_rename_menu_label(), |ui| {
                let draft_id = ui.id().with("tp_rename_draft");
                let mut draft = ui.data_mut(|d| d.get_temp::<String>(draft_id))
                    .unwrap_or_else(|| custom_label.clone().unwrap_or_default());
                ui.add(
                    egui::TextEdit::singleline(&mut draft)
                        .char_limit(Self::TOOL_PALETTE_LABEL_CHAR_LIMIT)
                        .hint_text(lang.tool_palette_rename_hint_text()),
                );
                ui.data_mut(|d| d.insert_temp(draft_id, draft.clone()));
                ui.horizontal(|ui| {
                    if ui.button(lang.tool_palette_rename_ok()).clicked() {
                        *custom_label = Some(draft);
                        ui.data_mut(|d| d.remove_temp::<String>(draft_id));
                        ui.close();
                    }
                    if ui.button(lang.tool_palette_rename_cancel()).clicked() {
                        ui.data_mut(|d| d.remove_temp::<String>(draft_id));
                        ui.close();
                    }
                });
            });
            if ui.button(lang.tool_palette_key_assign_menu_label()).clicked() {
                key_assign_requested = true;
                ui.close();
            }
        });
        ui.separator();

        if !matches!(content, PaletteSlotContent::Empty) {
            if ui.button(lang.tool_palette_slot_clear_label()).clicked() {
                *content = PaletteSlotContent::Empty;
                *custom_label = None;
                ui.close();
            }
            ui.separator();
        }
        for category in crate::tool_palette::ALL_CATEGORIES {
            ui.menu_button(category.label(lang), |ui| {
                ui.set_min_width(140.0);
                for &item in category.items() {
                    let label = match item {
                        PaletteSlotContent::Toggle(k) => (crate::tool_palette::find_toggle_def(k).label)(lang),
                        PaletteSlotContent::Dialog(k) => crate::tool_palette::create_dialog(k).title(lang),
                        PaletteSlotContent::Action(k) => k.label(lang),
                        PaletteSlotContent::Empty => continue,
                    };
                    let checked = *content == item;
                    if ui.selectable_label(checked, label).clicked() {
                        if !checked { *custom_label = None; }
                        *content = item;
                        ui.close();
                    }
                }
            });
        }
        key_assign_requested
    }

    /// キー割当ダイアログ用の機能名。パレット上のマスならカスタム名（空文字は既定名に読み替え）、
    /// 置かれていなければ既定名。
    fn tool_palette_function_name(&self, id: &str, lang: crate::i18n::Lang) -> String {
        let content = crate::tool_palette::slot_content_from_id(id);
        let default = crate::tool_palette::default_label(content, lang).unwrap_or(id);
        let custom = self.tool_palette.slots.iter()
            .position(|&c| c != crate::tool_palette::PaletteSlotContent::Empty && c == content)
            .and_then(|idx| self.tool_palette.custom_labels[idx].clone())
            .filter(|l| !l.is_empty());
        custom.unwrap_or_else(|| default.to_string())
    }

    /// キー割当ダイアログを開く要求を処理し、表示中なら1フレーム描く。
    /// 戻り値は確定した割り当て（機能ID, 新しいキー。None = 割当解除）。
    fn draw_tool_palette_key_assign(&mut self, ctx: &egui::Context, keymap: &Keymap) -> Option<(String, Option<crate::keymap::KeyCombo>)> {
        use crate::tool_palette::KeyAssignOutcome;
        let lang = crate::i18n::t();
        if let Some(idx) = self.tool_palette_key_assign_request.take() {
            let content = self.tool_palette.slots[idx];
            if content != crate::tool_palette::PaletteSlotContent::Empty {
                let id = crate::tool_palette::slot_content_to_id(content);
                let name = self.tool_palette_function_name(&id, lang);
                let current = keymap.palette_keyboard(&id);
                self.tool_palette_key_assign = Some(crate::tool_palette::KeyAssignDialog::new(id, name, current));
            }
        }
        let mut dialog = self.tool_palette_key_assign.take()?;
        let outcome = crate::tool_palette::key_assign::show(ctx, &mut dialog, keymap, lang, |owner| match owner {
            crate::keymap::ViewerKeyOwner::Reader(a) => a.display_name().to_string(),
            crate::keymap::ViewerKeyOwner::Palette(id) => self.tool_palette_function_name(id, lang),
        });
        match outcome {
            KeyAssignOutcome::Open => {
                self.tool_palette_key_assign = Some(dialog);
                None
            }
            KeyAssignOutcome::Close => None,
            KeyAssignOutcome::Save(kb) => Some((dialog.id, kb)),
        }
    }

    fn draw_central_panel(
        &mut self,
        ui: &mut egui::Ui,
        frame: &RenderFrame,
        input: &FrameInput,
        is_spread: bool,
        step: i32,
        total: usize,
        cfg: &mut ViewerConfig,
        keymap: &Keymap,
    ) -> (bool, bool) {
        let mut double_clicked = false;
        let mut single_clicked = false;
        egui::CentralPanel::default().show(ui, |ui| {
            let clip   = ui.clip_rect();
            let avail  = ui.available_size();
            let origin = ui.cursor().left_top();

            // ── ツールパレット：矩形計算とクリックガード判定 ─────────────────────
            // パレット上のクリック／ドラッグを背面（画像・ページ送りゾーン）へ伝えない
            // ため、ポインタがパレット矩形内にある間は背面向けの入力をここで握りつぶす。
            let viewport_rect = egui::Rect::from_min_size(origin, avail);
            // 評価オーバーレイ（最終ページ表示中のみ）。帯の上のクリック・ホバーは背面へ伝えない。
            let rating_rect = crate::rating_overlay::overlay_visible(
                cfg.rating_overlay_enabled,
                self.is_raw_file || self.is_virtual_book,
                self.rating_overlay_dismissed,
                !self.can_advance_page(step, total as i32),
                total,
            )
            .then(|| crate::rating_overlay::band_rect(viewport_rect));
            let pointer_in_rating = input.hover_pos.is_some_and(|p| rating_rect.is_some_and(|r| r.contains(p)));
            self.push_palette_below_overlay_menubar(viewport_rect);
            let palette_rect = self.tool_palette_rect(viewport_rect);
            let dialog_rect = self.tool_palette_open_dialog.and_then(|open_idx| {
                let pr = palette_rect?;
                match self.tool_palette.slots[open_idx] {
                    crate::tool_palette::PaletteSlotContent::Dialog(kind) => {
                        Some(self.tool_palette_dialog_rect(pr, viewport_rect, kind))
                    }
                    _ => None,
                }
            });
            // マス右クリックメニュー展開中は、ポインタがパレット矩形の外に出ていても
            // パレット内扱いにする（自動ハイドタイマー停止／ページ送り等へのクリック非伝播）。
            let pointer_in_palette = input.hover_pos.is_some_and(|p| {
                palette_rect.is_some_and(|r| r.contains(p)) || dialog_rect.is_some_and(|r| r.contains(p))
            }) || self.tool_palette_menu_open;
            self.tick_tool_palette_auto_hide(ui.ctx(), input.time, pointer_in_palette);

            // ── 左エントリリスト：ホバーでの表示判定（オーバーレイ。サムネバーより先に判定＝リスト優先） ──
            let entry_list_rect = self.update_entry_list_visibility(ui.ctx(), input.hover_pos, viewport_rect);
            let pointer_in_entry_list = entry_list_rect.zip(input.hover_pos).is_some_and(|(r, p)| r.contains(p));

            // ── サムネバー：ポインター侵入トリガーの表示判定 ─────────────────────
            // 出ている間、バー上のクリック・ホバーは背面（画像・ページ送りゾーン）へ伝えない。
            // 基準は `clip`（余白を含むパネル全体）。`viewport_rect` は CentralPanel の内側余白(8px)を引いた領域で、
            // それを基準にすると画面端から浮いてしまい、その隙間でホイールがページ送りになる／メニューが出てしまう。
            let thumbbar_rect = self.update_thumbbar_visibility(cfg, clip, input.hover_pos, ui.ctx());
            let pointer_in_thumbbar = thumbbar_rect.zip(input.hover_pos).is_some_and(|(r, p)| r.contains(p));

            // ── 虫眼鏡：ホイール拡縮（ポインタ基準）とスライダーバー ────────────────────
            // パレット上のホイールは握りつぶす。バー上のホイールは表示中心基準で拡縮する。
            // バーはモードON中は（非表示でも）常にイベントを吸収し、ホバーで再表示される。
            let bar_rects = frame.magnifier.then(|| cfg.magnifier.bar.resolve(viewport_rect, true));
            let pointer_in_bar = bar_rects.zip(input.hover_pos).is_some_and(|(b, p)| {
                b.total.expand(crate::magnifier::BAR_HOVER_SLOP).contains(p)
            });
            if frame.magnifier {
                let anchor = if pointer_in_palette || self.file_detail_dialog.is_some() {
                    None
                } else if pointer_in_bar {
                    Some(viewport_rect.center())
                } else {
                    input.hover_pos
                };
                let target = self.magnifier_target(frame);
                self.update_magnifier(viewport_rect, target, anchor, input.wheel_notches, input.wheel_scroll_px, &mut cfg.magnifier, cfg.koma_on, cfg.fit_mode, input.time);
                let scale_before_bar = self.magnifier_view.map(|v| v.scale);
                let view_before_bar = self.magnifier_view;
                if let Some(bar) = bar_rects
                    && self.draw_magnifier_bar(ui.ctx(), viewport_rect, target, &bar, pointer_in_bar, input.wheel_notches != 0.0, input.time, &mut cfg.magnifier)
                {
                    // モード終了ボタン。次フレームで非アクティブ側の後始末（倍率の破棄など）が走る。
                    cfg.magnifier_on = false;
                    ui.ctx().request_repaint();
                }
                // コマ移動のアニメーション中は、スライダーの拡縮も完了まで受け付けない（ビューを元に戻す）。
                if self.koma_tween.is_some() {
                    self.magnifier_view = view_before_bar;
                    ui.ctx().request_repaint();
                }
                // スライダーでの拡縮は、コマモード中なら基準倍率の更新になる。
                if cfg.koma_on
                    && let (Some(v), Some(t)) = (self.magnifier_view, target)
                    && Some(v.scale) != scale_before_bar
                {
                    // 基準倍率は選んだ倍率（縮小前）。表示する倍率は、自動縮小を査定した値へ寄せる。
                    let vp = viewport_rect.size();
                    self.update_koma_base(&mut cfg.magnifier, v.scale, t.img.y, vp.y);
                    let range = cfg.magnifier.scale_range(crate::magnifier::fit_scale(vp, t.img));
                    let assessed = koma_assessed_scale(&cfg.magnifier, v.scale, scale_before_bar, t.img, vp, range);
                    if assessed != v.scale {
                        self.magnifier_view = Some(crate::magnifier::zoom_about(v, vp / 2.0, vp, t.img, assessed));
                        self.magnifier_offset_dirty = true;
                    }
                }
                // 次のページ送りへ引き継ぐ倍率（フィット相対）。スライダーでの操作も含めて毎フレーム更新する。
                if let (Some(v), Some(t)) = (self.magnifier_view, target) {
                    self.magnifier_carry_rel = Some(v.scale / crate::magnifier::fit_scale(viewport_rect.size(), t.img));
                }
            } else {
                self.magnifier_view = None;
                self.magnifier_bar_active_at = None;
                self.koma_was_on = false;
                self.koma_geom = None;
                // テクスチャ待ちなどで一時的に非アクティブなだけなら、引き継ぎ状態は残す。
                if !cfg.magnifier_on {
                    self.magnifier_key = None;
                    self.magnifier_carry_rel = None;
                }
            }

            // ── 虫眼鏡カーソル ─────────────────────────────────────────────────────
            // 画像領域の上だけ（パレット・バー・メニュー等の別レイヤー上では通常のカーソルのまま）。
            // ビットマップは標準アイコンより優先されるため、この条件が必須。
            // layer_id_at は Area/Window/ポップアップだけを返す（背景のパネルは None）。
            if frame.magnifier
                && input.hover_pos.is_some_and(|p| {
                    viewport_rect.contains(p)
                        && !pointer_in_palette
                        && !pointer_in_bar
                        && ui.ctx().layer_id_at(p).is_none_or(|layer| layer == ui.layer_id())
                })
            {
                let image = self.magnifier_cursor_image(ui.ctx().pixels_per_point());
                ui.ctx().output_mut(|o| o.cursor_image = Some(image));
            }

            // ── 左右端ページ送りゾーン ───────────────────────────────────────────
            let edge_ctx = ui.ctx().clone();
            let guarded_hover = if pointer_in_palette || pointer_in_bar || pointer_in_rating || pointer_in_thumbbar || pointer_in_entry_list { None } else { input.hover_pos };
            let guarded_primary_clicked = input.primary_clicked && !pointer_in_palette && !pointer_in_bar && !pointer_in_rating && !pointer_in_thumbbar && !pointer_in_entry_list;
            self.handle_edge_turn(&edge_ctx, clip, guarded_hover, guarded_primary_clicked, is_spread, step, total, input.time, cfg.thumbbar_pos);
            self.draw_edge_turn_marker(&edge_ctx, clip);
            let title_shown = self.tick_title_band(&edge_ctx, input.time, input.hover_pos, input.viewport_rect, clip);
            self.title_band_shown = title_shown;
            if title_shown {
                self.draw_title_band(&edge_ctx, clip);
            }

            if !frame.animating || frame.zoom_actual || frame.magnifier {
                // ── 通常レンダリング ──────────────────────────────────────────
                match frame.page_mode {
                    PageMode::Single => {
                        self.render_single(ui, &frame.tex_lo, frame.zoom_actual, frame.rotation_angle, &mut double_clicked, &mut single_clicked);
                    }
                    PageMode::SpreadLeft => {
                        self.render_spread(ui, &frame.tex_lo, &frame.tex_hi, self.spread_lo(), self.spread_lo() + 1, frame.monitor, frame.rotation_angle, frame.zoom_actual, &mut double_clicked, &mut single_clicked);
                    }
                    PageMode::SpreadRight => {
                        self.render_spread(ui, &frame.tex_hi, &frame.tex_lo, self.spread_lo() + 1, self.spread_lo(), frame.monitor, frame.rotation_angle, frame.zoom_actual, &mut double_clicked, &mut single_clicked);
                    }
                }
                self.paint_failed_pages(ui.painter(), frame, viewport_rect, rating_rect);
                // ツールパレットのマス右クリックメニュー展開中の外側クリックは、
                // メニューを閉じる操作として消費し画像クリックへ伝播させない。
                if self.tool_palette_menu_open {
                    double_clicked = false;
                    single_clicked = false;
                }
            } else {
                // ── スライドアニメーション ────────────────────────────────────
                let full_rect = egui::Rect::from_min_size(origin, avail);
                let resp = ui.allocate_rect(full_rect, egui::Sense::click());
                // コンテキストメニュー表示中の外側クリックはメニューを閉じる操作として
                // 消費し、ページ送り（single/double_clicked）へは伝播させない。
                let menu_open = resp.context_menu_opened() || self.tool_palette_menu_open;
                if !menu_open {
                    if resp.double_clicked() { double_clicked = true; }
                    if resp.clicked() && !resp.double_clicked() { single_clicked = true; }
                }
                if resp.secondary_clicked() && !self.tool_palette_menu_open {
                    let target = match frame.page_mode {
                        PageMode::Single => Some(self.spread_lo()),
                        PageMode::SpreadLeft => resp.interact_pointer_pos().and_then(|pos| {
                            self.thumbnail_target_for_spread(
                                pos,
                                full_rect,
                                &frame.tex_lo,
                                &frame.tex_hi,
                                self.spread_lo(),
                                self.spread_lo() + 1,
                                frame.monitor,
                                frame.rotation_angle,
                            )
                        }),
                        PageMode::SpreadRight => resp.interact_pointer_pos().and_then(|pos| {
                            self.thumbnail_target_for_spread(
                                pos,
                                full_rect,
                                &frame.tex_hi,
                                &frame.tex_lo,
                                self.spread_lo() + 1,
                                self.spread_lo(),
                                frame.monitor,
                                frame.rotation_angle,
                            )
                        }),
                    };
                    self.set_thumbnail_context(target);
                }
                let toggle_enabled = self.spread_save_toggle_enabled();
                let toggle_on = self.spread_save_toggle_on();
                let overwrite_enabled = self.spread_overwrite_enabled();
                let sort_toggle_enabled = self.sort_save_toggle_enabled();
                let sort_toggle_on = self.sort_save_toggle_on();
        let bookmark_toggle_enabled = self.bookmark_save_toggle_enabled();
        let bookmark_toggle_on = self.bookmark_save_toggle_on();
                let sort_changed = self.sort_save_changed();
                let current_sort = self.current_sort_snapshot();
                let thumbnail_target = self.thumbnail_context_entry.as_ref();
                let saved_thumbnail_selection = self.saved_thumbnail_selection.as_ref();
                let saved_thumbnail_display = self.saved_thumbnail_display_name();
                let slideshow_active = self.is_slideshow_active();
                let blc_active = self.is_blc_active();
                let action = &mut self.pending_spread_action;
                let sort_action = &mut self.pending_sort_action;
                let bookmark_action = &mut self.pending_bookmark_action;
                let thumbnail_action = &mut self.pending_thumbnail_action;
                let favorite_add = &mut self.pending_favorite_add;
                let open_file_detail = &mut self.pending_open_file_detail;
                let slideshow_toggle = &mut self.pending_slideshow_toggle;
                let blc_toggle = &mut self.pending_blc_toggle;
                egui::Popup::context_menu(&resp)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| Self::spread_save_context_menu(ui, self.is_virtual_book, toggle_enabled, toggle_on, overwrite_enabled, action, sort_toggle_enabled, sort_toggle_on, sort_changed, current_sort, sort_action, bookmark_toggle_enabled, bookmark_toggle_on, bookmark_action, thumbnail_target, saved_thumbnail_selection, saved_thumbnail_display.as_deref(), thumbnail_action, favorite_add, open_file_detail, slideshow_active, slideshow_toggle, blc_active, blc_toggle));

                let painter = ui.painter().with_clip_rect(clip);

                if frame.transition_kind == TransitionKind::CrossFade {
                    // クロスフェード：旧・新ページをそれぞれ自然な位置に固定描画し、
                    // 新ページ側だけアルファをtで持ち上げる（位置移動は無し）。
                    // GPU側のアルファブレンドのみで済ませ、CPU側のピクセル合成は行わない。
                    let new_alpha = (frame.t.clamp(0.0, 1.0) * 255.0).round() as u8;
                    match frame.page_mode {
                        PageMode::Single => {
                            // 大→小で新ページ矩形の外にはみ出す旧ページの縁は、t=1で急に
                            // 消えないよう 1-t でフェードアウトさせる。旧全体を薄く描いた上に、
                            // 新矩形内だけ旧を不透明で描き直す（帯分割しないので継ぎ目が出ない）。
                            let rect_old = Self::single_fit_rect(avail, origin, &frame.prev_tex_lo);
                            let rect_new = Self::single_fit_rect(avail, origin, &frame.tex_lo);
                            if rect_new.is_positive() {
                                Self::paint_page_alpha(&painter, &frame.prev_tex_lo, rect_old, 255 - new_alpha);
                                let inner = painter.with_clip_rect(painter.clip_rect().intersect(rect_new));
                                Self::paint_page_alpha(&inner, &frame.prev_tex_lo, rect_old, 255);
                            } else {
                                Self::paint_page_alpha(&painter, &frame.prev_tex_lo, rect_old, 255);
                            }
                            Self::paint_page_alpha(&painter, &frame.tex_lo, rect_new, new_alpha);
                        }
                        PageMode::SpreadLeft => {
                            let (rl, rr) = Self::spread_rects(avail, origin, &frame.prev_tex_lo, &frame.prev_tex_hi, frame.monitor);
                            Self::paint_page_alpha(&painter, &frame.prev_tex_lo, rl, 255);
                            Self::paint_page_alpha(&painter, &frame.prev_tex_hi, rr, 255);
                            let (rl, rr) = Self::spread_rects(avail, origin, &frame.tex_lo, &frame.tex_hi, frame.monitor);
                            Self::paint_page_alpha(&painter, &frame.tex_lo, rl, new_alpha);
                            Self::paint_page_alpha(&painter, &frame.tex_hi, rr, new_alpha);
                        }
                        PageMode::SpreadRight => {
                            let (rl, rr) = Self::spread_rects(avail, origin, &frame.prev_tex_hi, &frame.prev_tex_lo, frame.monitor);
                            Self::paint_page_alpha(&painter, &frame.prev_tex_hi, rl, 255);
                            Self::paint_page_alpha(&painter, &frame.prev_tex_lo, rr, 255);
                            let (rl, rr) = Self::spread_rects(avail, origin, &frame.tex_hi, &frame.tex_lo, frame.monitor);
                            Self::paint_page_alpha(&painter, &frame.tex_hi, rl, new_alpha);
                            Self::paint_page_alpha(&painter, &frame.tex_lo, rr, new_alpha);
                        }
                    }
                } else if frame.transition_kind == TransitionKind::ClockwiseWipe {
                    // 時計回りワイプ：旧ページを不透明固定描画した上に、新ページを時計12時
                    // 起点・時計回りの扇形で重ね描きする（境界にフェザー付き）。見開きは
                    // 左右それぞれ独立した扇（同じt）で揃えて描く。
                    match frame.page_mode {
                        PageMode::Single => {
                            // 大→小で新ページ矩形の外にはみ出す旧ページの縁は、新ページと同じ
                            // 扇（新矩形中心）で削っていく。旧の未掃引部分を描いた上に、新矩形内
                            // だけ旧を不透明で描き直し、最後に新ページの扇を重ねる。
                            let rect_old = Self::single_fit_rect(avail, origin, &frame.prev_tex_lo);
                            let rect_new = Self::single_fit_rect(avail, origin, &frame.tex_lo);
                            if rect_new.is_positive() {
                                Self::paint_clockwise_wipe_remainder(&painter, &frame.prev_tex_lo, rect_old, rect_new.center(), frame.t);
                                let inner = painter.with_clip_rect(painter.clip_rect().intersect(rect_new));
                                Self::paint_page_alpha(&inner, &frame.prev_tex_lo, rect_old, 255);
                            } else {
                                Self::paint_page_alpha(&painter, &frame.prev_tex_lo, rect_old, 255);
                            }
                            Self::paint_clockwise_wipe_overlay(&painter, &frame.tex_lo, rect_new, frame.t);
                        }
                        PageMode::SpreadLeft => {
                            let (rl, rr) = Self::spread_rects(avail, origin, &frame.prev_tex_lo, &frame.prev_tex_hi, frame.monitor);
                            Self::paint_page_alpha(&painter, &frame.prev_tex_lo, rl, 255);
                            Self::paint_page_alpha(&painter, &frame.prev_tex_hi, rr, 255);
                            let (rl, rr) = Self::spread_rects(avail, origin, &frame.tex_lo, &frame.tex_hi, frame.monitor);
                            Self::paint_clockwise_wipe_overlay(&painter, &frame.tex_lo, rl, frame.t);
                            Self::paint_clockwise_wipe_overlay(&painter, &frame.tex_hi, rr, frame.t);
                        }
                        PageMode::SpreadRight => {
                            let (rl, rr) = Self::spread_rects(avail, origin, &frame.prev_tex_hi, &frame.prev_tex_lo, frame.monitor);
                            Self::paint_page_alpha(&painter, &frame.prev_tex_hi, rl, 255);
                            Self::paint_page_alpha(&painter, &frame.prev_tex_lo, rr, 255);
                            let (rl, rr) = Self::spread_rects(avail, origin, &frame.tex_hi, &frame.tex_lo, frame.monitor);
                            Self::paint_clockwise_wipe_overlay(&painter, &frame.tex_hi, rl, frame.t);
                            Self::paint_clockwise_wipe_overlay(&painter, &frame.tex_lo, rr, frame.t);
                        }
                    }
                } else {
                    // 横スライド（HorizontalSlide、および将来追加分の暫定フォールバック）。
                    let off_old = avail.x * frame.t * (-frame.anim_dir_f);
                    let off_new = avail.x * (1.0 - frame.t) * frame.anim_dir_f;

                    match frame.page_mode {
                        PageMode::Single => {
                            Self::paint_single_at(&painter, &frame.prev_tex_lo, avail, origin, off_old);
                            Self::paint_single_at(&painter, &frame.tex_lo,      avail, origin, off_new);
                        }
                        PageMode::SpreadLeft => {
                            if !Self::paint_offset_spread(&painter, frame, avail, origin, false) {
                                let (rl, rr) = Self::spread_rects(avail, origin, &frame.prev_tex_lo, &frame.prev_tex_hi, frame.monitor);
                                Self::paint_page(&painter, &frame.prev_tex_lo, rl.translate(egui::vec2(off_old, 0.0)));
                                Self::paint_page(&painter, &frame.prev_tex_hi, rr.translate(egui::vec2(off_old, 0.0)));
                                let (rl, rr) = Self::spread_rects(avail, origin, &frame.tex_lo, &frame.tex_hi, frame.monitor);
                                Self::paint_page(&painter, &frame.tex_lo, rl.translate(egui::vec2(off_new, 0.0)));
                                Self::paint_page(&painter, &frame.tex_hi, rr.translate(egui::vec2(off_new, 0.0)));
                            }
                        }
                        PageMode::SpreadRight => {
                            if !Self::paint_offset_spread(&painter, frame, avail, origin, true) {
                                let (rl, rr) = Self::spread_rects(avail, origin, &frame.prev_tex_hi, &frame.prev_tex_lo, frame.monitor);
                                Self::paint_page(&painter, &frame.prev_tex_hi, rl.translate(egui::vec2(off_old, 0.0)));
                                Self::paint_page(&painter, &frame.prev_tex_lo, rr.translate(egui::vec2(off_old, 0.0)));
                                let (rl, rr) = Self::spread_rects(avail, origin, &frame.tex_hi, &frame.tex_lo, frame.monitor);
                                Self::paint_page(&painter, &frame.tex_hi, rl.translate(egui::vec2(off_new, 0.0)));
                                Self::paint_page(&painter, &frame.tex_lo, rr.translate(egui::vec2(off_new, 0.0)));
                            }
                        }
                    }
                }
            }

            // パレット上でのクリックは画像側（ページめくり／原寸切替）へ伝えない。
            if pointer_in_palette || pointer_in_rating || pointer_in_thumbbar || pointer_in_entry_list {
                double_clicked = false;
                single_clicked = false;
            }

            // ── 右下ページ数オーバーレイ ──────────────────────────────────────
            let panel_rect = ui.clip_rect();
            // パレットのトグル「画像情報表示」がOFFなら、ページ数・解像度ともに描かない。
            if cfg.image_info_visible {
                let page_text = crate::image_info::format_page_counter(
                    self.spread_lo().max(0) as usize + 1,
                    self.entries.len(),
                    frame.page_animated,
                );
                let font_id = egui::FontId::proportional(14.0);
                let text_color = egui::Color32::WHITE;
                let shadow_color = egui::Color32::from_black_alpha(180);
                let painter = ui.painter();
                let galley = painter.layout_no_wrap(page_text, font_id.clone(), text_color);
                let text_size = galley.size();
                let margin = egui::vec2(8.0, 6.0);
                let text_pos = panel_rect.right_bottom() - text_size - margin;
                painter.text(text_pos + egui::vec2(1.0, 1.0), egui::Align2::LEFT_TOP, &galley.text().to_string(), egui::FontId::proportional(14.0), shadow_color);
                painter.galley(text_pos, galley, text_color);

                // ── 解像度オーバーレイ（ページ数の左隣）──────────────────────────────
                // 見開きはページ毎の寸法を画面の左→右で並べる（ページ数は先頭ページのみ）。
                // 各ページ「表示寸法 (ファイルのオリジナル寸法)」。表示寸法は フィット=実際に描かれる寸法 /
                // 原寸=テクスチャ寸法 / 虫眼鏡=倍率を掛けた描画寸法（末尾に倍率）。
                {
                    let info = self.info_resolution_text(frame, viewport_rect, ui.ctx().pixels_per_point());
                    if !info.is_empty() {
                        let painter = ui.painter();
                        let g = painter.layout_no_wrap(info, font_id.clone(), text_color);
                        let gap = 12.0;
                        let pos = egui::pos2(text_pos.x - gap - g.size().x, text_pos.y);
                        painter.text(pos + egui::vec2(1.0, 1.0), egui::Align2::LEFT_TOP, &g.text().to_string(), egui::FontId::proportional(14.0), shadow_color);
                        painter.galley(pos, g, text_color);

                        // 表示モードの印（追従／原寸）を解像度の左隣に。虫眼鏡中は出さない。
                        let mode = crate::image_info::info_mode(frame.magnifier, frame.zoom_actual, frame.rotation_angle);
                        if let Some((label, color)) = Self::info_mode_badge(mode) {
                            let bg = painter.layout_no_wrap(label.to_string(), font_id, color);
                            let bpos = egui::pos2(pos.x - 6.0 - bg.size().x, pos.y);
                            painter.text(bpos + egui::vec2(1.0, 1.0), egui::Align2::LEFT_TOP, label, egui::FontId::proportional(14.0), shadow_color);
                            painter.galley(bpos, bg, color);
                        }
                    }
                }
            }

            // ── トーストオーバーレイ（下部中央）──────────────────────────────
            if let Some((msg, Some(_))) = &self.toast {
                let toast_font = egui::FontId::proportional(16.0);
                let tg = ui.painter().layout_no_wrap(msg.clone(), toast_font, egui::Color32::WHITE);
                let pad = egui::vec2(16.0, 8.0);
                let bg_size = tg.size() + pad * 2.0;
                let bg_pos = egui::pos2(
                    panel_rect.center().x - bg_size.x / 2.0,
                    panel_rect.bottom() - bg_size.y - 20.0,
                );
                let bg_rect = egui::Rect::from_min_size(bg_pos, bg_size);
                let p = ui.painter();
                p.rect_filled(bg_rect, 6.0, egui::Color32::from_black_alpha(200));
                p.galley(bg_pos + pad, tg, egui::Color32::WHITE);
            }

            // ── ツールパレット非表示中：画面のどこでも右クリックすれば復活する ────────
            // 全面のクリック判定なので、評価帯より先に登録して下敷きにする
            // （後から登録すると帯の★／ボタンのクリックを奪ってしまう）。
            if palette_rect.is_none() {
                let revive_resp = ui.interact(viewport_rect, ui.id().with("tool_palette_revive"), egui::Sense::click());
                if revive_resp.secondary_clicked() {
                    self.tool_palette.visible = true;
                }
            }

            // ── 評価オーバーレイ（最終ページ表示中。触らなければ何も保存しない）──────
            if let Some(band) = rating_rect {
                let event = crate::rating_overlay::show(ui, band, self.rating_half, i18n::t().rating_unset_button());
                self.apply_rating_event(event);
            }

            // ── ツールボックスの割り当てキー：パレット非表示・自動ハイド中でも効く ──────
            for id in &input.palette_keys {
                let found = self.tool_palette.slots.iter().position(|&c| {
                    c != crate::tool_palette::PaletteSlotContent::Empty
                        && crate::tool_palette::slot_content_to_id(c) == *id
                });
                if let Some(idx) = found {
                    self.execute_tool_palette_slot(ui.ctx(), idx, is_spread, step, total, cfg);
                }
            }

            // ── サムネバー（オーバーレイ） ────────────────────────────────────
            // パレットより先に描く（同一レイヤー内は後描きが前面になるため、ツールボックスがバーの前面に来る）。
            self.thumbbar_palette_block = if self.tool_palette_auto_hidden { None } else { palette_rect };
            if let Some(rect) = thumbbar_rect {
                self.draw_thumbbar_overlay(ui, cfg, cfg.thumbbar_pos, rect);
            }
            // ── 左エントリリスト（オーバーレイ）。サムネバーとは排他なので重ならない。 ──
            if let Some(rect) = entry_list_rect {
                let ctx = ui.ctx().clone();
                self.draw_entry_list_overlay(ui, &ctx, rect);
            }

            // ── ツールパレット：最前面オーバーレイ ────────────────────────────
            // auto_hidden中は完全無描画（pointer_in_paletteの当たり判定はrect自体が
            // 生きているため上のtick呼び出しで検知でき、描画をスキップするだけでよい）。
            if let Some(pr) = palette_rect {
                if !self.tool_palette_auto_hidden {
                    self.draw_tool_palette(ui, pr, viewport_rect, is_spread, step, total, cfg, keymap);
                }
            } else {
                // パレット非表示中はマスメニューも存在し得ないため、直前まで展開中だった
                // 状態が残っていればここで確実にクリアする（クリックガードの誤動作防止）。
                self.tool_palette_menu_open = false;
            }
        });
        // ページ送りゾーン内では原寸表示切替（ダブルクリック）を素通りさせない。
        // シングルクリック側の副作用（サムネバー自動非表示の早送り）は害が無いため残す。
        if self.edge_turn_hover.is_some() {
            double_clicked = false;
        }
        (double_clicked, single_clicked)
    }

    /// 上配置のバーを左右それぞれ切り詰める幅（ここがメニューバー・ファイル名バーを出す導線＝遊びになる）。
    const THUMBBAR_TOP_GAP: f32 = 50.0;
    /// 左右バーの発火域（左下・右下の角）の一辺。ページ送りゾーン幅と同じにして、角をその領域からくり抜く。
    const THUMBBAR_CORNER_W: f32 = 100.0;
    /// 左右バーの発火域（下角）の高さの、画面高さに対する割合。ページ送りゾーン（幅100px）はこの高さぶん下側が削られる。
    const THUMBBAR_CORNER_H_RATIO: f32 = 0.30;
    /// 発火域の高さの下限（極端に低いウィンドウでも狙える大きさを保つ）。
    const THUMBBAR_CORNER_H_MIN: f32 = 100.0;

    /// 左右バーの発火域（下角）の高さ。画面高さの30%（最低100px）。幅は固定の THUMBBAR_CORNER_W。
    fn thumbbar_corner_h(area_h: f32) -> f32 {
        (area_h * Self::THUMBBAR_CORNER_H_RATIO).max(Self::THUMBBAR_CORNER_H_MIN).min(area_h.max(0.0))
    }
    /// 上端のメニューバー・タイトルバー用の確保高の下限（タイトル帯のホバートリガー高と同じ）。
    const THUMBBAR_TOP_MIN_INSET: f32 = 40.0;

    /// メニューバー＋タイトルバー（自動ハイドのオーバーレイ）の下端までの高さ。サムネバー・エントリリストは
    /// これより下から始め、両バーを邪魔しない。メニューバーが出ている間はその分だけ下がる。
    fn top_overlay_inset(&self) -> f32 {
        (self.menubar_overlay_h + Self::TITLE_BAND_H).max(Self::THUMBBAR_TOP_MIN_INSET)
    }

    /// サムネバーの矩形と発火域を求める（純粋関数）。バーは画面の端に完全に寄せる（余白0）。
    /// ホイールがバー専用になる範囲＝バーの矩形なので、端に隙間があるとそこでページ送りが効いてしまう。
    /// - 上下バー: 発火域はバー帯のうち、左右のページ送り保護域（各 EDGE_TURN_ZONE_W）を除いた区間。
    /// - 左右バー: 発火域は左下／右下の角（幅 THUMBBAR_CORNER_W 固定×高さ=画面高さの30%）。エントリリスト発火域（上端15%）と競合しない場所。
    /// - 上バーだけ、左右それぞれ THUMBBAR_TOP_GAP ずつ切り詰めて中央寄せにする（遊び＝メニュー導線）。
    ///   Y は `top_stack`（メニューバー＋ファイル名バーのうち今出ている高さ）の下。何も出ていなければ上端（0）。
    ///   メニュー等が先に出ているときは、発火域もその下になる。
    /// - 左右バーは `top_inset` より下から始める（上端は従来どおりメニュー導線として空ける）。
    fn thumbbar_rects(
        pos: ThumbbarPos,
        viewport: egui::Rect,
        thickness: f32,
        top_inset: f32,
        top_stack: f32,
    ) -> Option<(egui::Rect, egui::Rect)> {
        let zone = Self::EDGE_TURN_ZONE_W;
        let side_top = viewport.min.y + top_inset;
        let (bar, trigger) = match pos {
            ThumbbarPos::Top => {
                let gap = Self::THUMBBAR_TOP_GAP;
                let y = viewport.min.y + top_stack;
                let bar = egui::Rect::from_min_size(
                    egui::pos2(viewport.min.x + gap, y),
                    egui::vec2((viewport.width() - gap * 2.0).max(0.0), thickness),
                );
                let trig = egui::Rect::from_min_max(
                    egui::pos2(viewport.min.x + zone, bar.min.y),
                    egui::pos2(viewport.max.x - zone, bar.max.y),
                );
                (bar, trig)
            }
            ThumbbarPos::Bottom => {
                let bar = egui::Rect::from_min_size(
                    egui::pos2(viewport.min.x, viewport.max.y - thickness),
                    egui::vec2(viewport.width(), thickness),
                );
                let trig = egui::Rect::from_min_max(
                    egui::pos2(viewport.min.x + zone, bar.min.y),
                    egui::pos2(viewport.max.x - zone, bar.max.y),
                );
                (bar, trig)
            }
            ThumbbarPos::Left => {
                let bar = egui::Rect::from_min_max(
                    egui::pos2(viewport.min.x, side_top),
                    egui::pos2(viewport.min.x + thickness, viewport.max.y.max(side_top)),
                );
                let trig = egui::Rect::from_min_max(
                    egui::pos2(viewport.min.x, viewport.max.y - Self::thumbbar_corner_h(viewport.height())),
                    egui::pos2(viewport.min.x + Self::THUMBBAR_CORNER_W, viewport.max.y),
                );
                (bar, trig)
            }
            ThumbbarPos::Right => {
                let bar = egui::Rect::from_min_max(
                    egui::pos2(viewport.max.x - thickness, side_top),
                    egui::pos2(viewport.max.x, viewport.max.y.max(side_top)),
                );
                let trig = egui::Rect::from_min_max(
                    egui::pos2(viewport.max.x - Self::THUMBBAR_CORNER_W, viewport.max.y - Self::thumbbar_corner_h(viewport.height())),
                    egui::pos2(viewport.max.x, viewport.max.y),
                );
                (bar, trig)
            }
            ThumbbarPos::None => return None,
        };
        Some((bar, trigger))
    }

    /// 上配置のバーをY方向に押し下げる量（今出ているメニューバー＋ファイル名バーの高さ。何も出ていなければ0）。
    fn thumbbar_top_stack(&self) -> f32 {
        let menu = if self.menubar_visible { self.menubar_overlay_h } else { 0.0 };
        let title = if self.title_band_shown { Self::TITLE_BAND_H } else { 0.0 };
        menu + title
    }

    /// サムネバーの表示状態を更新し、出すべきなら矩形を返す。
    /// - 発火域へのポインター侵入で出る。ポインターがバー上にある間は出続け（タイマーは止まる）、
    ///   バーを出た時点から `thumbbar_idle_hide_ms` 後に消える。待機時間 0 は常時表示（トリガー不要）。
    /// - 左エントリリストが出ている間は出さない（エントリリスト優先）。
    /// - ページ送りでは出ない（ファイルを開いた直後も隠れた状態から始まる）。
    fn update_thumbbar_visibility(
        &mut self,
        cfg: &ViewerConfig,
        viewport: egui::Rect,
        hover: Option<egui::Pos2>,
        ctx: &egui::Context,
    ) -> Option<egui::Rect> {
        let thickness = cfg.thumbbar_thumb_size as f32 + 16.0;
        let top_inset = self.top_overlay_inset();
        let rects = if self.entries.len() > 1 && !self.entry_list_visible {
            Self::thumbbar_rects(cfg.thumbbar_pos, viewport, thickness, top_inset, self.thumbbar_top_stack())
        } else {
            None
        };
        let Some((bar, trigger)) = rects else {
            self.thumbbar_visible = false;
            self.thumbbar_shown_rect = None;
            self.thumbbar_menu_guard = None;
            return None;
        };

        // バー上で押し始めたボタンが押されている間（スワイプ中）は、ポインターがバー外へ出ても「バー上」扱い。
        let (pressed, down) = ctx.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
        if pressed && hover.is_some_and(|p| bar.contains(p)) {
            self.thumbbar_press_in_bar = true;
        }
        if !down {
            self.thumbbar_press_in_bar = false;
        }

        let idle_ms = cfg.thumbbar_idle_hide_ms;
        if idle_ms == 0 {
            self.thumbbar_visible = true;
        } else if self.thumbbar_visible {
            if self.thumbbar_press_in_bar || hover.is_some_and(|p| bar.contains(p)) {
                self.thumbbar_last_activity = Instant::now();
            } else {
                let elapsed = self.thumbbar_last_activity.elapsed().as_millis() as u64;
                if elapsed >= idle_ms {
                    self.thumbbar_visible = false;
                } else {
                    // 残り時間ちょうどで再描画させ、入力が無くても自動的に隠れるようにする。
                    ctx.request_repaint_after(Duration::from_millis((idle_ms - elapsed).max(1)));
                }
            }
        } else if hover.is_some_and(|p| trigger.contains(p)) {
            self.thumbbar_visible = true;
            self.thumbbar_last_activity = Instant::now();
            ctx.request_repaint();
        }

        self.thumbbar_shown_rect = self.thumbbar_visible.then_some(bar);
        // バーが出ている間は、メニューバー・ファイル名バーを新規に出さない（バー優先）。出せるのは左右の遊び
        // （左右それぞれ THUMBBAR_TOP_GAP の幅）の上端からだけ。
        // 上配置は、隠れている間も発火域（上端中央）がガード（上端中央ではバーが先に出る）。
        // 上以外の配置は、出ている間だけ上端中央をガードする（隠れている間はメニューが通常どおり出る）。
        self.thumbbar_menu_guard = match cfg.thumbbar_pos {
            ThumbbarPos::Top => Some(if self.thumbbar_visible { bar } else { trigger }),
            _ => self.thumbbar_visible.then(|| {
                egui::Rect::from_min_max(
                    egui::pos2(viewport.min.x + Self::THUMBBAR_TOP_GAP, viewport.min.y),
                    egui::pos2(viewport.max.x - Self::THUMBBAR_TOP_GAP, viewport.min.y + top_inset.max(Self::THUMBBAR_TOP_MIN_INSET)),
                )
            }),
        };
        self.thumbbar_shown_rect
    }

    /// サムネイルバー: 本画像の前面にオーバーレイ表示（領域は確保しない）。`rect` は表示するバーの矩形。
    fn draw_thumbbar_overlay(&mut self, ui: &mut egui::Ui, cfg: &ViewerConfig, pos: ThumbbarPos, rect: egui::Rect) {
        let horizontal = matches!(pos, ThumbbarPos::Top | ThumbbarPos::Bottom);
        ui.painter().rect_filled(rect, 4.0, egui::Color32::from_black_alpha(160));
        // バー全体を覆う土台のinteract。サムネの隙間・余白のクリックが背面の画像（ページ送り等）へ抜けないようにする。
        ui.interact(rect, ui.id().with("thumbbar_backstop"), egui::Sense::click().union(egui::Sense::drag()));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("thumbbar_overlay_child").max_rect(rect));
        crate::ui_theme::force_dark_visuals(&mut child);
        self.draw_thumbbar_contents(&mut child, cfg, horizontal);
    }

    /// サムネイルバーの中身。指定 Ui の領域いっぱいにスクロール可能な帯としてサムネを並べ、
    /// 現在地(見開きなら2枚)に半透明ボックスを重ねる。
    /// フェーズ2: ページ数が多いアーカイブでも重くならないよう、可視範囲＋マージン分だけ
    /// 実際にレイアウト・描画する（仮想化）。可視範囲は `thumbbar_visible_range` に記録し、
    /// enqueue（サムネ生成要求）の優先範囲としても使う。
    fn draw_thumbbar_contents(&mut self, ui: &mut egui::Ui, cfg: &ViewerConfig, horizontal: bool) {
        const MARGIN_ITEMS: i32 = 8;
        let edge = cfg.thumbbar_thumb_size as f32;
        let spacing = ui.spacing().item_spacing;
        let spacing_axis = if horizontal { spacing.x } else { spacing.y };
        let step = edge + spacing_axis;
        let lo = self.spread_lo();
        let hi = if self.page_mode == PageMode::Single { lo } else { lo + 1 };
        let total = self.entries.len() as i32;
        let marker = egui::Color32::from_rgba_unmultiplied(
            cfg.thumbbar_marker_r,
            cfg.thumbbar_marker_g,
            cfg.thumbbar_marker_b,
            (cfg.thumbbar_marker_a as f32 / 100.0 * 255.0).round() as u8,
        );

        // 現在地が仮想ページ(-1 or total)にはみ出している場合、サムネバー側にも
        // その仮想ページ用のスロットを1枠追加する（現在地マーカーを実ページ単独では
        // なく本来の見開きペアとして表示するため）。仮想ページは常に先頭(-1)か
        // 末尾(total)のどちらか片方にしか出ないので、両方同時に足す必要はない。
        let virtual_left = self.page_mode != PageMode::Single && lo == -1;
        let virtual_right = self.page_mode != PageMode::Single && hi == total;
        let base = if virtual_left { 1 } else { 0 };
        let slot_count = total + base + if virtual_right { 1 } else { 0 };

        // パレットがバーに重なっていて、その上にポインタがあるときは、バー側のスクロール（ドラッグ・ホイール）を止める。
        let palette_over_pointer = self.thumbbar_palette_block.is_some_and(|r| {
            ui.ctx().input(|i| i.pointer.hover_pos()).is_some_and(|p| r.contains(p))
        });
        ui.style_mut().always_scroll_the_only_direction = true;
        let mut scroll_area = egui::ScrollArea::new([horizontal, !horizontal])
            .id_salt("thumbbar_scroll")
            .auto_shrink([false, false]);
        // スワイプ: マウスでもバーをつかんで動かせる（離した後は慣性で流れる）。既定ではタッチ画面のみ。
        // クリックとの判別は egui 側で、一定以上動かすとドラッグ扱いになりサムネのクリック（ジャンプ）は発火しない。
        // ホイールはバーの表示位置を動かす専用（ページ送り・ファイル送りには渡さない。process_navigation 前のガード参照）。
        // 横配置では、縦ホイール（上下回転）を左右移動へ変換する（egui 既定では横向きの領域は縦ホイールに反応しない）。
        scroll_area = if palette_over_pointer {
            scroll_area.scroll_source(egui::scroll_area::ScrollSource::NONE)
        } else {
            scroll_area
                .scroll_source(egui::scroll_area::ScrollSource::ALL)
                .on_drag_cursor(egui::CursorIcon::Grabbing)
        };
        scroll_area
            .show_viewport(ui, |ui, viewport| {
                if slot_count <= 0 {
                    self.thumbbar_visible_range = Some((0, -1));
                    return;
                }
                let content_len = (slot_count as f32 * step - spacing_axis).max(0.0);
                if horizontal {
                    ui.set_width(content_len);
                } else {
                    ui.set_height(content_len);
                }

                let (view_min, view_max) = if horizontal {
                    (viewport.min.x, viewport.max.x)
                } else {
                    (viewport.min.y, viewport.max.y)
                };
                let first = ((view_min / step).floor() as i32 - MARGIN_ITEMS).max(0);
                let last = ((view_max / step).ceil() as i32 + MARGIN_ITEMS).min(slot_count - 1);
                // enqueue優先範囲は実ページのみを対象にするため、仮想スロット分は除いて記録する。
                self.thumbbar_visible_range = Some(((first - base).max(0), (last - base).min(total - 1)));

                let origin = ui.max_rect().min;
                let item_rect = |s: i32| -> egui::Rect {
                    let offset = s as f32 * step;
                    if horizontal {
                        egui::Rect::from_min_size(origin + egui::vec2(offset, 0.0), egui::vec2(edge, edge))
                    } else {
                        egui::Rect::from_min_size(origin + egui::vec2(0.0, offset), egui::vec2(edge, edge))
                    }
                };

                let mut current_rect: Option<egui::Rect> = None;
                if first <= last {
                    for s in first..=last {
                        let page = s - base;
                        let rect = item_rect(s);
                        if page < 0 || page >= total {
                            // 仮想ページ: メイン表示側の空白カードと同じ色のダミーを描く。
                            ui.painter().rect_filled(rect, 3.0, egui::Color32::from_gray(40));
                        } else {
                            let orig = self.entries[page as usize].original_index;
                            if let Some(tex) = self.thumb_texture(orig) {
                                let fit = fit_rect_contain(rect, tex.size_vec2());
                                ui.painter().image(tex.id(), fit, FULL_UV, egui::Color32::WHITE);
                            } else {
                                ui.painter().rect_filled(rect, 3.0, egui::Color32::from_gray(60));
                            }
                        }
                        let is_current = page == lo || page == hi;
                        if is_current {
                            ui.painter().rect_filled(rect, 3.0, marker);
                            current_rect = Some(current_rect.map_or(rect, |r| r.union(rect)));
                        }
                        if page >= 0 && page < total {
                            // ページ番号(1-indexed)。ドロップシャドウは右下ページ数オーバーレイと同じ手法。
                            let font_size = (edge * 0.22).clamp(9.0, 20.0);
                            let font_id = egui::FontId::proportional(font_size);
                            let text_color = egui::Color32::WHITE;
                            let shadow_color = egui::Color32::from_black_alpha(180);
                            let galley = ui.painter().layout_no_wrap((page + 1).to_string(), font_id, text_color);
                            let text_pos = egui::pos2(rect.left() + 2.0, rect.bottom() - galley.size().y - 2.0);
                            ui.painter().text(
                                text_pos + egui::vec2(1.0, 1.0),
                                egui::Align2::LEFT_TOP,
                                galley.text(),
                                egui::FontId::proportional(font_size),
                                shadow_color,
                            );
                            ui.painter().galley(text_pos, galley, text_color);
                        }
                        // クリックでそのページへジャンプ（仮想スロットは端の実ページへ丸める）。
                        // ドラッグ（バーのスクロール）はクリック扱いにならない（egui の click は移動なしの押下→離上のみ）。
                        // パレットが上に重なっている位置では受け付けない（パレットが最上位、イベントを貫通させない）。
                        let blocked = palette_over_pointer;
                        let sense = if blocked { egui::Sense::hover() } else { egui::Sense::click() };
                        let resp = ui.interact(rect, ui.id().with(("thumbbar_item", s)), sense);
                        if resp.hovered() && !blocked {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            ui.painter().rect_stroke(
                                rect,
                                3.0,
                                egui::Stroke::new(1.5, egui::Color32::from_white_alpha(200)),
                                egui::StrokeKind::Inside,
                            );
                        }
                        if resp.clicked() && !blocked {
                            self.jump_page_request = Some(page.clamp(0, total - 1));
                            self.thumbbar_last_activity = Instant::now();
                            ui.ctx().request_repaint();
                        }
                    }
                }
                // 現在地(lo/hi)が可視範囲外（マージンの外）でも、位置計算だけで
                // scroll_to_rect の対象矩形を求める。見開きは2枚分の範囲をまとめて
                // 1回だけセンタリングする（現在地は動かさず、サムネの方をスクロールさせる）。
                // ページが実際に変わった時だけ呼ぶ（毎フレーム呼ぶと、リサイズ直後など
                // クリップ矩形が安定しない間 delta が収束せず request_repaint が連打され
                // 続けるおそれがあるため。フルスクリーン切替直後の操作停滞の一因だった）。
                if self.thumbbar_scrolled_lo != Some(lo) {
                    let r = current_rect.unwrap_or_else(|| {
                        let lo_s = (lo + base).clamp(0, slot_count - 1);
                        let hi_s = (hi + base).clamp(0, slot_count - 1);
                        item_rect(lo_s).union(item_rect(hi_s))
                    });
                    ui.scroll_to_rect(r, Some(egui::Align::Center));
                    self.thumbbar_scrolled_lo = Some(lo);
                }
                // バー上でポインタを動かしている間は自動非表示の起点を更新する（ジャンプ先を探している最中に消えないように）。
                if ui.rect_contains_pointer(ui.clip_rect()) && ui.ctx().input(|i| i.pointer.is_moving()) {
                    self.thumbbar_last_activity = Instant::now();
                }
            });
    }

    /// フルスクリーン⇔ウィンドウモードの切替本体。キー入力/中クリック(process_misc_input)と
    /// ツールパレットのActionKind::ToggleFullscreenの両方から呼ばれる。
    fn toggle_fullscreen(ctx: &egui::Context, cfg: &mut ViewerConfig) {
        cfg.fullscreen = !cfg.fullscreen;
        if cfg.fullscreen {
            #[cfg(windows)]
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            #[cfg(not(windows))]
            {
                // 本物のFullscreenはGNOME等で専用ワークスペースに移り、他窓へ
                // フォーカスを移すとビューアーが消えて見える上ESCも届かなくなる
                // (実験2で確認)。Maximized(true)+Decorations(false)の擬似フルスクに戻す。
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false));
            }
        } else {
            #[cfg(windows)]
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            #[cfg(not(windows))]
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(true));
            }
        }
        log_key!("[key] fullscreen → {}", cfg.fullscreen);
    }

    /// 原寸/fit表示切替。虫眼鏡の有効中は無視する（倍率は虫眼鏡側で持つ。原寸との統合はフェーズ3）。
    /// キーボード/ダブルクリックとツールパレットのボタンの両方から呼ばれる。
    fn toggle_zoom_actual(&mut self, cfg: &mut ViewerConfig) {
        if self.magnifier_view.is_some() {
            return;
        }
        cfg.zoom_actual = !cfg.zoom_actual;
        // フェーズ6: 表示ターゲットサイズが変わるイベントとして再デコードのデバウンス対象にする
        cfg.redecode_trigger_seq += 1;
    }

    fn process_misc_input(
        &mut self,
        ctx: &egui::Context,
        input: &FrameInput,
        double_clicked: bool,
        cfg: &mut ViewerConfig,
    ) -> bool {
        if input.zoom_key || double_clicked {
            self.toggle_zoom_actual(cfg);
        }

        // マス右クリックメニュー展開中の中クリックは、メニューを閉じる操作として
        // 消費し、フルスクリーン切替へは伝播させない。
        if input.fs_key || (input.middle_clicked && !self.tool_palette_menu_open) {
            Self::toggle_fullscreen(ctx, cfg);
        }

        let fs_close_clicked = std::mem::take(&mut self.fs_close_clicked);
        if input.close_requested || input.esc || fs_close_clicked {
            if cfg.fullscreen {
                #[cfg(windows)]
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                #[cfg(not(windows))]
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(true));
                }
            }
            // Windows では非表示にするとゴーストが残るため、フルスク・ウィンドウ問わず最小化で代替する
            #[cfg(windows)]
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            self.open = false;
            cfg.fullscreen = false;
            return true;
        }

        false
    }

    fn tick_toast(&mut self, ctx: &egui::Context, time: f64) {
        match &mut self.toast {
            Some((_, expires @ None)) => {
                *expires = Some(time + 3.0);
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Some((_, Some(exp))) if time >= *exp => {
                self.toast = None;
            }
            Some(_) => {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            None => {}
        }
    }

    /// 表示ウィンドウ付近のページをキャッシュからテクスチャに変換し、
    /// ウィンドウ外のテクスチャを破棄する。GIF アニメーションのフレーム送りも担う。
    fn update_textures(
        &mut self,
        ctx: &egui::Context,
        page_cache: &mut PageCache,
        active_generation: u64,
        preparing_generation: Option<u64>,
        texture_window: &crate::texture_window::TextureWindowConfig,
    ) {
        let total = self.entries.len();
        let anchor = self.spread_lo().max(0) as usize;

        // フレーム送り(UIスレッド同期デコード+アップロード)は可視ページに限定する。
        // 先読みウィンドウ内の裏ページまで毎tickデコードすると、アニメ主体のアーカイブで
        // UIスレッドが飽和し、可視アニメ自身のtickが追走上限に張り付いて再生全体が遅くなる。
        let visible_orig = self.visible_original_indices();

        // GPUへ保持するページ窓は、1ページのVRAM使用量に応じて先読み窓より絞る（RAMの先読みは
        // そのまま）。使用量は、表示ページのデコード結果（届いていればそちら）から見積もる。
        let page_bytes = visible_orig
            .iter()
            .filter_map(|&orig_i| {
                let cached = page_cache
                    .get_best(&self.archive_path, orig_i, active_generation, preparing_generation)
                    .and_then(|(_, content)| match content {
                        PageContent::Static(img) => Some(img.width() as u64 * img.height() as u64 * 4),
                        PageContent::Animated(_) => None,
                    });
                cached.or_else(|| {
                    self.textures.get(&orig_i).map(|t| {
                        let [w, h] = t.size();
                        w as u64 * h as u64 * 4
                    })
                })
            })
            .max()
            .unwrap_or(0);
        let visible_span = visible_orig.len().max(1);
        let pages = crate::texture_window::window_pages(page_bytes, texture_window.vram_budget_bytes(), visible_span);
        let (start, end) = crate::texture_window::window_bounds(anchor, total, pages, visible_span);
        // 表示中でないページのアップロードは1フレームに数枚まで（窓が動いたときのカクつき対策）。
        let mut background_uploads = 0u32;
        // 上限があるので、必要度の高い順（表示ページ→進行方向の先→戻り側）に上げる。
        let mut upload_order: Vec<usize> = (start..end).collect();
        upload_order.sort_by_key(|&i| if i >= anchor { i - anchor } else { (anchor - i) * 2 });

        let now = Instant::now();
        let mut min_repaint_after = Duration::MAX;

        let mut promoted_pages = Vec::new();

        // ページ送りの待ち計測（perf ログ専用）。新しく見えたページが、先読み済みだったかを控える。
        let mut flip = std::mem::take(&mut self.flip_tracker);
        let flip_events = flip.begin_frame(
            &visible_orig,
            &|i| {
                self.textures.contains_key(&i)
                    || page_cache.get_best(&self.archive_path, i, active_generation, preparing_generation).is_some()
            },
            Instant::now(),
        );
        for e in &flip_events {
            crate::log_perf!("[perf/open] {}", e.describe());
        }

        for i in upload_order {
            let orig_i = self.entries[i].original_index;
            let Some((generation, content)) = page_cache.get_best(
                &self.archive_path,
                orig_i,
                active_generation,
                preparing_generation,
            ) else {
                ctx.request_repaint_after(Duration::from_millis(100));
                continue;
            };
            let previous_generation = self.texture_generations.get(&orig_i).copied();
            let generation_changed = previous_generation != Some(generation);
            match content {
                PageContent::Static(img) => {
                    if generation_changed {
                        self.anim_states.remove(&orig_i);
                    }
                    if generation_changed || !self.textures.contains_key(&orig_i) {
                        if !visible_orig.contains(&orig_i) {
                            if background_uploads >= texture_window.background_uploads_per_frame() {
                                // 残りは次のフレームで上げる。
                                ctx.request_repaint();
                                continue;
                            }
                            background_uploads += 1;
                        }
                        let color_image = egui::ColorImage::from_rgba_unmultiplied(
                            [img.width() as usize, img.height() as usize],
                            img.as_raw(),
                        );
                        let tex = ctx.load_texture(
                            format!("page_{orig_i}"),
                            color_image,
                            egui::TextureOptions::LINEAR,
                        );
                        self.textures.insert(orig_i, tex);
                        self.texture_generations.insert(orig_i, generation);
                        promoted_pages.push((orig_i, generation));
                    }
                }
                PageContent::Animated(ring) => {
                    let instance_id = ring.instance_id();
                    let animation_instance_changed = animation_instance_changed(
                        self.anim_states.get(&orig_i).map(|state| state.instance_id),
                        instance_id,
                    );
                    if animation_instance_changed {
                        self.anim_states.remove(&orig_i);
                    }
                    // フェーズ3/3.5: GIF/APNG/AVIF/WebP。全フレーム常駐ではなく逐次デコード+リングバッファ。
                    // 可視ページの次フレーム生成はバックグラウンドへ要求し、UIスレッドでは
                    // 完成済みフレームだけを採用する。未完成中は現在のテクスチャを保持する。
                    if !visible_orig.contains(&orig_i) {
                        // 裏ページ: 位置を凍結（tickしない）。ページ送り時の白フラッシュ防止に、
                        // テクスチャ未保有時のみ凍結位置のフレームを1回だけアップロードする。
                        if let Some(state) = self.anim_states.get_mut(&orig_i) {
                            state.paused = true;
                        }
                        if generation_changed || !self.textures.contains_key(&orig_i) {
                            let frozen_index =
                                self.anim_states.get(&orig_i).map_or(0, |s| s.frame_index);
                            let upload_started = Instant::now();
                            if let Some(tex) = upload_ring_frame(ctx, orig_i, ring, frozen_index) {
                                let upload_elapsed = upload_started.elapsed();
                                self.textures.insert(orig_i, tex);
                                self.texture_generations.insert(orig_i, generation);
                                log_anim_texture_upload(
                                    &self.archive_path,
                                    orig_i,
                                    previous_generation,
                                    generation,
                                    frozen_index,
                                    false,
                                    generation_changed,
                                    upload_elapsed,
                                );
                                promoted_pages.push((orig_i, generation));
                            }
                        }
                        continue;
                    }
                    let state = self.anim_states.entry(orig_i).or_insert_with(|| AnimState {
                        instance_id,
                        frame_index: 0,
                        requested_through: 0,
                        last_frame_at: now,
                        paused: false,
                        missing_frame_logged: false,
                    });
                    // 凍結明け: 凍結中の経過時間を再生遅延として追走しないよう基準時刻を取り直し、
                    // 凍結位置から等速で再開する。
                    if state.paused {
                        state.paused = false;
                        state.last_frame_at = now;
                    }
                    let texture_missing = !self.textures.contains_key(&orig_i);
                    if texture_missing {
                        if let Some(reconnect_index) = ring.reconnect_frame_index(state.frame_index) {
                            if reconnect_index != state.frame_index {
                                let previous_index = state.frame_index;
                                state.frame_index = reconnect_index;
                                state.requested_through = state.requested_through.max(reconnect_index);
                                state.last_frame_at = now;
                                state.missing_frame_logged = false;
                                crate::log_perf!(
                                    "[diag/anim-reconnect] archive={:?} page={} from={} to={} instance={:?} texture=false visible=true",
                                    self.archive_path,
                                    orig_i,
                                    previous_index,
                                    reconnect_index,
                                    instance_id,
                                );
                            }
                        }
                    }
                    let mut needs_upload = generation_changed || texture_missing;
                    let current_delay = ring
                        .try_with_frame(state.frame_index, |f| f.delay)
                        .unwrap_or(Duration::from_millis(100));

                    let latest_ready = ring.playback_ready_after(state.frame_index);
                    if now.duration_since(state.last_frame_at) >= current_delay {
                        if let Some(ready_index) = latest_ready {
                            let previous_index = state.frame_index;
                            state.frame_index = ready_index;
                            if ready_index > previous_index + 1 {
                                crate::log_perf!(
                                    "[diag/anim-drop] archive={:?} page={} from={} to={} skipped={}",
                                    self.archive_path,
                                    orig_i,
                                    previous_index,
                                    ready_index,
                                    ready_index - previous_index - 1,
                                );
                            }
                            // 遅れを次フレームへ持ち越すと、重い素材で永久に複数枚追走するため、
                            // 実際に表示できた時点を新しい基準時刻にする。
                            state.last_frame_at = now;
                            needs_upload = true;
                        }
                    }

                    if needs_upload {
                        let frame_index = state.frame_index;
                        let upload_started = Instant::now();
                        if let Some(tex) = upload_ring_frame(ctx, orig_i, ring, frame_index) {
                            let upload_elapsed = upload_started.elapsed();
                            self.textures.insert(orig_i, tex);
                            self.texture_generations.insert(orig_i, generation);
                            log_anim_texture_upload(
                                &self.archive_path,
                                orig_i,
                                previous_generation,
                                generation,
                                frame_index,
                                true,
                                generation_changed,
                                upload_elapsed,
                            );
                            if generation_changed {
                                promoted_pages.push((orig_i, generation));
                            }
                            state.missing_frame_logged = false;
                        } else if !state.missing_frame_logged {
                            if let Some(AnimationFrameDiagnostic::Missing {
                                ring_range,
                                next_decode_index,
                                capacity,
                            }) = ring.diagnose_missing_frame(frame_index)
                            {
                                crate::log_perf!(
                                    "[diag/anim-missing-frame] archive={:?} page={} requested={} ring_range={:?} next_decode={} capacity={} instance={:?} texture=false visible=true",
                                    self.archive_path,
                                    orig_i,
                                    frame_index,
                                    ring_range,
                                    next_decode_index,
                                    capacity,
                                    instance_id,
                                );
                                state.missing_frame_logged = true;
                            }
                        }
                    }

                    // 初期テクスチャを確保してから、可視中だけ小さな範囲を先行デコードする。
                    // リサイズが追いつかない場合はpipeline側のraw queueが中間フレームを
                    // 最新1枚へ畳み込み、表示リサイズ前に破棄する。
                    state.requested_through = next_anim_decode_request(
                        state.frame_index,
                        state.requested_through,
                        ring.ring_capacity(),
                    );
                    ring.request_frame(state.requested_through);

                    // デコード/リサイズ/アップロードに要した実時間を差し引くため、ここで時刻を取り直す
                    // (loop開始時の `now` を使うと、上記処理のコストが remaining に反映されず
                    //  次のrepaintが実処理時間分だけ遅延し、アニメ全体が一様に遅く見える)
                    let now2 = Instant::now();
                    let elapsed_after_upload = now2.duration_since(state.last_frame_at);
                    let next_delay = ring
                        .try_with_frame(state.frame_index, |f| f.delay)
                        .unwrap_or(Duration::from_millis(100));
                    // 未完成フレームは短いポーリングだけ予約し、OS入力を妨げる同期waitはしない。
                    let remaining = if ring.playback_ready_after(state.frame_index).is_some() {
                        next_delay.saturating_sub(elapsed_after_upload)
                    } else {
                        Duration::from_millis(8)
                    };
                    min_repaint_after = min_repaint_after.min(remaining);
                }
            }
        }

        // 新GPUテクスチャの作成に成功したページだけ、旧CPU世代を後から解放する。
        for (orig_i, generation) in promoted_pages {
            page_cache.remove_older_versions(&self.archive_path, orig_i, generation);
        }

        // 未準備で表示されたページが、このフレームのアップロードで届いたか。
        for e in flip.end_frame(&|i| self.textures.contains_key(&i), Instant::now()) {
            crate::log_perf!("[perf/open] {}", e.describe());
        }
        self.flip_tracker = flip;

        let window_orig: HashSet<usize> = (start..end)
            .map(|i| self.entries[i].original_index)
            .collect();
        self.textures.retain(|orig_i, _| window_orig.contains(orig_i));
        self.texture_generations.retain(|orig_i, _| window_orig.contains(orig_i));
        self.anim_states.retain(|orig_i, _| window_orig.contains(orig_i));

        if min_repaint_after < Duration::MAX {
            ctx.request_repaint_after(min_repaint_after);
        }
    }

    /// 上部ホバートリガー高さ（対象領域の高さの15%、ただし最低40pxを保証）。
    /// 左エントリリストの発火域・左右端ページ送りゾーンの双方で共有する。
    fn hover_trigger_height(area_h: f32) -> f32 {
        const RATIO: f32 = 0.15;
        const MIN_PX: f32 = 40.0;
        (area_h * RATIO).max(MIN_PX)
    }

    /// 左右端クリックの進行方向。綴じ方向（page_mode）に応じて新ページが入ってくる側を
    /// 「進む」に割り当てる（[view_reader.rs:354]のオフセット符号コメント参照）。
    /// forward=true: 進む(spread_base増加) / false: 戻る(spread_base減少)
    fn edge_turn_is_forward(&self, left_edge: bool) -> bool {
        match self.page_mode {
            // 右綴じ: 新ページは左からIN → 左端＝進む
            PageMode::SpreadRight => left_edge,
            // 左綴じ・単ページ: 新ページは右からIN → 右端＝進む
            _ => !left_edge,
        }
    }

    /// 左右端ページ送りゾーンの半幅。
    const EDGE_TURN_ZONE_W: f32 = 100.0;

    /// マウス位置がどちらの端ゾーンにあるかを判定する（進む/戻る可否は見ない）。
    /// 左ゾーンは左エントリリストの発火域（左端上部の一部）と競合しないよう、
    /// その下端から画面下端までとする。右ゾーンは競合が無いため全高。
    /// サムネバーを左（右）に置いているときは、その側の下角（幅100px×高さ=画面高さの30%）をバーの発火域として
    /// くり抜き、ページ送りゾーンから除く。
    fn edge_turn_zone_at(clip: egui::Rect, pos: egui::Pos2, thumbbar_pos: ThumbbarPos) -> Option<bool> {
        let top_avoid_h = Self::hover_trigger_height(clip.height());
        let corner_top = clip.max.y - Self::thumbbar_corner_h(clip.height());
        let in_left  = pos.x < clip.min.x + Self::EDGE_TURN_ZONE_W
            && pos.y >= clip.min.y + top_avoid_h && pos.y <= clip.max.y
            && !(thumbbar_pos == ThumbbarPos::Left && pos.y > corner_top);
        let in_right = pos.x > clip.max.x - Self::EDGE_TURN_ZONE_W
            && pos.y >= clip.min.y && pos.y <= clip.max.y
            && !(thumbbar_pos == ThumbbarPos::Right && pos.y > corner_top);
        if in_left { Some(true) } else if in_right { Some(false) } else { None }
    }

    /// そのゾーンへ進む/戻る操作を行った場合に、破壊的にならず実際に移動できるか。
    /// process_navigation の境界判定（can_advance_page/can_retreat_page）と同一の式を使うため、
    /// 「進行方向のページが無い」＝「不正なペア（仮想×仮想等）を生む移動」と一致する。
    fn edge_turn_can_move(&self, left_edge: bool, is_spread: bool, step: i32, total_i: i32) -> bool {
        if self.edge_turn_is_forward(left_edge) {
            self.can_advance_page(step, total_i)
        } else {
            self.can_retreat_page(is_spread, step)
        }
    }

    /// 中央パネル左右端のページ送りゾーン判定＋クリック実行＋ホバーのフェード状態更新。
    /// ダイアログ表示中は無効化する。
    fn handle_edge_turn(
        &mut self,
        ctx: &egui::Context,
        clip: egui::Rect,
        hover_pos: Option<egui::Pos2>,
        primary_clicked: bool,
        is_spread: bool,
        step: i32,
        total: usize,
        time: f64,
        thumbbar_pos: ThumbbarPos,
    ) {
        let total_i = total as i32;

        let active_side = if self.file_detail_dialog.is_some() {
            None
        } else {
            hover_pos
                .and_then(|pos| Self::edge_turn_zone_at(clip, pos, thumbbar_pos))
                .filter(|&left_edge| self.edge_turn_can_move(left_edge, is_spread, step, total_i))
        };

        // ── ホバーのフェードイン状態（0.3秒）を更新 ──────────────────────────
        match (self.edge_turn_hover, active_side) {
            (Some((side, _)), Some(new_side)) if side == new_side => {}
            (_, Some(new_side)) => self.edge_turn_hover = Some((new_side, time)),
            (Some(_), None) => self.edge_turn_hover = None,
            (None, None) => {}
        }
        if self.edge_turn_hover.is_some() {
            ctx.request_repaint();
        }

        // ── クリック実行 ─────────────────────────────────────────────────────
        let Some(left_edge) = active_side else { return };
        if !primary_clicked {
            return;
        }
        if self.edge_turn_is_forward(left_edge) {
            self.advance_page(step, total_i);
        } else {
            self.retreat_page(is_spread, step);
        }
    }

    /// 左右端ページ送りマーカー（◀/▶）をフェードイン(0.3秒)しながら描画する。
    /// サムネイルバー等の上に確実に重ねるため最前面レイヤーに描画する。
    fn draw_edge_turn_marker(&self, ctx: &egui::Context, clip: egui::Rect) {
        let Some((left_edge, since)) = self.edge_turn_hover else { return };
        const FADE_SEC: f32 = 0.3;
        let elapsed = (ctx.input(|i| i.time) - since) as f32;
        let alpha = (elapsed / FADE_SEC).clamp(0.0, 1.0);
        if alpha <= 0.0 {
            return;
        }

        // クリック判定ゾーンの上端回避（左のみ）とは無関係に、マーカーは左右とも
        // パネル全高の中央に固定表示する。
        let center_y = (clip.min.y + clip.max.y) / 2.0;

        const MARKER_H: f32 = 36.0;
        const MARKER_W: f32 = 24.0;
        const EDGE_PAD: f32 = 16.0;
        let tip_x  = if left_edge { clip.min.x + EDGE_PAD } else { clip.max.x - EDGE_PAD };
        let base_x = if left_edge { tip_x + MARKER_W } else { tip_x - MARKER_W };
        let p_tip = egui::pos2(tip_x, center_y);
        let p_top = egui::pos2(base_x, center_y - MARKER_H / 2.0);
        let p_bot = egui::pos2(base_x, center_y + MARKER_H / 2.0);

        let a = (alpha * 255.0) as u8;
        let fill = egui::Color32::from_white_alpha(a);
        let shadow = egui::Color32::from_black_alpha((alpha * 150.0) as u8);
        let off = egui::vec2(1.0, 1.0);

        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("edge_turn_marker")));
        painter.add(egui::Shape::convex_polygon(vec![p_tip + off, p_top + off, p_bot + off], shadow, egui::Stroke::NONE));
        painter.add(egui::Shape::convex_polygon(vec![p_tip, p_top, p_bot], fill, egui::Stroke::NONE));
    }

    /// 仮想タイトル帯の表示可否を更新して返す。開いた直後の数秒と、上端ホバー中（外れて数秒の
    /// 待機つき）に表示する。メニューバー/フルスクリーンバーの有無には依存しない。
    fn tick_title_band(
        &mut self,
        ctx: &egui::Context,
        time: f64,
        hover_pos: Option<egui::Pos2>,
        viewport: egui::Rect,
        clip: egui::Rect,
    ) -> bool {
        const OPEN_SHOW_SEC: f64 = 3.0;
        const HIDE_WAIT_SEC: f64 = TITLE_BAND_HIDE_WAIT_SEC;
        const TRIGGER_H: f32 = 40.0;

        let visible = self.title_band_hide_at.is_some_and(|t| time < t);
        // 表示中は帯の下端まで、非表示中はウィンドウ上端 TRIGGER_H までをホバー域とする。
        // 表示中の域も TRIGGER_H より狭くしない（差の帯でちらつくため）。
        let zone_bottom = if visible {
            (clip.min.y + self.menubar_overlay_h + Self::TITLE_BAND_H).max(viewport.min.y + TRIGGER_H)
        } else {
            viewport.min.y + TRIGGER_H
        };
        // 上配置のサムネバーが優先する範囲では、ファイル名バーを新規に出さない（出ている間の保持には影響しない）。
        let blocked = |p: egui::Pos2| !visible && self.thumbbar_menu_guard.is_some_and(|g| g.contains(p));
        let hovering = hover_pos.is_some_and(|p| viewport.contains(p) && p.y < zone_bottom && !blocked(p));

        if hovering {
            self.title_band_hide_at = Some(time + HIDE_WAIT_SEC);
        } else if self.title_band_hide_at.is_none() {
            self.title_band_hide_at = Some(time + OPEN_SHOW_SEC);
        }
        let now_visible = self.title_band_hide_at.is_some_and(|t| time < t);
        if now_visible {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else if visible {
            ctx.request_repaint();
        }
        now_visible
    }

    const TITLE_BAND_H: f32 = 32.0;

    /// 仮想タイトル帯を clip 上端に描く。ファイル名のみ（プレフィックスなし）を上下左右中央寄せで1行。入力は握らない。
    fn draw_title_band(&self, ctx: &egui::Context, clip: egui::Rect) {
        const BAND_ALPHA: u8 = 160;
        let text = self.title();

        let band_min = clip.min + egui::vec2(0.0, self.menubar_overlay_h);
        let band = egui::Rect::from_min_size(band_min, egui::vec2(clip.width(), Self::TITLE_BAND_H));
        // Order::Middle: 同じ Order 内では「Area 管理外のレイヤー」がポップアップ(Foreground の Area)より
        // 後に描かれ上に被るため、Foreground より下げて、ウィンドウ位置メニュー等のポップアップを最前面に保つ。
        let painter = ctx
            .layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::new("title_band")))
            .with_clip_rect(band);
        painter.rect_filled(band, 0.0, egui::Color32::from_black_alpha(BAND_ALPHA));
        painter.text(
            band.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::TextStyle::Body.resolve(&ctx.global_style()),
            egui::Color32::WHITE,
        );
    }

    /// 左エントリリストの幅。
    const ENTRY_PANEL_W: f32 = 180.0;
    /// 左エントリリスト背景の不透明度（50%透過）。
    const ENTRY_LIST_BG_OPACITY: f32 = 0.5;

    /// 左エントリリストの表示状態を更新し、出すべきなら本体の矩形を返す（ホバー制御）。
    /// 矩形はメニューバー＋タイトルバーの下から始まるオーバーレイ（本画像の領域は確保しない）。
    /// 隠した時点で、ホイールで動かした位置・現在行へのスクロール記録をリセットする。
    fn update_entry_list_visibility(
        &mut self,
        ctx: &egui::Context,
        hover_pos: Option<egui::Pos2>,
        viewport_rect: egui::Rect,
    ) -> Option<egui::Rect> {
        const TRIGGER_W: f32 = 40.0;
        const HIDE_MARGIN: f32 = 20.0;

        let was_visible = self.entry_list_visible;
        let screen_left = viewport_rect.min.x;
        let trigger_h = Self::hover_trigger_height(viewport_rect.height());
        // リスト上で押し始めたボタンが押されている間（スワイプ中）は、ポインターがリスト外へ出ても隠さない。
        let (pressed, down) = ctx.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
        if pressed && hover_pos.zip(self.entry_list_rect).is_some_and(|(p, r)| r.contains(p)) {
            self.entry_list_press_in = true;
        }
        if !down {
            self.entry_list_press_in = false;
        }
        if let Some(pos) = hover_pos {
            // サムネバーが出ているときは、その上ではエントリリストを開かない（バー優先）。
            if !self.entry_list_visible
                && pos.x < screen_left + TRIGGER_W
                && pos.y < viewport_rect.min.y + trigger_h
                && !self.thumbbar_shown_rect.is_some_and(|r| r.contains(pos))
            {
                self.entry_list_visible = true;
                ctx.request_repaint();
            } else if self.entry_list_visible
                && !self.entry_list_press_in
                && pos.x > screen_left + Self::ENTRY_PANEL_W + HIDE_MARGIN
            {
                self.entry_list_visible = false;
                ctx.request_repaint();
            }
        }
        self.entry_list_just_opened = self.entry_list_visible && !was_visible;

        if !self.entry_list_visible {
            // 隠した時点でリセット（再表示時は現在ページが中央になる）。
            self.entry_list_rect = None;
            self.entry_list_scrolled_lo = None;
            return None;
        }
        let top = (viewport_rect.min.y + self.top_overlay_inset()).min(viewport_rect.max.y);
        let rect = egui::Rect::from_min_max(
            egui::pos2(screen_left, top),
            egui::pos2(screen_left + Self::ENTRY_PANEL_W, viewport_rect.max.y),
        );
        self.entry_list_rect = Some(rect);
        self.entry_list_rect
    }

    /// エントリリストの1行（選択中は強調背景）。背景が半透明で背後の画像が透けるため、文字に影を付けて読みやすくする
    /// （ページ数オーバーレイと同じ手法: 黒の半透明を1pxずらして下に敷く）。クリックを返す。
    fn entry_list_row(ui: &mut egui::Ui, selected: bool, text: &str) -> egui::Response {
        let pad = ui.spacing().button_padding;
        let wrap_w = (ui.available_width() - pad.x * 2.0).max(1.0);
        let font = egui::TextStyle::Button.resolve(ui.style());
        let probe = ui.painter().layout(text.to_owned(), font.clone(), egui::Color32::WHITE, wrap_w);
        let height = (probe.size().y + pad.y * 2.0).max(ui.spacing().interact_size.y);
        let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::click());
        if ui.is_rect_visible(rect) {
            let visuals = ui.style().interact_selectable(&response, selected);
            if selected || response.hovered() {
                ui.painter().rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
            }
            let galley = ui.painter().layout(text.to_owned(), font, visuals.text_color(), wrap_w);
            let pos = egui::pos2(rect.min.x + pad.x, rect.center().y - galley.size().y / 2.0);
            let painter = ui.painter();
            painter.galley_with_override_text_color(pos + egui::vec2(1.0, 1.0), galley.clone(), egui::Color32::from_black_alpha(200));
            painter.galley(pos, galley, visuals.text_color());
        }
        response
    }

    /// 左エントリリストをオーバーレイ描画する（`update_entry_list_visibility` が返した矩形に）。
    /// パレットより先に描く（同一レイヤー内は後描きが前面）。行クリックでそのページへジャンプ要求を出す。
    fn draw_entry_list_overlay(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, rect: egui::Rect) {
        // 仮想ページ(-1 or total)を握りつぶさないよう、クランプ前の生の lo/hi で
        // ペア判定してから、実ページ範囲内のものだけハイライトする。
        let lo = self.spread_lo();
        let is_spread = self.page_mode != PageMode::Single;
        let hi = if is_spread { lo + 1 } else { lo };
        let entries_snap = self.entries.clone();
        let scroll_anchor = Self::entry_list_scroll_anchor(lo, entries_snap.len());
        let should_scroll = self.entry_list_just_opened || self.entry_list_scrolled_lo != Some(lo);
        // 表示中にページが変わったとき（行クリックのジャンプ・キー送りなど）は、行き先まで滑らかにスクロールして着地する。
        // 表示を始めた瞬間の初期位置だけは即時（従来どおり）。
        let smooth = should_scroll && !self.entry_list_just_opened;
        let mut jump_to: Option<i32> = None;

        // 背景: パネル色の50%透過。
        let panel_frame = egui::Frame::side_top_panel(ui.style());
        ui.painter().rect_filled(rect, 0.0, panel_frame.fill.gamma_multiply(Self::ENTRY_LIST_BG_OPACITY));
        // 領域全体を覆う土台のinteract。行の隙間・余白のクリックが背面の画像（ページ送り等）へ抜けないようにする。
        ui.interact(rect, ui.id().with("entry_list_backstop"), egui::Sense::click().union(egui::Sense::drag()));

        let m = panel_frame.inner_margin;
        let inner = egui::Rect::from_min_max(
            rect.min + egui::vec2(f32::from(m.left), f32::from(m.top)),
            rect.max - egui::vec2(f32::from(m.right), f32::from(m.bottom)),
        );
        // パレットがリストに重なっていて、その上にポインタがあるときは、リスト側のスクロールを止める。
        let palette_over_pointer = self.thumbbar_palette_block.is_some_and(|r| {
            ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| r.contains(p))
        });
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("entry_list_child").max_rect(inner));
        let mut scroll_area = egui::ScrollArea::vertical().id_salt("entry_list_scroll").auto_shrink([false, false]);
        // スワイプ: マウスでもリストをつかんで動かせる（離した後は慣性で流れる）。サムネバーと同じ。
        // クリックとの判別は egui 側で、一定以上動かすと行のクリック（ジャンプ）は発火しない。
        scroll_area = if palette_over_pointer {
            scroll_area.scroll_source(egui::scroll_area::ScrollSource::NONE)
        } else {
            scroll_area
                .scroll_source(egui::scroll_area::ScrollSource::ALL)
                .on_drag_cursor(egui::CursorIcon::Grabbing)
        };
        let output = scroll_area.show(&mut child, |ui| {
            let mut anchor_rect = None;
            for (i, entry) in entries_snap.iter().enumerate() {
                let is_cur = i as i32 == lo || i as i32 == hi;
                let response = Self::entry_list_row(ui, is_cur, &entry.display_name);
                if scroll_anchor == Some(i) {
                    anchor_rect = Some(response.rect);
                    if smooth {
                        // 中央へ寄せる。先頭・末尾付近は egui が範囲内にクランプする（中央までは行かない）。
                        ui.scroll_to_rect(response.rect, Some(egui::Align::Center));
                    }
                }
                // クリックでそのページへジャンプ（見開きはそのページを含む見開きへ着地）。
                if response.clicked() {
                    jump_to = Some(i as i32);
                }
            }
            anchor_rect
        });

        if smooth {
            ctx.request_repaint();
            self.entry_list_scrolled_lo = Some(lo);
        } else if should_scroll && let Some(anchor_rect) = output.inner {
            // 現在行のコンテンツ上の位置から絶対オフセットを求める。
            // 0..max_offset にクランプすることで、先頭側ではマーカーが
            // 中央まで移動し、中盤だけ中央固定、末尾側では再び下へ移動する。
            let max_offset = (output.content_size.y - output.inner_rect.height()).max(0.0);
            let desired = Self::entry_list_follow_offset(
                output.state.offset.y,
                anchor_rect.center().y,
                output.inner_rect.center().y,
                max_offset,
            );
            let mut state = output.state;
            state.offset.y = desired;
            state.store(ctx, output.id);
            ctx.request_repaint();
            self.entry_list_scrolled_lo = Some(lo);
        }
        if let Some(page) = jump_to {
            self.jump_page_request = Some(page);
            self.thumbbar_last_activity = Instant::now();
            ctx.request_repaint();
        }
    }

    /// 仮想ページを含む spread_lo から、左一覧でスクロール対象にする実在行を求める。
    fn entry_list_scroll_anchor(lo: i32, total: usize) -> Option<usize> {
        (total > 0).then(|| lo.clamp(0, total as i32 - 1) as usize)
    }

    /// 現在行が表示領域中央に来る絶対スクロール量を、先頭・末尾でクランプする。
    fn entry_list_follow_offset(
        current_offset: f32,
        marker_center: f32,
        viewport_center: f32,
        max_offset: f32,
    ) -> f32 {
        (current_offset + marker_center - viewport_center).clamp(0.0, max_offset.max(0.0))
    }

    /// ツールバー項目を cfg.bar_order の順に描画する（top bar / fs_sort_bar 共用）。
    /// 隣接項目のグループが変わる位置にセパレータを挟む（toolbar.rs::BarGroup 参照）。
    fn draw_bar_items(&mut self, ui: &mut egui::Ui, cfg: &mut ViewerConfig) {
        let order = cfg.bar_order;
        let mut prev_group: Option<BarGroup> = None;
        for item in order {
            // 表示対象外の項目は、セパレータごと飛ばす（空の区切りを残さない）
            if item == ViewerBarItem::Rating && !self.rating_bar_visible(cfg) {
                continue;
            }
            if prev_group.is_some_and(|g| g != item.group()) {
                ui.separator();
            }
            prev_group = Some(item.group());
            self.draw_bar_item(ui, cfg, item);
        }
    }

    /// barの採点UIを出すか（アーカイブのみ・スコアリングON時のみ）。
    fn rating_bar_visible(&self, cfg: &ViewerConfig) -> bool {
        crate::rating_overlay::bar_visible(cfg.rating_overlay_enabled, self.is_raw_file, self.is_virtual_book)
    }

    /// barの±0.5ボタンの操作を反映する。巻末オーバーレイと同じ `apply_rating_event` を通すので、
    /// 表示値・DB保存・サムネ評価帯への反映が1経路にまとまり、両者は常に同期する。
    /// 未評価に戻す場合（0）も `Set(0)` で絶対値保存する。巻末の「未評価にする」(`Clear`)と違い、
    /// barからはトーストを出さない（点数表示が即変わるため）。
    fn step_rating_from_bar(&mut self, up: bool) {
        use crate::controller::RatingSaveAction;
        let Some(next) = crate::rating_overlay::step_half(self.rating_half, up) else { return };
        self.rating_half = next;
        self.pending_rating_action = Some(RatingSaveAction::Set(next));
    }

    fn draw_bar_item(&mut self, ui: &mut egui::Ui, cfg: &mut ViewerConfig, item: ViewerBarItem) {
        let t = i18n::t();
        match item {
            ViewerBarItem::SortNatural => {
                // 1ボタンで「行頭番号優先」⇔「層番号優先」を循環する。ラベルは現在のモードを示す。
                let layer = self.sort_key == ViewerSortKey::NaturalLayer;
                let label = if layer { t.sort_natural_layer() } else { t.sort_natural() };
                let selected = layer || self.sort_key == ViewerSortKey::Natural;
                if ui.selectable_label(selected, label).on_hover_text(t.sort_natural_tip()).clicked() {
                    self.sort_key = if self.sort_key == ViewerSortKey::Natural {
                        ViewerSortKey::NaturalLayer
                    } else {
                        ViewerSortKey::Natural
                    };
                    self.sort_entries();
                }
            }
            ViewerBarItem::SortName | ViewerBarItem::SortDate => {
                let (key, label) = match item {
                    ViewerBarItem::SortName => (ViewerSortKey::Name, t.sort_name()),
                    _                       => (ViewerSortKey::Date, t.sort_date()),
                };
                if ui.selectable_label(self.sort_key == key, label).clicked() {
                    self.sort_key = key;
                    self.sort_entries();
                }
            }
            ViewerBarItem::SortStored => {
                let available = self.stored_sort_available();
                let tip = if available { t.sort_stored_tip() } else { t.sort_stored_unavailable_tip() };
                let selected = available && self.sort_key == ViewerSortKey::Stored;
                let clicked = ui
                    .add_enabled_ui(available, |ui| ui.selectable_label(selected, t.sort_stored()))
                    .inner
                    .on_hover_text(tip)
                    .on_disabled_hover_text(tip)
                    .clicked();
                if clicked {
                    self.sort_key = ViewerSortKey::Stored;
                    self.sort_entries();
                }
            }
            ViewerBarItem::SortOrder => {
                ui.label(":");
                let order_label = if self.sort_ascending { t.sort_asc() } else { t.sort_desc() };
                if ui.button(order_label).clicked() {
                    self.sort_ascending = !self.sort_ascending;
                    self.sort_entries();
                }
            }
            // ページ表示モード3択（アイコントグル、選択状態=現在モード）
            ViewerBarItem::PageSingle | ViewerBarItem::SpreadLeft | ViewerBarItem::SpreadRight => {
                let (mode, tip) = match item {
                    ViewerBarItem::PageSingle => (PageMode::Single,      t.page_single()),
                    ViewerBarItem::SpreadLeft => (PageMode::SpreadLeft,  t.page_spread_left()),
                    _                         => (PageMode::SpreadRight, t.page_spread_right()),
                };
                // i18nラベルは "[単ページ]" 形式なのでツールチップでは囲みを外す
                let tip = tip.trim_matches(['[', ']']);
                // 単一画像ファイル直接表示（rawビューアー）では見開き系を選べない
                let enabled = mode == PageMode::Single || !self.is_raw_file();
                ui.add_enabled_ui(enabled, |ui| {
                    if ui.selectable_label(self.page_mode == mode, item.icon().unwrap_or("?"))
                        .on_hover_text(tip)
                        .clicked()
                    {
                        self.set_page_mode_and_toast(mode, cfg);
                    }
                });
            }
            // 見開き1Pシフト（キー4/5と同じ操作のボタン経路）
            ViewerBarItem::SpreadBack | ViewerBarItem::SpreadFwd => {
                let back = item == ViewerBarItem::SpreadBack;
                let (label, tip, can) = if back {
                    ("-1P", t.spread_back(), self.can_shift_backward())
                } else {
                    ("+1P", t.spread_fwd(), self.can_shift_forward())
                };
                let tip = tip.trim_matches(['[', ']']);
                let enabled = self.page_mode != PageMode::Single && !self.is_raw_file() && can;
                if ui.add_enabled(enabled, egui::Button::new(label))
                    .on_hover_text(tip)
                    .clicked()
                {
                    if back { self.shift_offset_backward_and_toast(); } else { self.shift_offset_forward_and_toast(); }
                }
            }
            // ずれ状態の表示専用インジケータ。単ページ時は非表示（決定事項）。
            // 矢印は綴じ方向によるページ進行方向を反映（SpreadRight=左へ進行）
            ViewerBarItem::OffsetIndicator => {
                if self.page_mode == PageMode::Single { return; }
                let text = match (self.page_mode, self.offset.value()) {
                    (_, 0) => "0",
                    (PageMode::SpreadRight, 1) | (PageMode::SpreadLeft, -1) => "←1",
                    _ => "1→",
                };
                ui.label(text);
            }
            // 手動回転CW/CCWボタン（アイコンのみ、i18n対象外）
            ViewerBarItem::RotateCcw | ViewerBarItem::RotateCw => {
                let ccw = item == ViewerBarItem::RotateCcw;
                let tip = if ccw { t.rotate_ccw() } else { t.rotate_cw() };
                if ui.button(item.icon().unwrap_or("?")).on_hover_text(tip).clicked() {
                    if ccw { self.rotate_ccw(cfg); } else { self.rotate_cw(cfg); }
                }
            }
            // トグル2種は幅圧縮のためテキストラベル付きチェックボックスから
            // アイコントグル（選択状態=ON）へ変更。説明はホバーツールチップで補う
            ViewerBarItem::RotationCarry => {
                if ui.selectable_label(cfg.rotation_carry_over, item.icon().unwrap_or("?"))
                    .on_hover_text(t.rotation_carry_over_label())
                    .clicked()
                {
                    cfg.rotation_carry_over = !cfg.rotation_carry_over;
                }
            }
            ViewerBarItem::ExifRotation => {
                let tip = format!(
                    "{}\n{}",
                    t.exif_orientation_toolbar_label(),
                    t.settings_exif_orientation_explain()
                );
                if ui.selectable_label(cfg.exif_orientation_enabled, "EXIF")
                    .on_hover_text(tip)
                    .clicked()
                {
                    cfg.exif_orientation_enabled = !cfg.exif_orientation_enabled;
                }
            }
            // 虫眼鏡のフィット基準軸のサイクル（全体→幅→高さ）。ボタンには現在の基準軸を出し、
            // 幅/高さのときは選択状態にする。押すと虫眼鏡モードも立てる（コマモード中は押しても効かない）。
            ViewerBarItem::FitMode => {
                use crate::magnifier::FitMode;
                let label = match cfg.fit_mode {
                    FitMode::Contain => t.toolbar_fit_mode_contain(),
                    FitMode::Width => t.toolbar_fit_mode_width(),
                    FitMode::Height => t.toolbar_fit_mode_height(),
                };
                if ui.selectable_label(cfg.fit_mode != FitMode::Contain, label)
                    .on_hover_text(t.toolbar_fit_mode_tip())
                    .clicked()
                {
                    cfg.set_fit_mode(cfg.fit_mode.next());
                }
            }
            // ホイール動作（拡大⇔スクロール）。幅/高さフィット中だけ切り替えられる（それ以外はグレー）。
            ViewerBarItem::WheelMode => {
                let enabled = cfg.fit_mode != crate::magnifier::FitMode::Contain && !cfg.koma_on;
                let label = if cfg.wheel_scroll { t.toolbar_wheel_mode_scroll() } else { t.toolbar_wheel_mode_zoom() };
                ui.add_enabled_ui(enabled, |ui| {
                    if ui.selectable_label(cfg.wheel_scroll, label)
                        .on_hover_text(t.toolbar_wheel_mode_tip(enabled))
                        .clicked()
                    {
                        cfg.wheel_scroll = !cfg.wheel_scroll;
                    }
                });
            }
            // OCR/翻訳子ウィンドウの開閉トグル。実際の開閉状態はapp側が持ち、show()呼び出し時に
            // translate_window_openとして受け取って表示にのみ使う（真の状態はここでは変更しない）。
            ViewerBarItem::TranslateToggle => {
                let enabled = self.translate_toggle_enabled;
                ui.add_enabled_ui(enabled, |ui| {
                    if ui.selectable_label(self.translate_window_open, t.toolbar_translate_toggle_label())
                        .on_hover_text(t.toolbar_translate_toggle_tip(enabled))
                        .clicked()
                    {
                        self.pending_toggle_translate_window = true;
                    }
                });
            }
            // 採点: 点数表示＋[-][+]（右側に固める）。値は巻末オーバーレイと共有。
            ViewerBarItem::Rating => {
                if !self.rating_bar_visible(cfg) { return; }
                ui.label(crate::rating_overlay::bar_score_text(self.rating_half, t.rating_bar_unset()));
                let half = self.rating_half;
                let tip = t.rating_bar_step_tip();
                if ui.add_enabled(crate::rating_overlay::step_half(half, false).is_some(), egui::Button::new("-"))
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.step_rating_from_bar(false);
                }
                if ui.add_enabled(crate::rating_overlay::step_half(half, true).is_some(), egui::Button::new("+"))
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.step_rating_from_bar(true);
                }
            }
        }
    }

    fn sort_setting_text(key: ViewerSortKey, ascending: bool, t: i18n::Lang) -> String {
        let key_label = match key {
            ViewerSortKey::Name => t.sort_name(),
            ViewerSortKey::Natural => t.sort_natural(),
            ViewerSortKey::NaturalLayer => t.sort_natural_layer(),
            ViewerSortKey::Date => t.sort_date(),
            ViewerSortKey::Stored => t.sort_stored(),
        };
        let order_label = if ascending { t.sort_asc() } else { t.sort_desc() };
        format!(
            "{} {}",
            key_label.trim_matches(['[', ']']),
            order_label.trim_matches(['[', ']'])
        )
    }

    /// 画像本体の右クリックメニュー（見開き・ソート設定の保存）を描画する
    fn spread_save_context_menu(
        ui: &mut egui::Ui,
        is_virtual_book: bool,
        toggle_enabled: bool,
        toggle_on_init: bool,
        overwrite_enabled: bool,
        action: &mut Option<crate::controller::SpreadSaveAction>,
        sort_toggle_enabled: bool,
        sort_toggle_on_init: bool,
        sort_changed: bool,
        current_sort: (ViewerSortKey, bool),
        sort_action: &mut Option<crate::controller::SortSaveAction>,
        bookmark_toggle_enabled: bool,
        bookmark_toggle_on_init: bool,
        bookmark_action: &mut Option<crate::controller::BookmarkSaveAction>,
        thumbnail_target: Option<&(String, String)>,
        saved_thumbnail_selection: Option<&crate::spread_state::ThumbnailSelection>,
        saved_thumbnail_display: Option<&str>,
        thumbnail_action: &mut Option<crate::controller::ThumbnailSaveAction>,
        favorite_add: &mut bool,
        open_file_detail: &mut bool,
        slideshow_active: bool,
        slideshow_toggle: &mut bool,
        blc_active: bool,
        blc_toggle: &mut bool,
    ) {
        // 「フォルダ本アクセス」の仮想アーカイブでは、実体を持たない仮のフォルダに対して
        // 各種保存系操作を行わせない（永続化しない一貫性を保つ）。
        let toggle_enabled = toggle_enabled && !is_virtual_book;
        let overwrite_enabled = overwrite_enabled && !is_virtual_book;
        let sort_toggle_enabled = sort_toggle_enabled && !is_virtual_book;
        let bookmark_toggle_enabled = bookmark_toggle_enabled && !is_virtual_book;
        let thumbnail_target = if is_virtual_book { None } else { thumbnail_target };

        let t = i18n::t();
        let mut toggle_on = toggle_on_init;
        ui.add_enabled_ui(toggle_enabled, |ui| {
            if ui.checkbox(&mut toggle_on, t.spread_save_toggle_label()).changed() {
                *action = Some(if toggle_on {
                    crate::controller::SpreadSaveAction::Enable
                } else {
                    crate::controller::SpreadSaveAction::Disable
                });
            }
        });
        ui.add_enabled_ui(overwrite_enabled, |ui| {
            if ui.button(t.spread_save_overwrite_label()).clicked() {
                *action = Some(crate::controller::SpreadSaveAction::Overwrite);
            }
        });
        let mut sort_toggle_on = sort_toggle_on_init;
        ui.add_enabled_ui(sort_toggle_enabled, |ui| {
            if ui.checkbox(&mut sort_toggle_on, t.sort_save_toggle_label()).changed() {
                *sort_action = Some(if sort_toggle_on {
                    crate::controller::SortSaveAction::Enable
                } else {
                    crate::controller::SortSaveAction::Disable
                });
            }
        });
        let sort_text = Self::sort_setting_text(current_sort.0, current_sort.1, t);
        let changed_suffix = if sort_changed {
            format!("（{}）", t.sort_save_changed_label())
        } else {
            String::new()
        };
        ui.label(format!("{} : {}{}", t.sort_save_new_label(), sort_text, changed_suffix));
        let mut bookmark_toggle_on = bookmark_toggle_on_init;
        ui.add_enabled_ui(bookmark_toggle_enabled, |ui| {
            if ui.checkbox(&mut bookmark_toggle_on, t.bookmark_save_toggle_label()).changed() {
                *bookmark_action = Some(if bookmark_toggle_on {
                    crate::controller::BookmarkSaveAction::Enable
                } else {
                    crate::controller::BookmarkSaveAction::Disable
                });
            }
        });
        // 3項目は排他的なプリセット。チェック状態は右クリックしたページではなく、
        // アーカイブに保存済みの生成方法を表す。
        let saved_kind = saved_thumbnail_selection.map(|selection| selection.source_kind);
        let mut add_thumbnail_choice = |
            ui: &mut egui::Ui,
            kind: crate::spread_state::ThumbnailSourceKind,
            label: &str,
        | {
            let mut checked = saved_kind == Some(kind);
            ui.add_enabled_ui(thumbnail_target.is_some(), |ui| {
                if ui.checkbox(&mut checked, label).changed() {
                    *thumbnail_action = if checked {
                        thumbnail_target.map(|(entry_name, _)| {
                            crate::controller::ThumbnailSaveAction::Enable {
                                selection: crate::spread_state::ThumbnailSelection {
                                    entry_name: entry_name.clone(),
                                    source_kind: kind,
                                },
                            }
                        })
                    } else {
                        Some(crate::controller::ThumbnailSaveAction::Disable)
                    };
                }
            });
        };
        add_thumbnail_choice(
            ui,
            crate::spread_state::ThumbnailSourceKind::Full,
            t.thumbnail_register_page_label(),
        );
        ui.indent("thumbnail_half_presets", |ui| {
            add_thumbnail_choice(
                ui,
                crate::spread_state::ThumbnailSourceKind::LeftHalf,
                t.thumbnail_register_left_half_label(),
            );
            add_thumbnail_choice(
                ui,
                crate::spread_state::ThumbnailSourceKind::RightHalf,
                t.thumbnail_register_right_half_label(),
            );
        });
        let saved_display = saved_thumbnail_display
            .map(Self::thumbnail_status_name)
            .unwrap_or_else(|| t.thumbnail_default_label().to_string());
        let saved_display = match saved_kind {
            Some(crate::spread_state::ThumbnailSourceKind::LeftHalf) => {
                format!("{}［{}］", saved_display, t.thumbnail_left_generated_label())
            }
            Some(crate::spread_state::ThumbnailSourceKind::RightHalf) => {
                format!("{}［{}］", saved_display, t.thumbnail_right_generated_label())
            }
            _ => saved_display,
        };
        let status_response = ui.label(format!(
            "{}: {}",
            t.thumbnail_current_label(),
            saved_display,
        ));
        if let Some(full_name) = saved_thumbnail_display {
            let full_name = match saved_kind {
                Some(crate::spread_state::ThumbnailSourceKind::LeftHalf) => {
                    format!("{}［{}］", full_name, t.thumbnail_left_generated_label())
                }
                Some(crate::spread_state::ThumbnailSourceKind::RightHalf) => {
                    format!("{}［{}］", full_name, t.thumbnail_right_generated_label())
                }
                _ => full_name.to_string(),
            };
            status_response.on_hover_text(full_name);
        }
        ui.separator();
        let mut slideshow_checked = slideshow_active;
        if ui.checkbox(&mut slideshow_checked, t.slideshow_toggle_label()).changed() {
            *slideshow_toggle = true;
            ui.close();
        }
        ui.separator();
        ui.add_enabled_ui(!is_virtual_book, |ui| {
            if ui.button(t.favorite_quick_add_label()).clicked() {
                *favorite_add = true;
                ui.close();
            }
        });
        if ui.button(t.file_detail_menu()).clicked() {
            *open_file_detail = true;
            ui.close();
        }
        ui.separator();
        let mut blc_checked = blc_active;
        if ui.checkbox(&mut blc_checked, t.blue_light_cut_toggle_label()).changed() {
            *blc_toggle = true;
            ui.close();
        }
    }

    fn thumbnail_status_name(display_name: &str) -> String {
        let stem = std::path::Path::new(display_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(display_name);
        let chars: Vec<char> = stem.chars().collect();
        const KEEP: usize = 16;
        if chars.len() <= KEEP * 2 + 3 {
            stem.to_string()
        } else {
            format!("{}...{}", chars[..KEEP].iter().collect::<String>(), chars[chars.len() - KEEP..].iter().collect::<String>())
        }
    }

    /// 虫眼鏡の表示対象（外接サイズ・識別子）。単ページは回転後の外接サイズ。
    fn magnifier_target(&self, frame: &RenderFrame) -> Option<crate::magnifier::MagnifierTarget> {
        if !frame.magnifier {
            return None;
        }
        let size = |t: &Option<egui::TextureHandle>| t.as_ref().map(|t| t.size_vec2());
        let lo = self.spread_lo();
        match frame.page_mode {
            PageMode::Single => Some(crate::magnifier::single_target(size(&frame.tex_lo)?, frame.rotation_angle, lo)),
            // 左右は描画側（render_spread の呼び出し）と同じ並び。
            PageMode::SpreadLeft => crate::magnifier::spread_target(size(&frame.tex_lo), size(&frame.tex_hi), frame.rotation_angle, lo, 1),
            PageMode::SpreadRight => crate::magnifier::spread_target(size(&frame.tex_hi), size(&frame.tex_lo), frame.rotation_angle, lo, 2),
        }
    }

    /// コマ送り（`forward`）/コマ戻しを1回行う。同じページ内なら次/前のコマへのアニメーションを始め、
    /// ページの端を越えるなら通常のページ送り/戻しにして、到着位置（先頭/最終コマ）を予約する。
    /// 送れない端では何も起きない。虫眼鏡の幾何がまだ無い（テクスチャ待ち）ときは通常のページ送り。
    fn koma_step(&mut self, forward: bool, is_spread: bool, step: i32, total: i32) {
        // アニメーション中は、コマ送りの入力を完了まで受け付けない。
        if self.koma_tween.is_some() {
            return;
        }
        let grid = match (self.magnifier_view, self.koma_geom) {
            (Some(view), Some((img, vp))) => Some((view, crate::koma::KomaGrid::new(img * view.scale, vp, self.koma_read_dir()))),
            _ => None,
        };
        let movement = grid.as_ref().map(|(view, g)| if forward { g.next(view.offset) } else { g.prev(view.offset) });
        match movement {
            Some(crate::koma::KomaMove::To(offset)) => {
                if let (Some(v), Some((_, vp))) = (self.magnifier_view, self.koma_geom) {
                    self.koma_tween = Some(KomaTween { from: v.offset, to: offset, scale: v.scale, viewport: vp, start: None });
                }
                self.koma_moved = true;
            }
            Some(crate::koma::KomaMove::PageBoundary) | None => {
                let can = if forward { self.can_advance_page(step, total) } else { self.can_retreat_page(is_spread, step) };
                if !can {
                    return;
                }
                if forward {
                    self.advance_page(step, total);
                } else {
                    self.retreat_page(is_spread, step);
                }
                self.koma_arrive_last = !forward;
                self.koma_moved = true;
            }
        }
    }

    /// コマ送りの基準倍率（高さフィット相対）を、いまの倍率で更新する。
    /// ユーザーが拡縮した時だけ呼ぶ（ページ跨ぎの範囲丸めで基準が動かないように）。
    fn update_koma_base(&mut self, cfg: &mut crate::magnifier::MagnifierConfig, scale: f32, page_h: f32, viewport_h: f32) {
        let rel = crate::koma::height_rel_from_scale(scale, page_h, viewport_h);
        if cfg.koma_height_rel() != cfg.set_koma_height_rel(rel) {
            self.magnifier_settings_dirty = true;
        }
    }

    /// コマ送りの行内の読み順。右綴じは右→左、左綴じ・単ページは左→右。
    fn koma_read_dir(&self) -> crate::koma::ReadDir {
        match self.page_mode {
            PageMode::SpreadRight => crate::koma::ReadDir::RightToLeft,
            _ => crate::koma::ReadDir::LeftToRight,
        }
    }

    /// 虫眼鏡ビューの更新（毎フレーム、描画前）。作り直し・窓サイズ追従・ホイール拡縮を行い、
    /// scroll_offset の押し込みが必要なら `magnifier_offset_dirty` を立てる。
    /// `wheel_anchor`（拡縮の基準点・画面座標）が None（パレット上など）ならホイールを無視する。
    /// ビューポート外も無視。
    fn update_magnifier(
        &mut self,
        viewport: egui::Rect,
        target: Option<crate::magnifier::MagnifierTarget>,
        wheel_anchor: Option<egui::Pos2>,
        wheel_notches: f32,
        wheel_scroll_px: f32,
        cfg: &mut crate::magnifier::MagnifierConfig,
        koma_on: bool,
        fit_mode: crate::magnifier::FitMode,
        time: f64,
    ) {
        use crate::magnifier::{carried_view, fit_mode_view, fit_scale, fit_scale_for, notch_scale, rescale_for_new_texture, fit_stops, zoom_about, clamp_offset, MagnifierView, FIT_EPS};
        if !koma_on {
            self.koma_was_on = false;
        }
        let Some(target) = target else {
            self.magnifier_view = None;
            self.koma_geom = None;
            self.koma_tween = None;
            return;
        };
        let img = target.img;
        let vp = viewport.size();
        let fit = fit_scale(vp, img);
        // 幅/高さフィットの倍率（contain のときは fit と同じ）。コマモード中は contain に固定する。
        let fit_mode = if koma_on { crate::magnifier::FitMode::Contain } else { fit_mode };
        let mode_changed = self.magnifier_fit_mode != fit_mode;
        self.magnifier_fit_mode = fit_mode;
        let mode_fit = fit_scale_for(fit_mode, vp, img);
        let mut range = cfg.scale_range(fit);
        // 幅/高さフィット倍率は contain 以上。上限が足りないときは広げて、フィット自体は必ず表現できるようにする。
        range.1 = range.1.max(mode_fit);

        let had_view = self.magnifier_view.is_some() && self.magnifier_key == Some(target.key);
        let mut view = match self.magnifier_view {
            // フィット基準軸が切り替わった: 同じページのまま、新しい基準のフィットへ作り直す（拡大中でも戻る）。
            Some(_) if self.magnifier_key == Some(target.key) && mode_changed => {
                self.magnifier_offset_dirty = true;
                if fit_mode == crate::magnifier::FitMode::Contain {
                    MagnifierView::fit(vp, img)
                } else {
                    let rtl = self.koma_read_dir() == crate::koma::ReadDir::RightToLeft;
                    fit_mode_view(fit_mode, vp, img, range, rtl, false)
                }
            }
            Some(mut v) if self.magnifier_key == Some(target.key) => {
                // 原寸デコードへの差し替えなどで解像度が変わったら、画面上の大きさを
                // 保つよう倍率を換算する（スクロール位置は画面px基準なのでそのまま）。
                if self.magnifier_ref_len != target.ref_len {
                    v.scale = rescale_for_new_texture(v.scale, self.magnifier_ref_len, target.ref_len);
                }
                // コマモード: 窓の寸法（幅・高さ）が変わったら、基準倍率（高さフィット相対）から倍率を決め直し、
                // 超過分の自動縮小をもう一度査定する（ページを開き直したときと同じ結果になる）。位置（画面px）は
                // 倍率と同じ比率で伸縮して、見ている場所が大きくずれないようにする。基準倍率が無いときは、
                // 高さの比だけで伸縮する。
                if koma_on
                    && let Some((_, prev_vp)) = self.koma_geom
                    && prev_vp.y > 0.0
                    && prev_vp != vp
                    && v.scale > 0.0
                {
                    let new_scale = match cfg.koma_height_rel() {
                        Some(rel) => {
                            let raw = crate::koma::scale_from_height_rel(rel, img.y, vp.y).clamp(range.0, range.1);
                            koma_assessed_scale(cfg, raw, None, img, vp, range)
                        }
                        None => v.scale * vp.y / prev_vp.y,
                    };
                    v.offset *= new_scale / v.scale;
                    v.scale = new_scale;
                    self.magnifier_offset_dirty = true;
                }
                // フィット表示のままなら窓サイズ変更にフィット倍率で追従する。
                // それ以外は範囲内へ丸め、スクロール範囲も収め直す。
                let scale = if self.magnifier_at_fit { mode_fit } else { v.scale.clamp(range.0, range.1) };
                if scale != v.scale {
                    self.magnifier_offset_dirty = true;
                }
                clamp_offset(MagnifierView { scale, offset: v.offset }, vp, img)
            }
            _ => {
                // ページ送りなら倍率を引き継ぐ（表示形式・回転が変わったときはフィットから）。
                let carried = match (self.magnifier_key, self.magnifier_carry_rel) {
                    (Some(prev), Some(rel)) if target.key.is_page_turn_from(prev) => Some(rel),
                    _ => None,
                };
                self.magnifier_key = Some(target.key);
                self.magnifier_offset_dirty = true;
                self.magnifier_bar_active_at = None;
                self.koma_tween = None;
                let arrive_last = std::mem::take(&mut self.koma_arrive_last);
                match (koma_on.then(|| cfg.koma_height_rel()).flatten(), carried) {
                    // コマモード: 基準倍率（高さ相対）でフレームを維持し、先頭コマ（戻りなら最終コマ）へ置く。
                    // ページの大きさや、見開き・回転の切替後でも、同じ式でフレームの大きさを保つ。
                    (Some(rel), _) => {
                        // 数％の超過でコマが増えるなら、縦横比を保ったまま縮小して収める。ページを開くたび
                        // （ビューの作り直しのたび）に、そのページの寸法で査定する。基準倍率は書き換えない。
                        let raw = crate::koma::scale_from_height_rel(rel, img.y, vp.y).clamp(range.0, range.1);
                        let scale = koma_assessed_scale(cfg, raw, None, img, vp, range);
                        let grid = crate::koma::KomaGrid::new(img * scale, vp, self.koma_read_dir());
                        MagnifierView { scale, offset: if arrive_last { grid.last() } else { grid.first() } }
                    }
                    // 進行方向と逆の端・上端から始める（既存の原寸見開きと同じ慣例）。
                    // 幅/高さフィット: 引き継ぎは使わず、ページごとにフィットし直す。開始位置は読み方向側の端
                    // （戻りで入ったときは逆端）。
                    (None, _) if fit_mode != crate::magnifier::FitMode::Contain => {
                        let back = self.anim_dir < 0;
                        let rtl = self.koma_read_dir() == crate::koma::ReadDir::RightToLeft;
                        fit_mode_view(fit_mode, vp, img, range, rtl != back, back)
                    }
                    (None, Some(rel)) => carried_view(rel, fit, range, vp, img, self.anim_dir < 0),
                    (None, None) => MagnifierView::fit(vp, img),
                }
            }
        };

        // コマ移動のアニメーション。モードOFF・倍率や窓寸法の変化で打ち切り、そうでなければ進行度に応じた
        // オフセットを毎フレーム押し込む。完了フレームで目標位置ぴったりになる。
        if !koma_on {
            self.koma_tween = None;
        }
        if let Some(tw) = self.koma_tween
            && (tw.scale != view.scale || tw.viewport != vp)
        {
            self.koma_tween = None;
        }
        if let Some(tw) = self.koma_tween.as_mut() {
            let start = *tw.start.get_or_insert(time);
            let t = ((time - start) / crate::koma::TWEEN_SECS) as f32;
            view.offset = crate::koma::lerp_offset(tw.from, tw.to, crate::koma::tween_progress(t));
            self.magnifier_offset_dirty = true;
            if t >= 1.0 {
                self.koma_tween = None;
            }
        }

        // コマモードのON直後: 拡大表示中だったなら、いまの倍率を基準倍率として取り込む（保存対象）。
        // 拡大表示に入りたてで、前回の基準倍率があるなら、上のビュー作り直しがその倍率で先頭コマへ置いている。
        if koma_on && !self.koma_was_on && (had_view || cfg.koma_height_rel().is_none()) {
            self.update_koma_base(cfg, view.scale, img.y, vp.y);
        }
        if koma_on {
            self.koma_was_on = true;
        }

        if wheel_notches != 0.0
            && self.koma_tween.is_none()
            && let Some(p) = wheel_anchor.filter(|p| viewport.contains(*p))
        {
            let next = notch_scale(view.scale, wheel_notches, cfg.notch_ratio(), range, &fit_stops(fit, mode_fit));
            if next != view.scale {
                // コマモード: 選んだ倍率が新しい基準倍率（縮小前）。表示する倍率は、超過分の自動縮小を査定した値。
                let mut target_scale = next;
                if koma_on {
                    self.update_koma_base(cfg, next, img.y, vp.y);
                    target_scale = koma_assessed_scale(cfg, next, Some(view.scale), img, vp, range);
                }
                view = zoom_about(view, p - viewport.min, vp, img, target_scale);
                self.magnifier_offset_dirty = true;
            }
        }

        // ホイールスクロール（幅/高さフィット中・スクロール指定）: 溢れる軸（幅フィット=縦、高さフィット=横）へ
        // 動かす。下回し（負）で先へ進む。端で止まるだけで、ページは送らない。
        if wheel_scroll_px != 0.0
            && self.koma_tween.is_none()
            && fit_mode != crate::magnifier::FitMode::Contain
            && wheel_anchor.is_some_and(|p| viewport.contains(p))
        {
            let mut next = view;
            match fit_mode {
                crate::magnifier::FitMode::Width => next.offset.y -= wheel_scroll_px,
                _ => next.offset.x -= wheel_scroll_px,
            }
            let next = clamp_offset(next, vp, img);
            if next.offset != view.offset {
                view = next;
                self.magnifier_offset_dirty = true;
            }
        }

        self.magnifier_at_fit = (view.scale - mode_fit).abs() <= FIT_EPS;
        self.magnifier_ref_len = target.ref_len;
        self.magnifier_view = Some(view);
        self.koma_geom = Some((img, vp));
    }

    /// ホイールをスクロールに使うか。トグルがONで、幅/高さフィット中かつコマモードでないときだけ有効。
    pub(crate) fn wheel_scroll_effective(cfg: &ViewerConfig) -> bool {
        cfg.wheel_scroll && cfg.fit_mode != crate::magnifier::FitMode::Contain && !cfg.koma_on
    }

    /// 虫眼鏡カーソルの画像（画面の拡大率に合わせた大きさ）。同じ大きさの間は使い回す。
    fn magnifier_cursor_image(&mut self, pixels_per_point: f32) -> egui::CustomCursorImage {
        let size = crate::magnifier_cursor::cursor_size_for_scale(pixels_per_point);
        if let Some((cached_size, image)) = &self.magnifier_cursor
            && *cached_size == size
        {
            return image.clone();
        }
        let bitmap = crate::magnifier_cursor::magnifier_cursor(size);
        let image = egui::CustomCursorImage {
            rgba: std::sync::Arc::from(bitmap.rgba),
            size: [size as u16, size as u16],
            hotspot: [bitmap.hotspot.0 as u16, bitmap.hotspot.1 as u16],
        };
        self.magnifier_cursor = Some((size, image.clone()));
        image
    }

    /// 虫眼鏡のスライダーバー（下端中央・前面レイヤー）。倍率はフィット〜上限を対数で割り当て、
    /// 目盛りは原寸(100%)基準。操作は表示中心基準の拡縮。全体を click+drag の土台で覆い、
    /// 背面（画像のドラッグ・クリック・端ゾーン）へイベントを通さない。
    /// 自動ハイド中は描画だけをやめ、吸収は続ける（ホバーで再表示される）。
    /// モード終了ボタンが押されたら true を返す（モードのOFFは呼び出し側が行う）。
    #[allow(clippy::too_many_arguments)]
    fn draw_magnifier_bar(
        &mut self,
        ctx: &egui::Context,
        viewport: egui::Rect,
        target: Option<crate::magnifier::MagnifierTarget>,
        rects: &crate::magnifier::BarRects,
        pointer_in_bar: bool,
        wheel_active: bool,
        time: f64,
        cfg: &mut crate::magnifier::MagnifierConfig,
    ) -> bool {
        use crate::magnifier::*;
        let (Some(target), Some(view)) = (target, self.magnifier_view) else { return false };
        let img = target.img;
        let vp = viewport.size();
        let fit = fit_scale(vp, img);
        let mode_fit = fit_scale_for(self.magnifier_fit_mode, vp, img);
        let mut range = cfg.scale_range(fit);
        range.1 = range.1.max(mode_fit);

        if wheel_active || pointer_in_bar {
            self.magnifier_bar_active_at = Some(time);
        }
        let last_active = *self.magnifier_bar_active_at.get_or_insert(time);
        let idle = (time - last_active).max(0.0) as f32;
        let alpha = bar_alpha(idle, cfg.autohide_secs(), pointer_in_bar);
        if alpha > 0.0 && !pointer_in_bar {
            let remaining = cfg.autohide_secs() - idle;
            if remaining > 0.0 {
                ctx.request_repaint_after(Duration::from_secs_f32(remaining + 0.02));
            } else {
                ctx.request_repaint(); // フェード中
            }
        }

        let track = track_rect(rects.body);
        let enabled = range.1 > range.0;
        let mut pressed_x: Option<f32> = None;
        let (mut step_clicked, mut detail_clicked, mut exit_clicked) = (false, false, false);
        let lang = crate::i18n::t();
        let (step_label, detail_on, ratio) = (cfg.notch_step().label(), cfg.detail_ticks(), cfg.notch_ratio());
        egui::Area::new(egui::Id::new("magnifier_bar"))
            .order(egui::Order::Foreground)
            .fixed_pos(rects.total.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.allocate_rect(rects.total, egui::Sense::hover());
                // 土台: バー全体（ホバー拡張ぶんを含む）のクリック・ドラッグを握りつぶす。
                ui.interact(
                    rects.total.expand(BAR_HOVER_SLOP),
                    egui::Id::new("magnifier_bar_backstop"),
                    egui::Sense::click_and_drag(),
                );
                let body_resp = ui.interact(rects.body, egui::Id::new("magnifier_bar_body"), egui::Sense::click_and_drag());
                if enabled && body_resp.is_pointer_button_down_on() {
                    pressed_x = ui.input(|i| i.pointer.interact_pos()).map(|p| p.x);
                }
                // ボタン: ホバーで再表示されるので、非表示中に押されることはない。
                let step_resp = rects.step_button.map(|r| {
                    ui.interact(r, egui::Id::new("magnifier_step_btn"), egui::Sense::click())
                        .on_hover_text(lang.magnifier_notch_step_hint())
                });
                let detail_resp = rects.detail_button.map(|r| {
                    ui.interact(r, egui::Id::new("magnifier_detail_btn"), egui::Sense::click())
                        .on_hover_text(lang.magnifier_detail_hint())
                });
                let exit_resp = rects.exit_button.map(|r| {
                    ui.interact(r, egui::Id::new("magnifier_exit_btn"), egui::Sense::click())
                        .on_hover_text(lang.magnifier_exit_hint())
                });
                step_clicked = step_resp.as_ref().is_some_and(|r| r.clicked());
                detail_clicked = detail_resp.as_ref().is_some_and(|r| r.clicked());
                exit_clicked = exit_resp.as_ref().is_some_and(|r| r.clicked());
                if alpha <= 0.0 {
                    return;
                }
                let a = |base: u8| (base as f32 * alpha).round() as u8;
                let painter = ui.painter();
                painter.rect_filled(rects.total, 6.0, egui::Color32::from_black_alpha(a(200)));
                let paint_button = |rect: Option<egui::Rect>, resp: &Option<egui::Response>, text: &str| {
                    let (Some(rect), Some(resp)) = (rect, resp) else { return };
                    let fill = egui::Color32::from_white_alpha(a(if resp.hovered() { 70 } else { 35 }));
                    painter.rect_filled(rect, 4.0, fill);
                    painter.text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        text,
                        egui::FontId::proportional(11.0),
                        egui::Color32::from_white_alpha(a(235)),
                    );
                };
                paint_button(rects.step_button, &step_resp, step_label);
                paint_button(rects.detail_button, &detail_resp, lang.magnifier_detail_button_label(detail_on));
                paint_button(rects.exit_button, &exit_resp, lang.magnifier_exit_button_label());

                let cy = track.center().y;
                let x_of = |scale: f32| track.left() + scale_to_t(scale, range) * track.width();
                painter.line_segment(
                    [egui::pos2(track.left(), cy), egui::pos2(track.right(), cy)],
                    egui::Stroke::new(2.0, egui::Color32::from_white_alpha(a(110))),
                );
                let thumb_x = x_of(view.scale);
                let label_y = rects.body.top() + BAR_LABEL_H / 2.0;
                let label_font = egui::FontId::proportional(10.0);
                for tick in tick_scales(range, detail_on, ratio) {
                    let x = x_of(tick);
                    let is_actual = (tick - ACTUAL_SCALE).abs() < 1e-3;
                    let half = if is_actual { 6.0 } else { 3.5 };
                    let color = if is_actual {
                        egui::Color32::from_rgba_unmultiplied(230, 169, 79, a(230))
                    } else {
                        egui::Color32::from_white_alpha(a(140))
                    };
                    painter.line_segment([egui::pos2(x, cy - half), egui::pos2(x, cy + half)], egui::Stroke::new(1.5, color));
                    // 詳細は目盛りが密なので、数値は原寸(100%)だけに付ける。
                    if (!detail_on || is_actual) && (x - thumb_x).abs() > 26.0 {
                        painter.text(egui::pos2(x, label_y), egui::Align2::CENTER_CENTER, format_percent(tick), label_font.clone(), color);
                    }
                }
                // フィット倍率（入場時倍率）の位置。原寸と重なるときは原寸の目盛りに任せる。
                // 幅/高さフィット中は、その倍率の位置にも同じ印を付ける。
                for mark in [fit, mode_fit] {
                    if (mark - ACTUAL_SCALE).abs() > 1e-3 {
                        let x = x_of(mark);
                        painter.line_segment(
                            [egui::pos2(x, cy - 6.0), egui::pos2(x, cy + 6.0)],
                            egui::Stroke::new(1.5, egui::Color32::from_rgba_unmultiplied(110, 190, 240, a(230))),
                        );
                    }
                }
                let radius = (track.height() / 2.0 - 1.0).clamp(3.0, 7.0);
                painter.circle_filled(egui::pos2(thumb_x, cy), radius, egui::Color32::from_white_alpha(a(240)));
                let value_x = thumb_x.clamp(rects.body.left() + 20.0, rects.body.right() - 20.0);
                painter.text(
                    egui::pos2(value_x, label_y),
                    egui::Align2::CENTER_CENTER,
                    format_percent(view.scale),
                    egui::FontId::proportional(11.0),
                    egui::Color32::from_white_alpha(a(255)),
                );
            });

        if step_clicked {
            cfg.cycle_notch_step();
        }
        if detail_clicked {
            cfg.toggle_detail_ticks();
        }
        if step_clicked || detail_clicked {
            self.magnifier_settings_dirty = true;
            self.magnifier_bar_active_at = Some(time);
        }
        if exit_clicked {
            return true;
        }

        if let Some(x) = pressed_x {
            let target = slider_scale_at(x, (track.left(), track.right()), range, BAR_ACTUAL_MAGNET_PX, &fit_stops(fit, mode_fit));
            if (target - view.scale).abs() > 1e-6 {
                self.magnifier_view = Some(zoom_about(view, vp / 2.0, vp, img, target));
                self.magnifier_offset_dirty = true;
                self.magnifier_at_fit = (target - mode_fit).abs() <= FIT_EPS;
            }
            self.magnifier_bar_active_at = Some(time);
        }
        false
    }

    fn render_single(
        &mut self,
        ui: &mut egui::Ui,
        tex: &Option<egui::TextureHandle>,
        zoom_actual: bool,
        angle_deg: i32,
        double_clicked: &mut bool,
        single_clicked: &mut bool,
    ) {
        let toggle_enabled = self.spread_save_toggle_enabled();
        let toggle_on = self.spread_save_toggle_on();
        let overwrite_enabled = self.spread_overwrite_enabled();
        let sort_toggle_enabled = self.sort_save_toggle_enabled();
        let sort_toggle_on = self.sort_save_toggle_on();
        let bookmark_toggle_enabled = self.bookmark_save_toggle_enabled();
        let bookmark_toggle_on = self.bookmark_save_toggle_on();
        let sort_changed = self.sort_save_changed();
        let current_sort = self.current_sort_snapshot();
        if let Some(tex) = tex {
            let [img_w, img_h] = tex.size();
            // 虫眼鏡の有効中は、原寸表示と同じスクロール描画に倍率だけ差し込む。
            let magnifier = self.magnifier_view;
            if zoom_actual || magnifier.is_some() {
                // ビューポートより画像が小さい場合は中央寄せ、大きい場合はスクロール領域いっぱいに
                // 敷いて従来どおりの原寸表示にする。90/270度時は回転後の外接サイズで
                // スクロール範囲を確保してから、その中心を軸に回転させる（等倍・拡縮なし）。
                let outer_available = ui.available_size();
                // スクロールバー操作に加え、画像を直接D&D（フリック）してビューポート内へ
                // 引き込む操作にも対応する（マウスでも常時有効化。標準はタッチ限定）。
                // ホイールはページ送り専用に譲る（見開き原寸と同様、ここで拾うと二重に効く）。
                let mut scroll_area = egui::ScrollArea::both()
                    .scroll_source(egui::containers::scroll_area::ScrollSource {
                        scroll_bar: true,
                        drag: egui::containers::scroll_area::DragScroll::Always,
                        mouse_wheel: false,
                    });
                // 拡縮・作り直しをしたフレームだけオフセットを押し込む（毎フレーム押すとドラッグを上書きする）。
                if let Some(m) = magnifier
                    && self.magnifier_offset_dirty
                {
                    scroll_area = scroll_area.scroll_offset(m.offset);
                }
                let scroll_out = scroll_area.show(ui, |ui| {
                    let scale = magnifier.map_or(1.0, |m| m.scale);
                    let img_size = egui::vec2(img_w as f32, img_h as f32) * scale;
                    let rotated_size = if angle_deg == 90 || angle_deg == 270 {
                        egui::vec2(img_size.y, img_size.x)
                    } else {
                        img_size
                    };
                    let content_size = rotated_size.max(outer_available);
                    let (content_rect, resp) = ui.allocate_exact_size(content_size, egui::Sense::click());
                    let bbox = egui::Rect::from_min_size(
                        content_rect.min + (content_size - rotated_size) / 2.0,
                        rotated_size,
                    );
                    if angle_deg == 0 {
                        ui.painter().image(tex.id(), bbox, FULL_UV, egui::Color32::WHITE);
                    } else {
                        Self::paint_texture_rotated_at(ui.painter(), tex, bbox.center(), scale, angle_deg);
                    }
                    let menu_open = resp.context_menu_opened() || self.tool_palette_menu_open;
                    if !menu_open {
                        if resp.double_clicked() { *double_clicked = true; }
                        if resp.clicked() && !resp.double_clicked() { *single_clicked = true; }
                    }
                    if resp.secondary_clicked() && !self.tool_palette_menu_open {
                        self.set_thumbnail_context(Some(self.spread_lo()));
                    }
                    let thumbnail_target = self.thumbnail_context_entry.as_ref();
                    let saved_thumbnail_selection = self.saved_thumbnail_selection.as_ref();
                    let saved_thumbnail_display = self.saved_thumbnail_display_name();
                    let slideshow_active = self.is_slideshow_active();
                    let blc_active = self.is_blc_active();
                    let action = &mut self.pending_spread_action;
                    let sort_action = &mut self.pending_sort_action;
                let bookmark_action = &mut self.pending_bookmark_action;
                    let thumbnail_action = &mut self.pending_thumbnail_action;
                    let favorite_add = &mut self.pending_favorite_add;
                    let open_file_detail = &mut self.pending_open_file_detail;
                    let slideshow_toggle = &mut self.pending_slideshow_toggle;
                    let blc_toggle = &mut self.pending_blc_toggle;
                    egui::Popup::context_menu(&resp)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| Self::spread_save_context_menu(ui, self.is_virtual_book, toggle_enabled, toggle_on, overwrite_enabled, action, sort_toggle_enabled, sort_toggle_on, sort_changed, current_sort, sort_action, bookmark_toggle_enabled, bookmark_toggle_on, bookmark_action, thumbnail_target, saved_thumbnail_selection, saved_thumbnail_display.as_deref(), thumbnail_action, favorite_add, open_file_detail, slideshow_active, slideshow_toggle, blc_active, blc_toggle));
                });
                // ドラッグ・スクロールバーでの移動を虫眼鏡ビューへ取り込む。
                if let Some(m) = self.magnifier_view.as_mut() {
                    m.offset = scroll_out.state.offset;
                }
                self.magnifier_offset_dirty = false;
            } else {
                let available = ui.available_size();
                let bounds = egui::Rect::from_min_size(ui.cursor().left_top(), available);
                let _fit = Self::paint_page_rotated(ui.painter(), tex, bounds, angle_deg);
                // 見開き表示と同様、左クリック／ダブルクリックも表示領域全体（画像周囲の
                // 余白含む）で受け付ける。画像本体への限定は原寸切替が阻害される
                // 原因になっていたため撤去（右クリックメニューは元々全域対応済み）。
                let resp  = ui.allocate_rect(bounds, egui::Sense::click());
                let menu_open = resp.context_menu_opened() || self.tool_palette_menu_open;
                if !menu_open {
                    if resp.double_clicked() { *double_clicked = true; }
                    if resp.clicked() && !resp.double_clicked() { *single_clicked = true; }
                }
                if resp.secondary_clicked() && !self.tool_palette_menu_open {
                    self.set_thumbnail_context(Some(self.spread_lo()));
                }
                let thumbnail_target = self.thumbnail_context_entry.as_ref();
                let saved_thumbnail_selection = self.saved_thumbnail_selection.as_ref();
                let saved_thumbnail_display = self.saved_thumbnail_display_name();
                let slideshow_active = self.is_slideshow_active();
                let blc_active = self.is_blc_active();
                let action = &mut self.pending_spread_action;
                let sort_action = &mut self.pending_sort_action;
                let bookmark_action = &mut self.pending_bookmark_action;
                let thumbnail_action = &mut self.pending_thumbnail_action;
                let favorite_add = &mut self.pending_favorite_add;
                let open_file_detail = &mut self.pending_open_file_detail;
                let slideshow_toggle = &mut self.pending_slideshow_toggle;
                let blc_toggle = &mut self.pending_blc_toggle;
                egui::Popup::context_menu(&resp)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| Self::spread_save_context_menu(ui, self.is_virtual_book, toggle_enabled, toggle_on, overwrite_enabled, action, sort_toggle_enabled, sort_toggle_on, sort_changed, current_sort, sort_action, bookmark_toggle_enabled, bookmark_toggle_on, bookmark_action, thumbnail_target, saved_thumbnail_selection, saved_thumbnail_display.as_deref(), thumbnail_action, favorite_add, open_file_detail, slideshow_active, slideshow_toggle, blc_active, blc_toggle));
            }
        } else {
            let rect = egui::Rect::from_min_size(ui.cursor().left_top(), ui.available_size());
            let resp = ui.allocate_rect(rect, egui::Sense::click());
            ui.painter().rect_filled(rect, 0.0, egui::Color32::from_gray(40));
            if resp.secondary_clicked() && !self.tool_palette_menu_open {
                self.set_thumbnail_context(Some(self.spread_lo()));
            }
            let thumbnail_target = self.thumbnail_context_entry.as_ref();
            let saved_thumbnail_selection = self.saved_thumbnail_selection.as_ref();
            let saved_thumbnail_display = self.saved_thumbnail_display_name();
            let slideshow_active = self.is_slideshow_active();
            let blc_active = self.is_blc_active();
            let action = &mut self.pending_spread_action;
            let sort_action = &mut self.pending_sort_action;
                let bookmark_action = &mut self.pending_bookmark_action;
            let thumbnail_action = &mut self.pending_thumbnail_action;
            let favorite_add = &mut self.pending_favorite_add;
            let open_file_detail = &mut self.pending_open_file_detail;
            let slideshow_toggle = &mut self.pending_slideshow_toggle;
            let blc_toggle = &mut self.pending_blc_toggle;
            egui::Popup::context_menu(&resp)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| Self::spread_save_context_menu(ui, self.is_virtual_book, toggle_enabled, toggle_on, overwrite_enabled, action, sort_toggle_enabled, sort_toggle_on, sort_changed, current_sort, sort_action, bookmark_toggle_enabled, bookmark_toggle_on, bookmark_action, thumbnail_target, saved_thumbnail_selection, saved_thumbnail_display.as_deref(), thumbnail_action, favorite_add, open_file_detail, slideshow_active, slideshow_toggle, blc_active, blc_toggle));
        }
    }

    fn render_spread(
        &mut self,
        ui: &mut egui::Ui,
        tex_left: &Option<egui::TextureHandle>,
        tex_right: &Option<egui::TextureHandle>,
        left_index: i32,
        right_index: i32,
        monitor: Option<egui::Vec2>,
        angle_deg: i32,
        zoom_actual: bool,
        double_clicked: &mut bool,
        single_clicked: &mut bool,
    ) {
        let toggle_enabled = self.spread_save_toggle_enabled();
        let toggle_on = self.spread_save_toggle_on();
        let overwrite_enabled = self.spread_overwrite_enabled();
        let sort_toggle_enabled = self.sort_save_toggle_enabled();
        let sort_toggle_on = self.sort_save_toggle_on();
        let bookmark_toggle_enabled = self.bookmark_save_toggle_enabled();
        let bookmark_toggle_on = self.bookmark_save_toggle_on();
        let sort_changed = self.sort_save_changed();
        let current_sort = self.current_sort_snapshot();

        // 原寸表示は回転(90/270度)には未対応。回転中は従来通りフィット表示にフォールバックする。
        // 虫眼鏡が有効な間は、同じ描画（スクロール領域）に倍率と高さ正規化の配置を差し込む。
        if self.magnifier_view.is_some() || (zoom_actual && angle_deg == 0) {
            self.render_spread_actual(
                ui, tex_left, tex_right, left_index, right_index, angle_deg, double_clicked, single_clicked,
                toggle_enabled, toggle_on, overwrite_enabled,
                sort_toggle_enabled, sort_toggle_on, sort_changed, current_sort,
                bookmark_toggle_enabled, bookmark_toggle_on,
            );
            return;
        }

        let available = ui.available_size();
        let origin = ui.cursor().left_top();

        let full_rect = egui::Rect::from_min_size(origin, available);
        let resp = ui.allocate_rect(full_rect, egui::Sense::click());
        let menu_open = resp.context_menu_opened() || self.tool_palette_menu_open;
        if !menu_open {
            if resp.double_clicked() { *double_clicked = true; }
            if resp.clicked() && !resp.double_clicked() { *single_clicked = true; }
        }
        if resp.secondary_clicked() && !self.tool_palette_menu_open {
            if let Some(pos) = resp.interact_pointer_pos() {
                let index = self.thumbnail_target_for_spread(
                    pos, full_rect, tex_left, tex_right, left_index, right_index, monitor, angle_deg,
                );
                self.set_thumbnail_context(index);
            }
        }
        let thumbnail_target = self.thumbnail_context_entry.as_ref();
        let saved_thumbnail_selection = self.saved_thumbnail_selection.as_ref();
        let saved_thumbnail_display = self.saved_thumbnail_display_name();
        let slideshow_active = self.is_slideshow_active();
        let blc_active = self.is_blc_active();
        let action = &mut self.pending_spread_action;
        let sort_action = &mut self.pending_sort_action;
                let bookmark_action = &mut self.pending_bookmark_action;
        let thumbnail_action = &mut self.pending_thumbnail_action;
        let favorite_add = &mut self.pending_favorite_add;
        let open_file_detail = &mut self.pending_open_file_detail;
        let slideshow_toggle = &mut self.pending_slideshow_toggle;
        let blc_toggle = &mut self.pending_blc_toggle;
        egui::Popup::context_menu(&resp)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| Self::spread_save_context_menu(ui, self.is_virtual_book, toggle_enabled, toggle_on, overwrite_enabled, action, sort_toggle_enabled, sort_toggle_on, sort_changed, current_sort, sort_action, bookmark_toggle_enabled, bookmark_toggle_on, bookmark_action, thumbnail_target, saved_thumbnail_selection, saved_thumbnail_display.as_deref(), thumbnail_action, favorite_add, open_file_detail, slideshow_active, slideshow_toggle, blc_active, blc_toggle));

        if angle_deg == 0 {
            let (rect_l, rect_r) = Self::spread_rects(available, origin, tex_left, tex_right, monitor);
            let painter = ui.painter();
            Self::paint_page(painter, tex_left,  rect_l);
            Self::paint_page(painter, tex_right, rect_r);
        } else {
            Self::paint_spread_rotated(ui.painter(), full_rect, tex_left, tex_right, angle_deg);
        }
    }

    /// 虫眼鏡の有効中は、原寸ではなく高さ正規化の配置を倍率で拡縮する（下の本文参照）。
    /// 見開き原寸表示（zoom_actual、角度0限定）。2ページをそれぞれ原寸のまま
    /// ノド（境界線）で突き合わせ、天（上端）を揃えて描画する。高さが異なる方は
    /// 天からその高さ分だけ描画し、残りは余白のまま。ビューポートより大きければ
    /// ScrollArea（スクロールバー＋D&Dパン）で全域を閲覧できるようにする。
    #[allow(clippy::too_many_arguments)]
    fn render_spread_actual(
        &mut self,
        ui: &mut egui::Ui,
        tex_left: &Option<egui::TextureHandle>,
        tex_right: &Option<egui::TextureHandle>,
        left_index: i32,
        right_index: i32,
        angle_deg: i32,
        double_clicked: &mut bool,
        single_clicked: &mut bool,
        toggle_enabled: bool,
        toggle_on: bool,
        overwrite_enabled: bool,
        sort_toggle_enabled: bool,
        sort_toggle_on: bool,
        sort_changed: bool,
        current_sort: (ViewerSortKey, bool),
        bookmark_toggle_enabled: bool,
        bookmark_toggle_on: bool,
    ) {
        let outer_available = ui.available_size();
        let sl = Self::spread_page_size(tex_left);
        let sr = Self::spread_page_size(tex_right);
        // 虫眼鏡: 2ページを同じ高さに揃えた配置（通常のフィットと同じ見た目）を倍率で拡縮する。
        // 原寸: テクスチャのpxを等倍のまま天揃えで並べる。
        let magnifier = self.magnifier_view;
        let size_of = |t: &Option<egui::TextureHandle>| t.as_ref().map(|t| t.size_vec2());
        let magnified = magnifier.and_then(|m| {
            crate::magnifier::spread_layout(size_of(tex_left), size_of(tex_right)).map(|layout| (m, layout))
        });
        // 回転（90/180/270）は虫眼鏡のときだけ。見開き全体を1つの剛体として回す。
        let angle = if magnified.is_some() { angle_deg } else { 0 };
        let (image_size, local_l, local_r) = match magnified {
            Some((m, layout)) => {
                let scaled = |r: egui::Rect| egui::Rect::from_min_size((r.min.to_vec2() * m.scale).to_pos2(), r.size() * m.scale);
                (crate::magnifier::rotated_extent(layout.extent, angle) * m.scale, scaled(layout.left), scaled(layout.right))
            }
            None => (
                egui::vec2(sl.x + sr.x, sl.y.max(sr.y)),
                egui::Rect::from_min_size(egui::Pos2::ZERO, sl),
                egui::Rect::from_min_size(egui::pos2(sl.x, 0.0), sr),
            ),
        };
        let content_size = image_size.max(outer_available);

        // 見開きが実際に切り替わった最初のフレームでだけ、進行方向に応じた
        // 初期スクロール位置（左端上端 or 右端上端）をセットする。毎フレームセット
        // するとユーザーのドラッグ操作を毎回上書きしてしまうため。
        let current_lo = self.spread_lo();
        // マウスホイールはページ送り専用に譲る（ここで拾うと二重に効いてしまう）。
        // スクロールバー操作とコンテンツのD&Dパンのみ有効にする。
        let mut scroll_area = egui::ScrollArea::both()
            .scroll_source(egui::containers::scroll_area::ScrollSource {
                scroll_bar: true,
                drag: egui::containers::scroll_area::DragScroll::Always,
                mouse_wheel: false,
            });
        if let Some((m, _)) = magnified {
            // 拡縮・作り直しをしたフレームだけオフセットを押し込む（毎フレーム押すとドラッグを上書きする）。
            if self.magnifier_offset_dirty {
                scroll_area = scroll_area.scroll_offset(m.offset);
            }
        } else if self.spread_actual_scrolled_lo != Some(current_lo) {
            self.spread_actual_scrolled_lo = Some(current_lo);
            let max_scroll_x = (content_size.x - outer_available.x).max(0.0);
            // anim_dir: +1=新ページが右からIN(右へ進行) → 左端から見せる、
            //           -1=左からIN(左へ進行) → 右端から見せる。
            let target_x = if self.anim_dir < 0 { max_scroll_x } else { 0.0 };
            scroll_area = scroll_area.scroll_offset(egui::vec2(target_x, 0.0));
        }

        let scroll_out = scroll_area.show(ui, |ui| {
            let (content_rect, resp) = ui.allocate_exact_size(content_size, egui::Sense::click());
            let bbox = egui::Rect::from_min_size(
                content_rect.min + (content_size - image_size) / 2.0,
                image_size,
            );
            let rect_l = local_l.translate(bbox.min.to_vec2());
            let rect_r = local_r.translate(bbox.min.to_vec2());
            // 回転時の各ページの置き場所（中心・半サイズ）。回転なしは従来どおりの矩形で描く。
            let rotated = match magnified {
                Some((m, layout)) if angle != 0 => {
                    let placements = crate::magnifier::spread_placements(&layout, m.scale, angle, bbox.center());
                    Some((placements, layout.ref_len * m.scale))
                }
                _ => None,
            };
            let painter = ui.painter();
            match &rotated {
                None => {
                    Self::paint_page(painter, tex_left, rect_l);
                    Self::paint_page(painter, tex_right, rect_r);
                }
                Some((placements, ref_scale)) => {
                    for (tex, placement) in [(tex_left, placements[0]), (tex_right, placements[1])] {
                        match tex {
                            // ref_scale = 基準ページのテクスチャ1pxあたりの画面px。ページごとの高さ差を吸収する。
                            Some(t) if t.size()[1] > 0 => {
                                let page_scale = ref_scale / t.size()[1] as f32;
                                Self::paint_texture_rotated_at(painter, t, placement.center, page_scale, angle);
                            }
                            _ => {
                                let points = Self::rotated_quad_points(placement.center, placement.half, angle);
                                painter.add(egui::Shape::convex_polygon(
                                    points.to_vec(),
                                    egui::Color32::from_gray(40),
                                    egui::Stroke::NONE,
                                ));
                            }
                        }
                    }
                }
            }

            let menu_open = resp.context_menu_opened() || self.tool_palette_menu_open;
            if !menu_open {
                if resp.double_clicked() { *double_clicked = true; }
                if resp.clicked() && !resp.double_clicked() { *single_clicked = true; }
            }
            if resp.secondary_clicked() && !self.tool_palette_menu_open {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let (hit_left, hit_right) = match &rotated {
                        Some((placements, _)) => (
                            Self::rotated_rect_contains(pos, placements[0].center, placements[0].half, angle),
                            Self::rotated_rect_contains(pos, placements[1].center, placements[1].half, angle),
                        ),
                        None => (rect_l.contains(pos), rect_r.contains(pos)),
                    };
                    let index = self.thumbnail_target_from_hits(hit_left, hit_right, left_index, right_index);
                    self.set_thumbnail_context(index);
                }
            }
            let thumbnail_target = self.thumbnail_context_entry.as_ref();
            let saved_thumbnail_selection = self.saved_thumbnail_selection.as_ref();
            let saved_thumbnail_display = self.saved_thumbnail_display_name();
            let slideshow_active = self.is_slideshow_active();
            let blc_active = self.is_blc_active();
            let action = &mut self.pending_spread_action;
            let sort_action = &mut self.pending_sort_action;
                let bookmark_action = &mut self.pending_bookmark_action;
            let thumbnail_action = &mut self.pending_thumbnail_action;
            let favorite_add = &mut self.pending_favorite_add;
            let open_file_detail = &mut self.pending_open_file_detail;
            let slideshow_toggle = &mut self.pending_slideshow_toggle;
            let blc_toggle = &mut self.pending_blc_toggle;
            egui::Popup::context_menu(&resp)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| Self::spread_save_context_menu(ui, self.is_virtual_book, toggle_enabled, toggle_on, overwrite_enabled, action, sort_toggle_enabled, sort_toggle_on, sort_changed, current_sort, sort_action, bookmark_toggle_enabled, bookmark_toggle_on, bookmark_action, thumbnail_target, saved_thumbnail_selection, saved_thumbnail_display.as_deref(), thumbnail_action, favorite_add, open_file_detail, slideshow_active, slideshow_toggle, blc_active, blc_toggle));
        });
        // ドラッグ・スクロールバーでの移動を虫眼鏡ビューへ取り込む。
        if magnified.is_some() {
            if let Some(m) = self.magnifier_view.as_mut() {
                m.offset = scroll_out.state.offset;
            }
            self.magnifier_offset_dirty = false;
        }
    }

    /// サムネイル登録対象のヒットテスト。片側が仮想ページなら、クリック位置に
    /// 関係なく実ページ側を返す。両側が実ページのときだけ描画されたページ矩形を判定する。
    fn thumbnail_target_for_spread(
        &self,
        pos: egui::Pos2,
        bounds: egui::Rect,
        tex_left: &Option<egui::TextureHandle>,
        tex_right: &Option<egui::TextureHandle>,
        left_index: i32,
        right_index: i32,
        monitor: Option<egui::Vec2>,
        angle_deg: i32,
    ) -> Option<i32> {
        if angle_deg == 0 {
            let (rect_l, rect_r) = Self::spread_rects(
                bounds.size(), bounds.min, tex_left, tex_right, monitor,
            );
            return self.thumbnail_target_from_rects(pos, rect_l, rect_r, left_index, right_index);
        }

        let total = self.entries.len() as i32;
        let left_real = (0..total).contains(&left_index);
        let right_real = (0..total).contains(&right_index);
        match (left_real, right_real) {
            (true, false) => return Some(left_index),
            (false, true) => return Some(right_index),
            (false, false) => return None,
            (true, true) => {}
        }

        let (local_left, local_right) = Self::spread_local_rects(tex_left, tex_right);
        let (hit_left, hit_right) = match Self::spread_rotation_fit(local_left, local_right, bounds, angle_deg) {
            Some((center_left, center_right, scale)) => (
                Self::rotated_rect_contains(pos, center_left, local_left.size() * scale / 2.0, angle_deg),
                Self::rotated_rect_contains(pos, center_right, local_right.size() * scale / 2.0, angle_deg),
            ),
            None => (false, false),
        };

        if hit_left {
            Some(left_index)
        } else if hit_right {
            Some(right_index)
        } else {
            None
        }
    }

    /// 見開きヒットテストの共通部分：片側が仮想ページなら無条件に実ページ側を返し、
    /// 両側が実ページのときだけ与えられた矩形で判定する（フィット表示・原寸表示共通）。
    fn thumbnail_target_from_rects(
        &self,
        pos: egui::Pos2,
        rect_l: egui::Rect,
        rect_r: egui::Rect,
        left_index: i32,
        right_index: i32,
    ) -> Option<i32> {
        self.thumbnail_target_from_hits(rect_l.contains(pos), rect_r.contains(pos), left_index, right_index)
    }

    /// `thumbnail_target_from_rects` の判定部。矩形の当たりを bool で受け取るので、回転した
    /// ページ（矩形でない当たり判定）からも使える。
    fn thumbnail_target_from_hits(
        &self,
        hit_left: bool,
        hit_right: bool,
        left_index: i32,
        right_index: i32,
    ) -> Option<i32> {
        let total = self.entries.len() as i32;
        let left_real = (0..total).contains(&left_index);
        let right_real = (0..total).contains(&right_index);
        match (left_real, right_real) {
            (true, false) => return Some(left_index),
            (false, true) => return Some(right_index),
            (false, false) => return None,
            (true, true) => {}
        }

        if hit_left {
            Some(left_index)
        } else if hit_right {
            Some(right_index)
        } else {
            None
        }
    }

    fn set_thumbnail_context(&mut self, index: Option<i32>) {
        self.thumbnail_context_entry = index
            .filter(|i| *i >= 0)
            .and_then(|i| self.entries.get(i as usize))
            .map(|entry| (entry.entry_name.clone(), entry.display_name.clone()));
    }

    fn saved_thumbnail_display_name(&self) -> Option<String> {
        let saved = &self.saved_thumbnail_selection.as_ref()?.entry_name;
        self.entries.iter()
            .find(|entry| &entry.entry_name == saved)
            .map(|entry| entry.display_name.clone())
    }

    fn rotated_rect_contains(
        point: egui::Pos2,
        center: egui::Pos2,
        half: egui::Vec2,
        angle_deg: i32,
    ) -> bool {
        let inverse = egui::emath::Rot2::from_angle(-(angle_deg as f32).to_radians());
        let local = inverse * (point - center);
        local.x.abs() <= half.x && local.y.abs() <= half.y
    }

    /// オフセット操作（見開き基点が±1だけ変化）の3ページ連続 tween。
    /// 旧・新見開きの共通ページを1回だけ描き、その移動量を退場/入場ページにも適用する。
    fn paint_offset_spread(
        painter: &egui::Painter,
        frame: &RenderFrame,
        available: egui::Vec2,
        origin: egui::Pos2,
        right_binding: bool,
    ) -> bool {
        let Some((old_only, shared, new_only)) =
            offset_transition_pages(frame.anim_from_lo, frame.current_lo)
        else {
            return false;
        };

        let old_textures = if right_binding {
            [&frame.prev_tex_hi, &frame.prev_tex_lo]
        } else {
            [&frame.prev_tex_lo, &frame.prev_tex_hi]
        };
        let new_textures = if right_binding {
            [&frame.tex_hi, &frame.tex_lo]
        } else {
            [&frame.tex_lo, &frame.tex_hi]
        };
        let old_pages = visual_spread_pages(frame.anim_from_lo, right_binding);
        let new_pages = visual_spread_pages(frame.current_lo, right_binding);
        let (old_l, old_r) = Self::spread_rects(
            available, origin, old_textures[0], old_textures[1], frame.monitor,
        );
        let (new_l, new_r) = Self::spread_rects(
            available, origin, new_textures[0], new_textures[1], frame.monitor,
        );
        let old_rects = [old_l, old_r];
        let new_rects = [new_l, new_r];

        let old_slot = |page| old_pages.iter().position(|candidate| *candidate == page);
        let new_slot = |page| new_pages.iter().position(|candidate| *candidate == page);
        let (Some(old_only_slot), Some(shared_old_slot), Some(shared_new_slot), Some(new_only_slot)) = (
            old_slot(old_only), old_slot(shared), new_slot(shared), new_slot(new_only),
        ) else {
            return false;
        };

        let shared_old_rect = old_rects[shared_old_slot];
        let shared_new_rect = new_rects[shared_new_slot];
        let shared_rect = lerp_rect(shared_old_rect, shared_new_rect, frame.t);
        let transition_bounds = lerp_rect(old_l.union(old_r), new_l.union(new_r), frame.t);
        let painter = painter.with_clip_rect(painter.clip_rect().intersect(transition_bounds));
        let old_only_rect = place_next_to(
            old_rects[old_only_slot], shared_rect, old_only_slot < shared_old_slot,
        );
        let new_only_rect = place_next_to(
            new_rects[new_only_slot], shared_rect, new_only_slot < shared_new_slot,
        );

        Self::paint_page(
            &painter,
            old_textures[old_only_slot],
            old_only_rect,
        );
        Self::paint_page(
            &painter,
            old_textures[shared_old_slot],
            shared_rect,
        );
        Self::paint_page(
            &painter,
            new_textures[new_only_slot],
            new_only_rect,
        );
        true
    }

    /// 見開き2ページのレイアウト計算（左右の Rect を返す）
    fn spread_rects(
        available: egui::Vec2,
        origin: egui::Pos2,
        tex_left: &Option<egui::TextureHandle>,
        tex_right: &Option<egui::TextureHandle>,
        _monitor: Option<egui::Vec2>,
    ) -> (egui::Rect, egui::Rect) {
        if !available.x.is_finite() || !available.y.is_finite()
            || available.x < 1.0 || available.y < 1.0 {
            return (egui::Rect::NOTHING, egui::Rect::NOTHING);
        }

        let sl = Self::spread_page_size(tex_left);
        let sr = Self::spread_page_size(tex_right);
        let ratio_sum = sl.x / sl.y + sr.x / sr.y;
        if !ratio_sum.is_finite() || ratio_sum < 0.01 {
            return (egui::Rect::NOTHING, egui::Rect::NOTHING);
        }

        let h  = (available.x / ratio_sum).min(available.y);
        if !h.is_finite() || h <= 0.0 {
            return (egui::Rect::NOTHING, egui::Rect::NOTHING);
        }
        let w_l = sl.x / sl.y * h;
        let w_r = sr.x / sr.y * h;
        let x0 = origin.x + (available.x - (w_l + w_r)) / 2.0;
        let y0 = origin.y + (available.y - h) / 2.0;
        let rect_l = egui::Rect::from_min_size(egui::pos2(x0,        y0), egui::vec2(w_l, h));
        let rect_r = egui::Rect::from_min_size(egui::pos2(x0 + w_l,  y0), egui::vec2(w_r, h));
        (rect_l, rect_r)
    }

    /// テクスチャ未取得時のプレースホルダを含むページサイズ取得（spread_rects/spread_local_rects共通）
    fn spread_page_size(tex: &Option<egui::TextureHandle>) -> egui::Vec2 {
        tex.as_ref()
            .map(|t| { let [w, h] = t.size(); egui::vec2(w as f32, h as f32) })
            .unwrap_or_else(|| egui::vec2(1.0, std::f32::consts::SQRT_2))
    }

    /// 見開き2ページの「回転前・高さ1.0基準」ローカル矩形(rect_l, rect_r)を返す。
    /// 原点(0,0)基準、spread_rectsと同じ比率ロジックを流用（横並び幅のみが違う）。
    fn spread_local_rects(
        tex_left: &Option<egui::TextureHandle>,
        tex_right: &Option<egui::TextureHandle>,
    ) -> (egui::Rect, egui::Rect) {
        Self::local_rects_from_sizes(Self::spread_page_size(tex_left), Self::spread_page_size(tex_right))
    }

    /// spread_local_rectsの核となる幾何計算（テクスチャサイズを直接受け取る版、単体テスト用）。
    fn local_rects_from_sizes(sl: egui::Vec2, sr: egui::Vec2) -> (egui::Rect, egui::Rect) {
        let h = 1.0;
        let w_l = sl.x / sl.y * h;
        let w_r = sr.x / sr.y * h;
        let rect_l = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w_l, h));
        let rect_r = egui::Rect::from_min_size(egui::pos2(w_l,  0.0), egui::vec2(w_r, h));
        (rect_l, rect_r)
    }

    /// 見開き回転の幾何計算だけを抜き出した純粋関数（TextureHandle非依存、単体テスト可能）。
    /// `local_l`/`local_r` は高さ1.0基準のローカル矩形。左右ページ中心の画面座標と、
    /// ローカル単位→画面px換算率(scale)を返す（scale自体はテクスチャ実ピクセルには未換算）。
    /// 直近の見開き回転バグ（ローカル単位のscaleをテクスチャ実ピクセルへ直接適用して破綻した件）を
    /// 構造的に防ぐため、テクスチャピクセルサイズは一切扱わない。
    fn spread_rotation_fit(
        local_l: egui::Rect,
        local_r: egui::Rect,
        bounds: egui::Rect,
        angle_deg: i32,
    ) -> Option<(egui::Pos2, egui::Pos2, f32)> {
        let footprint = local_l.union(local_r);
        let footprint_center = footprint.center();
        let rotated_size = if angle_deg == 90 || angle_deg == 270 {
            egui::vec2(footprint.height(), footprint.width())
        } else {
            footprint.size()
        };
        let fit = fit_rect_contain(bounds, rotated_size);
        let scale = (fit.width() / rotated_size.x).min(fit.height() / rotated_size.y);
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let rot = egui::emath::Rot2::from_angle((angle_deg as f32).to_radians());
        let center_l = fit.center() + rot * ((local_l.center() - footprint_center) * scale);
        let center_r = fit.center() + rot * ((local_r.center() - footprint_center) * scale);
        Some((center_l, center_r, scale))
    }

    /// 見開き全体（左右2ページ）を1つの剛体として `bounds` にcontain-fitしつつ
    /// `angle_deg` 度回転させて描画する（TODO項目B）。EXIFは既にデコード時にピクセルへ
    /// 焼き込み済みのため、基準点判定は不要で手動回転角度のみを外接矩形に適用する。
    fn paint_spread_rotated(
        painter: &egui::Painter,
        bounds: egui::Rect,
        tex_left: &Option<egui::TextureHandle>,
        tex_right: &Option<egui::TextureHandle>,
        angle_deg: i32,
    ) {
        let (local_l, local_r) = Self::spread_local_rects(tex_left, tex_right);
        let Some((center_l, center_r, scale)) =
            Self::spread_rotation_fit(local_l, local_r, bounds, angle_deg)
        else {
            return;
        };
        for (tex, local_rect, center) in [(tex_left, local_l, center_l), (tex_right, local_r, center_r)] {
            match tex {
                Some(t) => {
                    // local_rect は高さ1.0基準の正規化座標なので、scale(ローカル単位→画面px)を
                    // そのままテクスチャの実ピクセルサイズに掛けると単位が合わず破綻する。
                    // テクスチャ高さ→ローカル単位1.0への換算(pixel_scale)を挟む。
                    let [_, tex_h] = t.size();
                    if tex_h > 0 {
                        let pixel_scale = scale / tex_h as f32;
                        Self::paint_texture_rotated_at(painter, t, center, pixel_scale, angle_deg);
                    }
                }
                None => {
                    let half = local_rect.size() * scale / 2.0;
                    let points = Self::rotated_quad_points(center, half, angle_deg);
                    painter.add(egui::Shape::convex_polygon(
                        points.to_vec(),
                        egui::Color32::from_gray(40),
                        egui::Stroke::NONE,
                    ));
                }
            }
        }
    }

    fn paint_page(painter: &egui::Painter, tex: &Option<egui::TextureHandle>, rect: egui::Rect) {
        match tex {
            Some(t) => { painter.image(t.id(), rect, FULL_UV, egui::Color32::WHITE); }
            None    => { painter.rect_filled(rect, 0.0, egui::Color32::from_gray(40)); }
        }
    }

    /// `paint_page`のalpha指定版（クロスフェード用）。GPU側のアルファブレンドのみで
    /// 済ませるため、CPU側のピクセル合成は行わない。
    fn paint_page_alpha(painter: &egui::Painter, tex: &Option<egui::TextureHandle>, rect: egui::Rect, alpha: u8) {
        if !rect.is_positive() { return; }
        match tex {
            Some(t) => { painter.image(t.id(), rect, FULL_UV, egui::Color32::from_rgba_unmultiplied(255, 255, 255, alpha)); }
            None    => { painter.rect_filled(rect, 0.0, egui::Color32::from_rgba_unmultiplied(40, 40, 40, alpha)); }
        }
    }

    /// 中心点 `center`・半径(半幅半高) `half`・`angle_deg` 度で回転させた矩形の4頂点
    /// （左上→右上→右下→左下の順）を返す共通ヘルパー。
    fn rotated_quad_points(center: egui::Pos2, half: egui::Vec2, angle_deg: i32) -> [egui::Pos2; 4] {
        let rot = egui::emath::Rot2::from_angle((angle_deg as f32).to_radians());
        [
            center + rot * egui::vec2(-half.x, -half.y),
            center + rot * egui::vec2( half.x, -half.y),
            center + rot * egui::vec2( half.x,  half.y),
            center + rot * egui::vec2(-half.x,  half.y),
        ]
    }

    /// テクスチャ全体を中心点 `center` 周りに `scale` 倍・`angle_deg` 度回転させて描画する
    /// 共通ヘルパー（実ピクセル合成はしない、頂点座標の回転のみ）。
    fn paint_texture_rotated_at(
        painter: &egui::Painter,
        tex: &egui::TextureHandle,
        center: egui::Pos2,
        scale: f32,
        angle_deg: i32,
    ) {
        let [tw, th] = tex.size();
        let half = egui::vec2(tw as f32, th as f32) * scale / 2.0;
        let corners = Self::rotated_quad_points(center, half, angle_deg);
        let uvs = [
            egui::pos2(0.0, 0.0),
            egui::pos2(1.0, 0.0),
            egui::pos2(1.0, 1.0),
            egui::pos2(0.0, 1.0),
        ];
        let mut mesh = egui::Mesh::with_texture(tex.id());
        for i in 0..4 {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: corners[i],
                uv: uvs[i],
                color: egui::Color32::WHITE,
            });
        }
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        painter.add(egui::Shape::mesh(mesh));
    }

    /// 手動回転(TODO項目B)を適用したテクスチャ描画（contain-fitモード用）。
    /// `bounds` にはcontain-fit前の利用可能領域を渡す。90/270度時は縦横が入れ替わった
    /// 外接サイズでcontain-fitしてから、その中心を軸にテクスチャ矩形を回転させる。
    /// クリック判定用に、実際に使ったfit矩形(回転後の外接矩形)を返す。
    fn paint_page_rotated(
        painter: &egui::Painter,
        tex: &egui::TextureHandle,
        bounds: egui::Rect,
        angle_deg: i32,
    ) -> egui::Rect {
        let [tw, th] = tex.size();
        let (tw, th) = (tw as f32, th as f32);
        let rotated_size = if angle_deg == 90 || angle_deg == 270 {
            egui::vec2(th, tw)
        } else {
            egui::vec2(tw, th)
        };
        let fit = fit_rect_contain(bounds, rotated_size);
        if angle_deg == 0 {
            painter.image(tex.id(), fit, FULL_UV, egui::Color32::WHITE);
            return fit;
        }
        let scale = (fit.width() / rotated_size.x).min(fit.height() / rotated_size.y);
        if scale.is_finite() && scale > 0.0 {
            Self::paint_texture_rotated_at(painter, tex, fit.center(), scale, angle_deg);
        }
        fit
    }

    /// 単ページを offset_x だけ横にずらして描画（アニメーション用）
    fn paint_single_at(
        painter: &egui::Painter,
        tex: &Option<egui::TextureHandle>,
        avail: egui::Vec2,
        origin: egui::Pos2,
        offset_x: f32,
    ) {
        if let Some(tex) = tex {
            let [img_w, img_h] = tex.size();
            let scale = (avail.x / img_w as f32).min(avail.y / img_h as f32);
            let size  = egui::vec2(img_w as f32 * scale, img_h as f32 * scale);
            let tl    = origin + (avail - size) / 2.0 + egui::vec2(offset_x, 0.0);
            painter.image(tex.id(), egui::Rect::from_min_size(tl, size), FULL_UV, egui::Color32::WHITE);
        }
    }

    /// 時計回りワイプの分割数（フル1周あたり）。数十頂点程度なのでキャッシュ不要、
    /// 毎フレームその場で組み立てる。
    const WIPE_SEGMENTS_PER_CIRCLE: usize = 48;
    /// ワイプ境界のフェザー幅（度数を周率に変換した値）。境界のすぐ外側だけ
    /// アルファを255→0へ滑らかに落とし、境界のギザつきを緩和する。
    const WIPE_FEATHER_FRAC: f32 = 8.0 / 360.0;

    /// 時計12時位置を起点に時計回りで進む扇の周上の点を返す（frac: 0.0=12時、0.25=3時...）。
    fn wipe_point(center: egui::Pos2, radius: f32, frac: f32) -> egui::Pos2 {
        let angle = frac * std::f32::consts::TAU;
        center + egui::vec2(angle.sin(), -angle.cos()) * radius
    }

    /// 時計回りワイプの新ページ側オーバーレイを描く（旧ページは呼び出し側が先に
    /// 不透明で描画しておくこと）。境界に数度分のアルファグラデーション(フェザー)を
    /// 付けて滑らかに見せる。扇形メッシュ(頂点数は数十程度)を毎フレーム組み立てるだけで、
    /// CPU側のピクセル合成やシェーダー追加は行わない。
    fn paint_clockwise_wipe_overlay(
        painter: &egui::Painter,
        tex: &Option<egui::TextureHandle>,
        rect: egui::Rect,
        t: f32,
    ) {
        let t = t.clamp(0.0, 1.0);
        let swept = (t + Self::WIPE_FEATHER_FRAC).min(1.0);
        Self::paint_wipe_fan(painter, tex, rect, rect.center(), 0.0, swept, |frac| Self::wipe_alpha(frac, t));
    }

    /// 時計回りワイプの旧ページ側の「まだ掃かれていない部分」を描く。新ページの扇と
    /// 同じ中心 `center`（新ページ矩形の中心）・同じ境界で相補的なアルファにするので、
    /// 大→小遷移で新矩形の外にはみ出す旧ページの縁が新ページと同じ扇で削れていく。
    fn paint_clockwise_wipe_remainder(
        painter: &egui::Painter,
        tex: &Option<egui::TextureHandle>,
        rect: egui::Rect,
        center: egui::Pos2,
        t: f32,
    ) {
        let t = t.clamp(0.0, 1.0);
        if t >= 1.0 { return; }
        Self::paint_wipe_fan(painter, tex, rect, center, t, 1.0, |frac| 255 - Self::wipe_alpha(frac, t));
    }

    /// 新ページ側の扇のアルファ：掃引済み(frac<=t)は不透明、その先フェザー幅で0へ落とす。
    fn wipe_alpha(frac: f32, t: f32) -> u8 {
        if frac <= t {
            255
        } else {
            let fade = (1.0 - (frac - t) / Self::WIPE_FEATHER_FRAC).clamp(0.0, 1.0);
            (fade * 255.0).round() as u8
        }
    }

    /// `tex` を `rect` に貼った状態で、`center` を中心に周率 `from`〜`to`（0.0=12時、
    /// 時計回り）の扇だけを描く共通処理。表示は `rect` 内にクリップする。
    fn paint_wipe_fan(
        painter: &egui::Painter,
        tex: &Option<egui::TextureHandle>,
        rect: egui::Rect,
        center: egui::Pos2,
        from: f32,
        to: f32,
        alpha_at: impl Fn(f32) -> u8,
    ) {
        let Some(tex) = tex else { return };
        if !rect.is_finite() || rect.width() < 1.0 || rect.height() < 1.0 { return; }
        let span = to - from;
        if span <= 0.0 { return; }

        // 中心から矩形の最遠の角までより少し大きい半径にして、扇の外周が矩形を確実に覆う
        // ようにする（実際の表示範囲はクリップで矩形内に絞るので、はみ出し分のコストは無視できる）。
        let radius = [rect.left_top(), rect.right_top(), rect.left_bottom(), rect.right_bottom()]
            .iter()
            .map(|corner| corner.distance(center))
            .fold(0.0_f32, f32::max)
            + 1.0;
        let steps = ((Self::WIPE_SEGMENTS_PER_CIRCLE as f32 * span).ceil() as usize).max(1);

        let uv_at = |p: egui::Pos2| -> egui::Pos2 {
            egui::pos2(
                (p.x - rect.min.x) / rect.width(),
                (p.y - rect.min.y) / rect.height(),
            )
        };
        let vertex = |p: egui::Pos2, frac: f32| -> egui::epaint::Vertex {
            egui::epaint::Vertex {
                pos: p,
                uv: uv_at(p),
                color: egui::Color32::from_rgba_unmultiplied(255, 255, 255, alpha_at(frac)),
            }
        };

        let mut mesh = egui::Mesh::with_texture(tex.id());
        for i in 0..steps {
            let frac_a = from + span * (i as f32) / (steps as f32);
            let frac_b = from + span * ((i + 1) as f32) / (steps as f32);
            let base = mesh.vertices.len() as u32;
            mesh.vertices.push(vertex(center, frac_a));
            mesh.vertices.push(vertex(Self::wipe_point(center, radius, frac_a), frac_a));
            mesh.vertices.push(vertex(Self::wipe_point(center, radius, frac_b), frac_b));
            mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
        }
        painter.with_clip_rect(painter.clip_rect().intersect(rect)).add(mesh);
    }

    /// 単ページの「フィット表示」矩形（avail内にアスペクト比を保って収める）を返す。
    /// クロスフェード/ワイプで旧・新それぞれ自分のテクスチャの自然な矩形を使うために使う。
    fn single_fit_rect(avail: egui::Vec2, origin: egui::Pos2, tex: &Option<egui::TextureHandle>) -> egui::Rect {
        let Some(tex) = tex else { return egui::Rect::NOTHING };
        let [img_w, img_h] = tex.size();
        if img_w == 0 || img_h == 0 { return egui::Rect::NOTHING; }
        let scale = (avail.x / img_w as f32).min(avail.y / img_h as f32);
        let size = egui::vec2(img_w as f32 * scale, img_h as f32 * scale);
        let tl = origin + (avail - size) / 2.0;
        egui::Rect::from_min_size(tl, size)
    }
}

#[cfg(test)]
mod offset_tween_tests {
    use super::{lerp_rect, offset_transition_pages, place_next_to, visual_spread_pages};

    #[test]
    fn virtual_first_shift_has_one_shared_real_page() {
        assert_eq!(offset_transition_pages(-1, 0), Some((-1, 0, 1)));
        assert_eq!(offset_transition_pages(0, -1), Some((1, 0, -1)));
    }

    #[test]
    fn middle_offset_shifts_have_one_shared_page() {
        assert_eq!(offset_transition_pages(0, 1), Some((0, 1, 2)));
        assert_eq!(offset_transition_pages(1, 0), Some((2, 1, 0)));
    }

    #[test]
    fn ordinary_spread_navigation_does_not_use_offset_tween() {
        assert_eq!(offset_transition_pages(0, 2), None);
        assert_eq!(offset_transition_pages(2, 0), None);
        assert_eq!(offset_transition_pages(0, 0), None);
    }

    #[test]
    fn binding_direction_only_reverses_visual_page_order() {
        assert_eq!(visual_spread_pages(-1, false), [-1, 0]);
        assert_eq!(visual_spread_pages(0, false), [0, 1]);
        assert_eq!(visual_spread_pages(-1, true), [0, -1]);
        assert_eq!(visual_spread_pages(0, true), [1, 0]);
    }

    #[test]
    fn shared_page_rect_matches_old_and_new_layout_at_endpoints() {
        let old = egui::Rect::from_min_size(egui::pos2(50.0, 20.0), egui::vec2(100.0, 200.0));
        let new = egui::Rect::from_min_size(egui::pos2(10.0, 30.0), egui::vec2(120.0, 180.0));
        assert_eq!(lerp_rect(old, new, 0.0), old);
        assert_eq!(lerp_rect(old, new, 1.0), new);
    }

    #[test]
    fn unique_pages_stay_connected_to_the_shared_page() {
        let shared = egui::Rect::from_min_size(egui::pos2(100.0, 20.0), egui::vec2(80.0, 160.0));
        let unique = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(60.0, 120.0));
        let left = place_next_to(unique, shared, true);
        let right = place_next_to(unique, shared, false);
        assert_eq!(left.right(), shared.left());
        assert_eq!(right.left(), shared.right());
        assert_eq!(left.center().y, shared.center().y);
        assert_eq!(right.center().y, shared.center().y);
    }
}

#[cfg(test)]
mod animation_schedule_tests {
    use super::{animation_instance_changed, next_anim_decode_request, ANIM_DECODE_AHEAD_FRAMES};
    use crate::cache::AnimationInstanceId;

    #[test]
    fn request_window_is_anchored_to_displayed_frame() {
        assert_eq!(
            next_anim_decode_request(9, 9, 32),
            9 + ANIM_DECODE_AHEAD_FRAMES,
        );
    }

    #[test]
    fn producer_progress_cannot_extend_a_stationary_display_window() {
        assert_eq!(next_anim_decode_request(0, 8, 32), 8);
        assert_eq!(next_anim_decode_request(0, 8, 32), 8);
    }

    #[test]
    fn request_window_never_exceeds_ring_capacity() {
        assert_eq!(next_anim_decode_request(10, 10, 4), 14);
    }

    #[test]
    fn decode_request_saturates_at_usize_max() {
        assert_eq!(next_anim_decode_request(usize::MAX, usize::MAX, 32), usize::MAX);
    }

    #[test]
    fn animation_state_identity_ignores_same_instance_and_rejects_replacement() {
        let first = AnimationInstanceId::for_test(1);
        let replacement = AnimationInstanceId::for_test(2);

        assert!(!animation_instance_changed(None, first));
        assert!(!animation_instance_changed(Some(first), first));
        assert!(animation_instance_changed(Some(first), replacement));
    }
}

#[cfg(test)]
mod spread_rotation_tests {
    use super::*;

    /// 見開き回転バグの再発防止: spread_rotation_fit はローカル単位のscaleのみを返し、
    /// テクスチャの実ピクセルサイズを一切扱わない（呼び出し側でpixel_scale = scale/tex_hを
    /// 挟む前提の関数であることをシグネチャで固定する）。ここでは幾何計算そのものが
    /// bounds/角度に対して妥当な値になることを検証する。
    #[test]
    fn angle_0_places_pages_side_by_side() {
        let (local_l, local_r) = ViewerState::local_rects_from_sizes(
            egui::vec2(1.0, 1.0), egui::vec2(1.0, 1.0),
        );
        let bounds = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(200.0, 100.0));
        let (center_l, center_r, scale) =
            ViewerState::spread_rotation_fit(local_l, local_r, bounds, 0).unwrap();
        assert!(center_l.x < center_r.x, "左ページ中心は右ページ中心より左");
        assert!((center_l.y - center_r.y).abs() < 1e-3, "0度時は上下が揃う");
        assert!((scale - 100.0).abs() < 1e-3, "footprint(2x1)がbounds(200x100)にcontain-fit");
    }

    #[test]
    fn angle_90_swaps_layout_to_vertical() {
        let (local_l, local_r) = ViewerState::local_rects_from_sizes(
            egui::vec2(1.0, 1.0), egui::vec2(1.0, 1.0),
        );
        let bounds = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(100.0, 200.0));
        let (center_l, center_r, scale) =
            ViewerState::spread_rotation_fit(local_l, local_r, bounds, 90).unwrap();
        assert!((center_l.x - center_r.x).abs() < 1e-3, "90度回転後は左右中心のx座標が揃う");
        assert!(center_l.y < center_r.y, "時計回り90度で元の左ページが上に来る");
        assert!((scale - 100.0).abs() < 1e-3, "footprint回転後(1x2)がbounds(100x200)にcontain-fit");
    }

    #[test]
    fn degenerate_bounds_returns_none_without_panicking() {
        let (local_l, local_r) = ViewerState::local_rects_from_sizes(
            egui::vec2(1.0, 1.0), egui::vec2(1.0, 1.0),
        );
        let bounds = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(0.0, 0.0));
        assert!(ViewerState::spread_rotation_fit(local_l, local_r, bounds, 90).is_none());
    }

    #[test]
    fn rotated_hit_test_tracks_the_drawn_page_at_all_supported_angles() {
        let center = egui::pos2(100.0, 100.0);
        let half = egui::vec2(40.0, 20.0);
        for angle in [0, 90, 180, 270] {
            let rot = egui::emath::Rot2::from_angle((angle as f32).to_radians());
            let inside = center + rot * egui::vec2(30.0, 10.0);
            let outside = center + rot * egui::vec2(50.0, 10.0);
            assert!(ViewerState::rotated_rect_contains(inside, center, half, angle));
            assert!(!ViewerState::rotated_rect_contains(outside, center, half, angle));
        }
    }

    #[test]
    fn thumbnail_status_name_removes_extension_and_elides_the_middle() {
        assert_eq!(ViewerState::thumbnail_status_name("cover.page.jpg"), "cover.page");
        let long = "1234567890abcdefghijklmnopqrstuvwx9876543210.jpg";
        assert_eq!(
            ViewerState::thumbnail_status_name(long),
            "1234567890abcdef...stuvwx9876543210"
        );
    }
}

#[cfg(test)]
mod entry_list_scroll_tests {
    use super::ViewerState;

    #[test]
    fn anchor_uses_current_page_in_normal_range() {
        assert_eq!(ViewerState::entry_list_scroll_anchor(7, 20), Some(7));
    }

    #[test]
    fn anchor_clamps_virtual_spread_pages_to_real_entries() {
        assert_eq!(ViewerState::entry_list_scroll_anchor(-1, 20), Some(0));
        assert_eq!(ViewerState::entry_list_scroll_anchor(20, 20), Some(19));
    }

    #[test]
    fn anchor_is_absent_for_an_empty_archive() {
        assert_eq!(ViewerState::entry_list_scroll_anchor(0, 0), None);
    }

    #[test]
    fn marker_moves_from_top_until_it_reaches_the_center_stopper() {
        assert_eq!(
            ViewerState::entry_list_follow_offset(0.0, 80.0, 150.0, 1_000.0),
            0.0,
        );
    }

    #[test]
    fn list_scrolls_once_marker_reaches_the_center_stopper() {
        assert_eq!(
            ViewerState::entry_list_follow_offset(120.0, 180.0, 150.0, 1_000.0),
            150.0,
        );
    }

    #[test]
    fn list_stops_at_the_end_and_marker_can_move_below_center() {
        assert_eq!(
            ViewerState::entry_list_follow_offset(980.0, 180.0, 150.0, 1_000.0),
            1_000.0,
        );
    }
}

#[cfg(test)]
mod sort_save_state_tests {
    use super::*;

    fn viewer() -> ViewerState {
        ViewerState::new_raw(PathBuf::from("test.png"), [None; 4], None)
    }

    fn archive_viewer() -> ViewerState {
        let mut viewer = viewer();
        viewer.is_raw_file = false;
        viewer.entries.push(ViewerEntry {
            entry_name: "second".to_string(),
            display_name: "second".to_string(),
            date_key: 1,
            original_index: 1,
            stored_index: 1,
        });
        viewer
    }

    fn tb_viewport() -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1000.0, 800.0))
    }

    fn tb_cfg(pos: ThumbbarPos, idle_ms: u64) -> ViewerConfig {
        let mut cfg = ViewerConfig::default();
        cfg.thumbbar_pos = pos;
        cfg.thumbbar_idle_hide_ms = idle_ms;
        cfg
    }

    fn tb_viewer() -> ViewerState {
        let mut v = archive_viewer();
        v.entries = (0..10)
            .map(|i| ViewerEntry {
                entry_name: format!("p{i}"),
                display_name: format!("p{i}"),
                date_key: i,
                original_index: i as usize,
                stored_index: i as usize,
            })
            .collect();
        v
    }

    #[test]
    fn thumbbar_trigger_for_top_and_bottom_excludes_the_page_turn_zones() {
        let vp = tb_viewport();
        for pos in [ThumbbarPos::Top, ThumbbarPos::Bottom] {
            let (bar, trig) = ViewerState::thumbbar_rects(pos, vp, 116.0, 40.0, 0.0).unwrap();
            // 左右の保護域(100px)の内側は発火しない
            assert!(!trig.contains(egui::pos2(50.0, bar.center().y)));
            assert!(!trig.contains(egui::pos2(950.0, bar.center().y)));
            assert!(trig.contains(egui::pos2(500.0, bar.center().y)));
        }
    }

    /// サムネバーの配置基準は `ui.clip_rect()`（余白を含むパネル全体）でなければならない。
    /// CentralPanel の既定は内側余白8pxがあり、`ui.cursor()`/`available_size()` 基準（viewport_rect）だと
    /// 画面端から8px浮く。この前提（clip が余白込みの全体であること）が egui の更新で崩れていないかを確かめる。
    #[test]
    fn central_panel_clip_rect_includes_the_inner_margin_unlike_the_cursor_area() {
        let ctx = egui::Context::default();
        let vp = tb_viewport();
        let mut seen = None;
        let _ = ctx.run_ui(egui::RawInput { screen_rect: Some(vp), ..Default::default() }, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                seen = Some((ui.clip_rect(), ui.cursor().left_top()));
            });
        });
        let (clip, cursor) = seen.unwrap();
        assert_eq!(clip, vp, "clip は余白込みの全体");
        assert!(cursor.x > 0.0 && cursor.y > 0.0, "cursor 基準は余白ぶん内側: {cursor:?}");
    }

    #[test]
    fn thumbbar_bars_sit_flush_against_the_screen_edges_with_no_margin() {
        let vp = tb_viewport();
        let (b, _) = ViewerState::thumbbar_rects(ThumbbarPos::Bottom, vp, 116.0, 40.0, 0.0).unwrap();
        assert_eq!((b.min.x, b.max.x, b.max.y), (0.0, 1000.0, 800.0));
        let (l, _) = ViewerState::thumbbar_rects(ThumbbarPos::Left, vp, 116.0, 40.0, 0.0).unwrap();
        assert_eq!((l.min.x, l.max.y), (0.0, 800.0));
        let (r, _) = ViewerState::thumbbar_rects(ThumbbarPos::Right, vp, 116.0, 40.0, 0.0).unwrap();
        assert_eq!((r.max.x, r.max.y), (1000.0, 800.0));
    }

    #[test]
    fn thumbbar_top_bar_is_narrowed_by_50px_each_side_and_flush_to_the_top_when_nothing_is_shown() {
        let vp = tb_viewport();
        let (bar, trig) = ViewerState::thumbbar_rects(ThumbbarPos::Top, vp, 116.0, 40.0, 0.0).unwrap();
        assert_eq!((bar.min.x, bar.max.x), (50.0, 950.0)); // 左右50pxずつの遊び（中央寄せ）
        assert_eq!(bar.min.y, 0.0); // メニューバー・ファイル名バーを無視して上端
        assert_eq!(trig.min.y, 0.0); // 上端のホバーで発火する
    }

    #[test]
    fn thumbbar_top_bar_and_its_trigger_move_below_the_menu_and_title_bars() {
        let vp = tb_viewport();
        // メニュー(30)＋ファイル名バー(32)が出ているとき
        let (bar, trig) = ViewerState::thumbbar_rects(ThumbbarPos::Top, vp, 116.0, 62.0, 62.0).unwrap();
        assert_eq!(bar.min.y, 62.0);
        assert_eq!(trig.min.y, 62.0); // 検知域も2つのバーより下
        // 左右バーの上端は従来どおり上端40px以上（メニュー等が出ていればその下）を空ける
        for pos in [ThumbbarPos::Left, ThumbbarPos::Right] {
            let (bar, _) = ViewerState::thumbbar_rects(pos, vp, 116.0, 62.0, 62.0).unwrap();
            assert!(bar.min.y >= 62.0);
            let (bar0, _) = ViewerState::thumbbar_rects(pos, vp, 116.0, 40.0, 0.0).unwrap();
            assert!(bar0.min.y >= 40.0);
        }
    }

    #[test]
    fn thumbbar_top_stack_is_the_height_of_whichever_of_menu_and_title_bars_is_shown() {
        let mut v = tb_viewer();
        assert_eq!(v.thumbbar_top_stack(), 0.0);
        v.title_band_shown = true;
        assert_eq!(v.thumbbar_top_stack(), ViewerState::TITLE_BAND_H);
        v.menubar_visible = true;
        v.menubar_overlay_h = 30.0;
        assert_eq!(v.thumbbar_top_stack(), 30.0 + ViewerState::TITLE_BAND_H);
        // メニューが引っ込んだら、ファイル名バーの分だけに戻る（Yを再調整）
        v.menubar_visible = false;
        assert_eq!(v.thumbbar_top_stack(), ViewerState::TITLE_BAND_H);
        v.title_band_shown = false;
        assert_eq!(v.thumbbar_top_stack(), 0.0);
    }

    #[test]
    fn top_thumbbar_guards_the_menu_triggers_with_its_rect_when_shown_and_its_trigger_when_hidden() {
        let ctx = egui::Context::default();
        let vp = tb_viewport();
        let cfg = tb_cfg(ThumbbarPos::Top, 3000);
        let mut v = tb_viewer();
        // 隠れている間: 発火域（x=100..900, 上端）がガード。上端中央ではメニューを出さない
        let _ = v.update_thumbbar_visibility(&cfg, vp, Some(egui::pos2(500.0, 500.0)), &ctx);
        let g = v.thumbbar_menu_guard.expect("上配置ではガードがある");
        assert!(g.contains(egui::pos2(500.0, 10.0)));
        assert!(!g.contains(egui::pos2(20.0, 10.0))); // 左右の遊び（x<50）はメニューを出せる
        // 発火域へ侵入して出る → ガードはバーの矩形（x=50..950）
        let bar = v.update_thumbbar_visibility(&cfg, vp, Some(egui::pos2(500.0, 10.0)), &ctx).unwrap();
        assert_eq!(v.thumbbar_menu_guard, Some(bar));
        assert!(!bar.contains(egui::pos2(20.0, 10.0)));
        // メニュー・ファイル名バーが出たら、バーは押し下げられる
        v.menubar_visible = true;
        v.menubar_overlay_h = 30.0;
        v.title_band_shown = true;
        let moved = v.update_thumbbar_visibility(&cfg, vp, Some(egui::pos2(500.0, 100.0)), &ctx).unwrap();
        assert_eq!(moved.min.y, 62.0);
    }

    #[test]
    fn non_top_thumbbar_guards_the_top_edge_only_while_shown_and_leaves_the_side_gaps_open() {
        let ctx = egui::Context::default();
        let vp = tb_viewport();
        for pos in [ThumbbarPos::Bottom, ThumbbarPos::Left, ThumbbarPos::Right] {
            let cfg = tb_cfg(pos, 3000);
            let mut v = tb_viewer();
            // 隠れている間はガードなし（メニューは通常どおり出る）
            let _ = v.update_thumbbar_visibility(&cfg, vp, Some(egui::pos2(500.0, 300.0)), &ctx);
            assert!(v.thumbbar_menu_guard.is_none(), "{pos:?}");
            // 出ている間: 上端中央はガード、左右の遊び（x<50, x>w-50）はメニューを出せる
            v.thumbbar_visible = true;
            let _ = v.update_thumbbar_visibility(&cfg, vp, Some(egui::pos2(500.0, 300.0)), &ctx);
            let g = v.thumbbar_menu_guard.unwrap_or_else(|| panic!("{pos:?}: 出ている間はガードがある"));
            assert!(g.contains(egui::pos2(500.0, 10.0)), "{pos:?}");
            assert!(g.contains(egui::pos2(60.0, 10.0)), "{pos:?}");
            assert!(!g.contains(egui::pos2(20.0, 10.0)), "{pos:?}");
            assert!(!g.contains(egui::pos2(980.0, 10.0)), "{pos:?}");
        }
    }

    #[test]
    fn title_band_is_not_newly_shown_inside_the_top_thumbbar_guard_but_is_from_the_side_gaps() {
        let ctx = egui::Context::default();
        let vp = tb_viewport();
        let mut v = tb_viewer();
        v.title_band_hide_at = Some(0.0); // 引っ込んでいる状態（time=10 では期限切れ）
        v.thumbbar_menu_guard = Some(egui::Rect::from_min_max(egui::pos2(50.0, 0.0), egui::pos2(950.0, 116.0)));
        // バーの上端ではファイル名バーを出さない
        assert!(!v.tick_title_band(&ctx, 10.0, Some(egui::pos2(500.0, 10.0)), vp, vp));
        // 左右の遊び（x<50）の上端からは出る
        assert!(v.tick_title_band(&ctx, 10.0, Some(egui::pos2(20.0, 10.0)), vp, vp));
    }

    #[test]
    fn thumbbar_trigger_for_left_and_right_is_the_bottom_corner_only() {
        let vp = tb_viewport();
        let (_, l) = ViewerState::thumbbar_rects(ThumbbarPos::Left, vp, 116.0, 40.0, 0.0).unwrap();
        assert!(l.contains(egui::pos2(10.0, 790.0)));
        assert!(!l.contains(egui::pos2(10.0, 400.0)));
        assert!(!l.contains(egui::pos2(990.0, 790.0)));
        let (_, r) = ViewerState::thumbbar_rects(ThumbbarPos::Right, vp, 116.0, 40.0, 0.0).unwrap();
        assert!(r.contains(egui::pos2(990.0, 790.0)));
        assert!(!r.contains(egui::pos2(10.0, 790.0)));
        assert!(ViewerState::thumbbar_rects(ThumbbarPos::None, vp, 116.0, 40.0, 0.0).is_none());
    }

    #[test]
    fn thumbbar_corner_height_is_30_percent_of_the_screen_with_a_100px_floor() {
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(near(ViewerState::thumbbar_corner_h(800.0), 240.0));
        assert!(near(ViewerState::thumbbar_corner_h(1080.0), 324.0));
        // 低いウィンドウでも100pxは確保する。ウィンドウ自体が100pxより低ければ全高まで
        assert_eq!(ViewerState::thumbbar_corner_h(200.0), 100.0);
        assert_eq!(ViewerState::thumbbar_corner_h(60.0), 60.0);
    }

    #[test]
    fn left_and_right_bar_trigger_grows_with_the_screen_height_and_matches_the_page_turn_carve_out() {
        let vp = tb_viewport(); // 高さ800 → 角の高さ240（y>560）
        for pos in [ThumbbarPos::Left, ThumbbarPos::Right] {
            let (_, trig) = ViewerState::thumbbar_rects(pos, vp, 116.0, 40.0, 0.0).unwrap();
            assert!((trig.height() - 240.0).abs() < 0.01);
            assert_eq!(trig.width(), 100.0); // 幅は固定
            // 発火域とページ送りのくり抜きが同じ範囲（境界の上下で入れ替わる）
            let x = if pos == ThumbbarPos::Left { 10.0 } else { 990.0 };
            let inside = egui::pos2(x, 600.0);
            let above = egui::pos2(x, 500.0);
            assert!(trig.contains(inside) && !trig.contains(above));
            assert_eq!(ViewerState::edge_turn_zone_at(vp, inside, pos), None);
            assert!(ViewerState::edge_turn_zone_at(vp, above, pos).is_some());
        }
    }

    #[test]
    fn edge_turn_zone_is_carved_out_at_the_corner_on_the_thumbbar_side_only() {
        let vp = tb_viewport();
        let in_left_corner = egui::pos2(10.0, 790.0);
        let in_right_corner = egui::pos2(990.0, 790.0);
        // バーなし/上下バー: 従来どおり左右下角もページ送りゾーン
        assert_eq!(ViewerState::edge_turn_zone_at(vp, in_left_corner, ThumbbarPos::None), Some(true));
        assert_eq!(ViewerState::edge_turn_zone_at(vp, in_right_corner, ThumbbarPos::Bottom), Some(false));
        // 左バー: 左下角だけくり抜く。右下角は残る
        assert_eq!(ViewerState::edge_turn_zone_at(vp, in_left_corner, ThumbbarPos::Left), None);
        assert_eq!(ViewerState::edge_turn_zone_at(vp, in_right_corner, ThumbbarPos::Left), Some(false));
        // 右バー: 右下角だけくり抜く
        assert_eq!(ViewerState::edge_turn_zone_at(vp, in_right_corner, ThumbbarPos::Right), None);
        // くり抜き域より上は左右とも従来どおり
        assert_eq!(ViewerState::edge_turn_zone_at(vp, egui::pos2(10.0, 400.0), ThumbbarPos::Left), Some(true));
    }

    #[test]
    fn thumbbar_appears_on_trigger_entry_stays_while_pointer_is_inside_and_is_hidden_by_default() {
        let ctx = egui::Context::default();
        let vp = tb_viewport();
        let cfg = tb_cfg(ThumbbarPos::Bottom, 3000);
        let mut v = tb_viewer();
        // 初期は隠れている。ページ送り相当の状態変化では出ない
        assert!(v.update_thumbbar_visibility(&cfg, vp, Some(egui::pos2(500.0, 300.0)), &ctx).is_none());
        // 発火域（下帯の中央）への侵入で出る
        let bar = v.update_thumbbar_visibility(&cfg, vp, Some(egui::pos2(500.0, 790.0)), &ctx);
        assert!(bar.is_some());
        // バー上にいる間は、待機時間を超えても消えない（タイマーは進まず更新される）
        v.thumbbar_last_activity = Instant::now() - Duration::from_millis(10_000);
        let bar_c = bar.unwrap().center();
        assert!(v.update_thumbbar_visibility(&cfg, vp, Some(bar_c), &ctx).is_some());
        // バーを出てから待機時間が過ぎたら消える
        v.thumbbar_last_activity = Instant::now() - Duration::from_millis(10_000);
        assert!(v.update_thumbbar_visibility(&cfg, vp, Some(egui::pos2(500.0, 100.0)), &ctx).is_none());
        // 消えた後は、バーの位置にいても発火域でなければ再表示されない（左右ページ送り保護域）
        assert!(v.update_thumbbar_visibility(&cfg, vp, Some(egui::pos2(30.0, 790.0)), &ctx).is_none());
    }

    #[test]
    fn thumbbar_does_not_hide_before_the_wait_elapses_after_leaving() {
        let ctx = egui::Context::default();
        let vp = tb_viewport();
        let cfg = tb_cfg(ThumbbarPos::Bottom, 3000);
        let mut v = tb_viewer();
        assert!(v.update_thumbbar_visibility(&cfg, vp, Some(egui::pos2(500.0, 790.0)), &ctx).is_some());
        assert!(v.update_thumbbar_visibility(&cfg, vp, Some(egui::pos2(500.0, 100.0)), &ctx).is_some());
    }

    /// エントリリストを1フレーム回す（ホバー位置を渡して表示・非表示の判定も走らせ、表示中なら描く）。
    fn run_entry_list_frame(v: &mut ViewerState, ctx: &egui::Context, hover: Option<egui::Pos2>) {
        let vp = tb_viewport();
        let _ = ctx.run_ui(egui::RawInput { screen_rect: Some(vp), ..Default::default() }, |ui| {
            let ctx = ui.ctx().clone();
            if let Some(rect) = v.update_entry_list_visibility(&ctx, hover, vp) {
                v.draw_entry_list_overlay(ui, &ctx, rect);
            }
        });
    }

    #[test]
    fn entry_list_stays_while_swiping_even_if_the_pointer_leaves_it() {
        let ctx = egui::Context::default();
        let vp = tb_viewport();
        let mut v = tb_viewer();
        let button = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // 開く（左上のホバー域）→ 矩形が確定
        run_entry_list_frame(&mut v, &ctx, Some(egui::pos2(10.0, 10.0)));
        run_entry_list_frame(&mut v, &ctx, Some(egui::pos2(10.0, 300.0)));
        let inside = egui::pos2(50.0, 300.0);
        let outside = egui::pos2(600.0, 300.0);
        // リスト上で押す
        ctx.begin_pass(egui::RawInput { events: vec![egui::Event::PointerMoved(inside), button(inside, true)], ..Default::default() });
        let _ = v.update_entry_list_visibility(&ctx, Some(inside), vp);
        let _ = ctx.end_pass();
        // 押したままリスト外（隠れる距離）へ出ても隠れない
        ctx.begin_pass(egui::RawInput { events: vec![egui::Event::PointerMoved(outside)], ..Default::default() });
        let _ = v.update_entry_list_visibility(&ctx, Some(outside), vp);
        let _ = ctx.end_pass();
        assert!(v.entry_list_visible);
        // 離したあと、リスト外にいるなら隠れる
        ctx.begin_pass(egui::RawInput { events: vec![button(outside, false)], ..Default::default() });
        let _ = v.update_entry_list_visibility(&ctx, Some(outside), vp);
        let _ = ctx.end_pass();
        assert!(!v.entry_list_visible);
    }

    #[test]
    fn entry_list_overlay_does_not_reserve_space_so_the_image_area_does_not_shrink() {
        let ctx = egui::Context::default();
        let mut v = tb_viewer();
        v.entry_list_visible = true;
        let vp = tb_viewport();
        let mut before = egui::Rect::NOTHING;
        let mut after = egui::Rect::NOTHING;
        let _ = ctx.run_ui(egui::RawInput { screen_rect: Some(vp), ..Default::default() }, |ui| {
            let ctx = ui.ctx().clone();
            before = ui.available_rect_before_wrap();
            let rect = v.update_entry_list_visibility(&ctx, Some(egui::pos2(10.0, 300.0)), vp).unwrap();
            v.draw_entry_list_overlay(ui, &ctx, rect);
            after = ui.available_rect_before_wrap();
        });
        assert_eq!(before, after, "リストを出しても残り領域（本画像の領域）は変わらない");
    }

    #[test]
    fn entry_list_starts_below_the_menu_and_title_zone_and_resets_when_hidden() {
        let ctx = egui::Context::default();
        let mut v = tb_viewer();
        v.menubar_overlay_h = 30.0;
        // 左上のホバー域で開く
        run_entry_list_frame(&mut v, &ctx, Some(egui::pos2(10.0, 10.0)));
        assert!(v.entry_list_visible);
        let rect = v.entry_list_rect.expect("表示中は矩形が記録される");
        // メニューバー(30)＋タイトルバー(32)の下から始まる
        assert!(rect.min.y >= 62.0, "min.y={}", rect.min.y);
        // 表示中に1フレーム回すと、現在行への初期スクロールが記録される
        run_entry_list_frame(&mut v, &ctx, Some(egui::pos2(10.0, 300.0)));
        assert!(v.entry_list_scrolled_lo.is_some());
        // 右へ出て隠す → 矩形とスクロール記録がリセットされる
        run_entry_list_frame(&mut v, &ctx, Some(egui::pos2(600.0, 300.0)));
        assert!(!v.entry_list_visible);
        assert!(v.entry_list_rect.is_none());
        assert!(v.entry_list_scrolled_lo.is_none());
    }

    #[test]
    fn thumbbar_stays_while_swiping_even_if_the_pointer_leaves_the_bar() {
        let ctx = egui::Context::default();
        let vp = tb_viewport();
        let cfg = tb_cfg(ThumbbarPos::Bottom, 3000);
        let mut v = tb_viewer();
        let bar = v.update_thumbbar_visibility(&cfg, vp, Some(egui::pos2(500.0, 790.0)), &ctx).unwrap();
        let inside = bar.center();
        let outside = egui::pos2(500.0, 100.0);
        let button = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // バー上で押す
        ctx.begin_pass(egui::RawInput { events: vec![egui::Event::PointerMoved(inside), button(inside, true)], ..Default::default() });
        assert!(v.update_thumbbar_visibility(&cfg, vp, Some(inside), &ctx).is_some());
        let _ = ctx.end_pass();
        // 押したままバー外へ出て、待機時間を超えても消えない
        v.thumbbar_last_activity = Instant::now() - Duration::from_millis(10_000);
        ctx.begin_pass(egui::RawInput { events: vec![egui::Event::PointerMoved(outside)], ..Default::default() });
        assert!(v.update_thumbbar_visibility(&cfg, vp, Some(outside), &ctx).is_some());
        let _ = ctx.end_pass();
        // 離したら、バー外にいるので待機時間の経過で消える
        v.thumbbar_last_activity = Instant::now() - Duration::from_millis(10_000);
        ctx.begin_pass(egui::RawInput { events: vec![button(outside, false)], ..Default::default() });
        assert!(v.update_thumbbar_visibility(&cfg, vp, Some(outside), &ctx).is_none());
        let _ = ctx.end_pass();
    }

    #[test]
    fn thumbbar_is_suppressed_while_the_entry_list_is_open_and_zero_wait_means_always_visible() {
        let ctx = egui::Context::default();
        let vp = tb_viewport();
        let mut v = tb_viewer();
        // 待機時間0: トリガーなしで常時表示
        let always = tb_cfg(ThumbbarPos::Top, 0);
        assert!(v.update_thumbbar_visibility(&always, vp, None, &ctx).is_some());
        // エントリリスト表示中は出さない（0でも）
        v.entry_list_visible = true;
        assert!(v.update_thumbbar_visibility(&always, vp, None, &ctx).is_none());
        // 配置なし・1ファイルのときも出ない
        v.entry_list_visible = false;
        assert!(v.update_thumbbar_visibility(&tb_cfg(ThumbbarPos::None, 0), vp, None, &ctx).is_none());
        let mut single = viewer();
        single.entries.truncate(1);
        assert!(single.update_thumbbar_visibility(&always, vp, None, &ctx).is_none());
    }

    #[test]
    fn cycling_the_thumbbar_from_the_palette_shows_it_immediately() {
        let ctx = egui::Context::default();
        let vp = tb_viewport();
        let mut cfg = tb_cfg(ThumbbarPos::None, 3000);
        let mut v = tb_viewer();
        v.cycle_thumbbar_pos(&ctx, &mut cfg);
        assert_eq!(cfg.thumbbar_pos, ThumbbarPos::Bottom);
        // ポインターがバー外でも、押した瞬間は表示される（待機時間はそこから数える）
        assert!(v.update_thumbbar_visibility(&cfg, vp, Some(egui::pos2(500.0, 100.0)), &ctx).is_some());
    }

    #[test]
    fn jump_target_single_page_lands_on_the_page_itself() {
        assert_eq!(ViewerState::jump_target(0, 0, false, 30), (0, false));
        assert_eq!(ViewerState::jump_target(19, 0, false, 30), (19, false));
        // 範囲外は実ページへ丸める
        assert_eq!(ViewerState::jump_target(-1, 0, false, 30), (0, false));
        assert_eq!(ViewerState::jump_target(30, 0, false, 30), (29, false));
    }

    #[test]
    fn jump_target_spread_lands_on_the_spread_containing_the_page_for_every_offset() {
        for offset in [-1, 0, 1] {
            for page in 0..30 {
                let (base, force_left) = ViewerState::jump_target(page, offset, true, 30);
                let (eff_offset, lo) = if force_left { (-1, base - 1) } else { (offset, base + offset) };
                assert!(lo == page || lo + 1 == page, "off={offset} page={page} lo={lo}");
                // lo は（実効）offset と偶奇が一致し、spread_base は 2 の倍数
                assert_eq!((lo - eff_offset).rem_euclid(2), 0, "parity off={offset} page={page}");
                assert_eq!(base.rem_euclid(2), 0, "base off={offset} page={page}");
            }
        }
    }

    #[test]
    fn jump_target_shifted_offset_to_first_page_falls_back_to_virtual_left() {
        // offset=+1 では lo=-1 を表せないため仮想左(-1)へ倒す
        assert_eq!(ViewerState::jump_target(0, 1, true, 30), (0, true));
        assert_eq!(ViewerState::jump_target(0, -1, true, 30), (0, true));
        assert_eq!(ViewerState::jump_target(0, 0, true, 30), (0, false));
    }

    #[test]
    fn jump_to_page_keeps_spread_offset_and_shows_the_clicked_page() {
        let mut viewer = viewer();
        viewer.entries = (0..30)
            .map(|i| ViewerEntry {
                entry_name: format!("p{i}"),
                display_name: format!("p{i}"),
                date_key: i,
                original_index: i as usize,
                stored_index: i as usize,
            })
            .collect();
        viewer.offset.advance(); // 0 → +1
        viewer.jump_to_page(19, true, 30);
        assert_eq!(viewer.offset.value(), 1);
        let lo = viewer.spread_lo();
        assert!(lo == 19 || lo + 1 == 19);
        // 単ページでは offset が戻り、そのページそのものを表示
        viewer.jump_to_page(19, false, 30);
        assert_eq!(viewer.spread_lo(), 19);
        assert_eq!(viewer.offset.value(), 0);
    }

    #[test]
    fn saved_spread_offset_normalizes_both_shift_directions_to_virtual_first() {
        assert_eq!(normalize_saved_spread_offset(0), 0);
        assert_eq!(normalize_saved_spread_offset(-1), -1);
        assert_eq!(normalize_saved_spread_offset(1), -1);
        assert_eq!(normalize_saved_spread_offset(-2), -1);
        assert_eq!(normalize_saved_spread_offset(2), -1);
    }

    #[test]
    fn restoring_shifted_saved_spread_always_keeps_the_first_real_page() {
        for mode in [PageMode::SpreadLeft, PageMode::SpreadRight] {
            for offset in [-1, 1] {
                let mut viewer = archive_viewer();
                let mut cfg = ViewerConfig::default();

                viewer.restore_saved_spread(mode, offset, &mut cfg);

                assert_eq!(viewer.spread_lo(), -1, "saved offset {offset}");
                assert_eq!(viewer.offset.value(), -1, "saved offset {offset}");
                assert!(viewer.page_mode == mode);
            }
        }
    }

    #[test]
    fn aligned_saved_spread_starts_from_the_first_real_page() {
        let mut viewer = archive_viewer();
        let mut cfg = ViewerConfig::default();

        viewer.restore_saved_spread(PageMode::SpreadRight, 0, &mut cfg);

        assert_eq!(viewer.spread_lo(), 0);
        assert_eq!(viewer.offset.value(), 0);
    }

    #[test]
    fn opposite_runtime_shift_directions_are_the_same_saved_setting() {
        let mut viewer = archive_viewer();
        viewer.page_mode = PageMode::SpreadLeft;
        viewer.offset.advance();
        viewer.set_saved_spread(Some((PageMode::SpreadLeft, -1)));

        assert!(!viewer.spread_overwrite_enabled());

        viewer.page_mode = PageMode::SpreadRight;
        assert!(viewer.spread_overwrite_enabled());
    }

    #[test]
    fn backward_shift_is_blocked_when_it_would_show_two_virtual_pages() {
        let mut viewer = archive_viewer();
        viewer.page_mode = PageMode::SpreadLeft;
        viewer.offset.advance();
        viewer.spread_base = -2;
        assert_eq!(viewer.spread_lo(), -1);

        assert!(!viewer.can_shift_backward());
        viewer.shift_offset_backward();

        assert_eq!(viewer.spread_base, -2);
        assert_eq!(viewer.offset.value(), 1);
        assert_eq!(viewer.spread_lo(), -1);
    }

    #[test]
    fn forward_shift_is_blocked_when_it_would_show_two_virtual_pages() {
        let mut viewer = archive_viewer();
        viewer.page_mode = PageMode::SpreadRight;
        viewer.offset.retreat();
        viewer.spread_base = 2;
        assert_eq!(viewer.spread_lo(), 1);

        assert!(!viewer.can_shift_forward());
        viewer.shift_offset_forward();

        assert_eq!(viewer.spread_base, 2);
        assert_eq!(viewer.offset.value(), -1);
        assert_eq!(viewer.spread_lo(), 1);
    }

    #[test]
    fn offset_shift_remains_available_when_the_result_contains_a_real_page() {
        let mut viewer = archive_viewer();
        viewer.page_mode = PageMode::SpreadLeft;

        assert!(viewer.can_shift_backward());
        viewer.shift_offset_backward();
        assert_eq!(viewer.spread_lo(), -1);

        assert!(viewer.can_shift_forward());
        viewer.shift_offset_forward();
        assert_eq!(viewer.spread_lo(), 0);

        assert!(viewer.can_shift_forward());
        viewer.shift_offset_forward();
        assert_eq!(viewer.spread_lo(), 1);
    }

    #[test]
    fn cycle_spread_offset_bounces_minus_one_zero_plus_one_and_back() {
        let mut viewer = archive_viewer();
        viewer.page_mode = PageMode::SpreadLeft;

        assert_eq!(viewer.offset.value(), 0);
        viewer.cycle_spread_offset_and_toast();
        assert_eq!(viewer.offset.value(), -1);
        viewer.cycle_spread_offset_and_toast();
        assert_eq!(viewer.offset.value(), 0);
        viewer.cycle_spread_offset_and_toast();
        assert_eq!(viewer.offset.value(), 1);
        viewer.cycle_spread_offset_and_toast();
        assert_eq!(viewer.offset.value(), 0);
        viewer.cycle_spread_offset_and_toast();
        assert_eq!(viewer.offset.value(), -1);
    }

    #[test]
    fn cycle_apply_slot_wraps_from_undefined_through_one_to_four_and_back() {
        let mut viewer = archive_viewer();
        let ctx = egui::Context::default();
        viewer.slots = [
            Some(WindowSlot { x: 1, y: 1, w: 100, h: 100 }),
            Some(WindowSlot { x: 2, y: 2, w: 200, h: 200 }),
            Some(WindowSlot { x: 3, y: 3, w: 300, h: 300 }),
            Some(WindowSlot { x: 4, y: 4, w: 400, h: 400 }),
        ];

        assert_eq!(viewer.palette_slot_cycle_index, None);
        viewer.cycle_apply_slot_and_toast(&ctx);
        assert_eq!(viewer.palette_slot_cycle_index, Some(0));
        viewer.cycle_apply_slot_and_toast(&ctx);
        assert_eq!(viewer.palette_slot_cycle_index, Some(1));
        viewer.cycle_apply_slot_and_toast(&ctx);
        assert_eq!(viewer.palette_slot_cycle_index, Some(2));
        viewer.cycle_apply_slot_and_toast(&ctx);
        assert_eq!(viewer.palette_slot_cycle_index, Some(3));
        viewer.cycle_apply_slot_and_toast(&ctx);
        assert_eq!(viewer.palette_slot_cycle_index, Some(0));
    }

    #[test]
    fn single_page_archive_never_allows_a_shift_past_its_only_real_page() {
        let mut viewer = archive_viewer();
        viewer.entries.truncate(1);
        viewer.page_mode = PageMode::SpreadRight;

        assert!(!viewer.can_shift_forward());
        viewer.shift_offset_forward();
        assert_eq!(viewer.spread_lo(), 0);

        assert!(viewer.can_shift_backward());
        viewer.shift_offset_backward();
        assert_eq!(viewer.spread_lo(), -1);
        assert!(!viewer.can_shift_backward());
    }

    #[test]
    fn unsaved_viewer_keeps_existing_name_ascending_default() {
        let viewer = viewer();
        let current = viewer.current_sort_snapshot();
        assert!(matches!(current.0, ViewerSortKey::Name));
        assert!(current.1);
        assert!(!viewer.sort_save_toggle_on());
        assert!(!viewer.sort_save_changed());
    }

    #[test]
    fn saved_sort_reports_changes_to_key_or_direction() {
        let mut viewer = viewer();
        viewer.set_saved_sort(Some((ViewerSortKey::Name, true)));
        assert!(viewer.sort_save_toggle_on());
        assert!(!viewer.sort_save_changed());

        viewer.sort_key = ViewerSortKey::Natural;
        assert!(viewer.sort_save_changed());

        viewer.sort_key = ViewerSortKey::Name;
        viewer.sort_ascending = false;
        assert!(viewer.sort_save_changed());

        viewer.set_saved_sort(Some((ViewerSortKey::Name, false)));
        assert!(!viewer.sort_save_changed());
    }

    #[test]
    fn clearing_saved_sort_keeps_current_sort_and_page_position() {
        let mut viewer = viewer();
        viewer.entries = vec![
            ViewerEntry {
                entry_name: "b".to_string(),
                display_name: "b".to_string(),
                date_key: 2,
                original_index: 0,
                stored_index: 0,
            },
            ViewerEntry {
                entry_name: "a".to_string(),
                display_name: "a".to_string(),
                date_key: 1,
                original_index: 1,
                stored_index: 1,
            },
        ];
        viewer.sort_key = ViewerSortKey::Date;
        viewer.sort_ascending = false;
        viewer.saved_sort = Some((ViewerSortKey::Date, false));
        viewer.spread_base = 4;

        viewer.clear_saved_sort();

        assert!(!viewer.sort_save_toggle_on());
        let current = viewer.current_sort_snapshot();
        assert!(matches!(current.0, ViewerSortKey::Date));
        assert!(!current.1);
        assert_eq!(viewer.entries[0].display_name, "b");
        assert_eq!(viewer.entries[1].display_name, "a");
        assert_eq!(viewer.spread_base, 4);
    }

    #[test]
    fn clearing_already_default_sort_does_not_reset_page_position() {
        let mut viewer = viewer();
        viewer.saved_sort = Some((ViewerSortKey::Name, true));
        viewer.spread_base = 4;

        viewer.clear_saved_sort();

        assert!(!viewer.sort_save_toggle_on());
        assert_eq!(viewer.spread_base, 4);
    }

    #[test]
    fn split_layer_extracts_trailing_paren_number() {
        assert_eq!(split_layer("001.jpg"), (0, "001.jpg".to_string()));
        assert_eq!(split_layer("001 (2).jpg"), (2, "001.jpg".to_string()));
        assert_eq!(split_layer("001(3).jpg"), (3, "001.jpg".to_string()));
        assert_eq!(split_layer("a (b).jpg"), (0, "a (b).jpg".to_string()));
        assert_eq!(split_layer("(2).jpg"), (0, "(2).jpg".to_string()));
        assert_eq!(split_layer("x (2) y.jpg"), (0, "x (2) y.jpg".to_string()));
        assert_eq!(split_layer("noext (4)"), (4, "noext".to_string()));
    }

    #[test]
    fn nat_layer_orders_layer_major_then_number() {
        let mut names = vec![
            "002 (2).jpg", "001.jpg", "002.jpg", "003 (3).jpg", "001 (2).jpg",
            "003.jpg", "002 (3).jpg", "003 (2).jpg", "010.jpg", "010 (2).jpg",
        ];
        names.sort_by(|a, b| nat_layer_cmp(a, b));
        assert_eq!(
            names,
            vec![
                "001.jpg", "002.jpg", "003.jpg", "010.jpg",
                "001 (2).jpg", "002 (2).jpg", "003 (2).jpg", "010 (2).jpg",
                "002 (3).jpg", "003 (3).jpg",
            ]
        );
        // 行頭番号優先（従来の自然順）は番号ごとに層が混ざる
        let mut lead = vec!["002.jpg", "001 (2).jpg", "001.jpg"];
        lead.sort_by(|a, b| nat_cmp(a, b));
        assert_eq!(lead, vec!["001 (2).jpg", "001.jpg", "002.jpg"]);
    }

    #[test]
    fn natural_layer_sort_applies_to_entries_and_descends() {
        let mut viewer = viewer();
        viewer.entries = ["002 (2).jpg", "001.jpg", "002.jpg", "001 (2).jpg"]
            .iter()
            .enumerate()
            .map(|(i, n)| crate::types::ViewerEntry {
                display_name: n.to_string(),
                entry_name: n.to_string(),
                date_key: 0,
                original_index: i,
                stored_index: i,
            })
            .collect();
        viewer.sort_key = ViewerSortKey::NaturalLayer;
        viewer.sort_ascending = true;
        viewer.sort_entries();
        let order: Vec<_> = viewer.entries.iter().map(|e| e.display_name.as_str()).collect();
        assert_eq!(order, ["001.jpg", "002.jpg", "001 (2).jpg", "002 (2).jpg"]);
        viewer.sort_ascending = false;
        viewer.sort_entries();
        let order: Vec<_> = viewer.entries.iter().map(|e| e.display_name.as_str()).collect();
        assert_eq!(order, ["002 (2).jpg", "001 (2).jpg", "002.jpg", "001.jpg"]);
    }

    #[test]
    fn sort_setting_text_uses_unbracketed_localized_labels() {
        assert_eq!(
            ViewerState::sort_setting_text(ViewerSortKey::Name, true, i18n::Lang::Japanese),
            "名前 昇順"
        );
        assert_eq!(
            ViewerState::sort_setting_text(ViewerSortKey::Natural, false, i18n::Lang::English),
            "Natural:Lead Desc"
        );
        assert_eq!(
            ViewerState::sort_setting_text(ViewerSortKey::Date, true, i18n::Lang::Chinese),
            "日期 升序"
        );
    }

    #[test]
    fn saved_sort_is_applied_before_saved_spread_without_losing_offset() {
        let mut viewer = viewer();
        viewer.is_raw_file = false;
        viewer.entries = vec![
            ViewerEntry {
                entry_name: "old".to_string(),
                display_name: "old".to_string(),
                date_key: 1,
                original_index: 0,
                stored_index: 0,
            },
            ViewerEntry {
                entry_name: "new".to_string(),
                display_name: "new".to_string(),
                date_key: 2,
                original_index: 1,
                stored_index: 1,
            },
        ];

        viewer.restore_saved_sort(ViewerSortKey::Date, false);
        let mut cfg = ViewerConfig::default();
        viewer.restore_saved_spread(PageMode::SpreadLeft, 1, &mut cfg);

        assert_eq!(viewer.entries[0].display_name, "new");
        assert!(matches!(viewer.current_sort_snapshot().0, ViewerSortKey::Date));
        assert!(!viewer.current_sort_snapshot().1);
        assert!(matches!(viewer.page_mode, PageMode::SpreadLeft));
        assert_eq!(viewer.offset.value(), -1);
        assert_eq!(viewer.spread_lo(), -1);
    }

    #[test]
    fn restoring_existing_default_sort_does_not_reset_page_position() {
        let mut viewer = viewer();
        viewer.is_raw_file = false;
        viewer.spread_base = 4;

        viewer.restore_saved_sort(ViewerSortKey::Name, true);

        assert_eq!(viewer.spread_base, 4);
    }

    /// 格納順テスト用: 名前順と格納順が食い違う3ページ（格納順: c, a, b）。
    fn stored_viewer() -> ViewerState {
        let mut viewer = viewer();
        viewer.is_raw_file = false;
        viewer.is_virtual_book = false;
        let mk = |name: &str, orig: usize, stored: usize| ViewerEntry {
            entry_name: name.to_string(),
            display_name: name.to_string(),
            date_key: 0,
            original_index: orig,
            stored_index: stored,
        };
        // original_index は名前ソート後の位置（a=0, b=1, c=2）
        viewer.entries = vec![mk("a", 0, 1), mk("b", 1, 2), mk("c", 2, 0)];
        viewer
    }

    fn names(viewer: &ViewerState) -> Vec<&str> {
        viewer.entries.iter().map(|e| e.display_name.as_str()).collect()
    }

    #[test]
    fn stored_sort_follows_archive_order_and_keeps_original_index() {
        let mut viewer = stored_viewer();
        viewer.restore_saved_sort(ViewerSortKey::Stored, true);
        assert_eq!(names(&viewer), ["c", "a", "b"]);
        // キャッシュキーの original_index はソートで変化しない
        let origs: Vec<usize> = viewer.entries.iter().map(|e| e.original_index).collect();
        assert_eq!(origs, [2, 0, 1]);
        // 降順は格納順の逆
        viewer.restore_saved_sort(ViewerSortKey::Stored, false);
        assert_eq!(names(&viewer), ["b", "a", "c"]);
        // 名前順へ戻せる
        viewer.restore_saved_sort(ViewerSortKey::Name, true);
        assert_eq!(names(&viewer), ["a", "b", "c"]);
    }

    #[test]
    fn stored_sort_is_unavailable_for_folder_and_raw_file() {
        let mut viewer = stored_viewer();
        assert!(viewer.stored_sort_available());
        viewer.is_virtual_book = true;
        assert!(!viewer.stored_sort_available());
        // フォルダでは保存値・既定設定が格納順でも名前順のまま開く
        viewer.restore_saved_sort(ViewerSortKey::Stored, true);
        assert!(matches!(viewer.current_sort_snapshot().0, ViewerSortKey::Name));
        // 保存値(格納順)との差は「変更あり」と数えない
        viewer.set_saved_sort(Some((ViewerSortKey::Stored, true)));
        assert!(!viewer.sort_save_changed());
        // 万一 sort_key が Stored でも並びは名前順に読み替える
        viewer.sort_key = ViewerSortKey::Stored;
        viewer.sort_entries();
        assert_eq!(names(&viewer), ["a", "b", "c"]);
        // 単一画像も不可
        let mut raw = stored_viewer();
        raw.is_raw_file = true;
        assert!(!raw.stored_sort_available());
    }
}

#[cfg(test)]
mod bookmark_restore_tests {
    use super::*;

    fn viewer() -> ViewerState {
        ViewerState::new_raw(PathBuf::from("test.png"), [None; 4], None)
    }

    fn archive_viewer() -> ViewerState {
        let mut viewer = viewer();
        viewer.is_raw_file = false;
        viewer.entries = vec![
            ViewerEntry {
                entry_name: "first".to_string(),
                display_name: "first".to_string(),
                date_key: 0,
                original_index: 0,
                stored_index: 0,
            },
            ViewerEntry {
                entry_name: "second".to_string(),
                display_name: "second".to_string(),
                date_key: 1,
                original_index: 1,
                stored_index: 1,
            },
        ];
        viewer
    }

    #[test]
    fn restore_bookmark_position_jumps_to_matching_entry() {
        let mut viewer = archive_viewer();
        viewer.spread_base = 0;

        assert!(viewer.restore_bookmark_position("second"));

        assert_eq!(viewer.spread_base, 1);
        assert_eq!(viewer.offset.value(), 0);
    }

    #[test]
    fn restore_bookmark_position_fails_without_changing_state_when_entry_missing() {
        let mut viewer = archive_viewer();
        viewer.spread_base = 0;

        assert!(!viewer.restore_bookmark_position("missing"));

        assert_eq!(viewer.spread_base, 0, "見つからない場合は現在位置を変更しない");
    }

    #[test]
    fn current_bookmark_entry_name_reflects_spread_lo() {
        let mut viewer = archive_viewer();
        viewer.spread_base = 1;

        assert_eq!(viewer.current_bookmark_entry_name(), Some("second"));
    }

    #[test]
    fn current_bookmark_entry_name_is_none_for_virtual_leading_page() {
        let mut viewer = archive_viewer();
        viewer.spread_base = -1;

        assert_eq!(viewer.current_bookmark_entry_name(), None);
    }

    /// 回帰テスト：restore_saved_spread は spread_base を問答無用で0にリセットするため、
    /// しおり復帰は必ずその「後」に呼ぶ実装契約になっている（open_viewer側の呼び出し順）。
    /// 順序が入れ替わって再発しないよう、ここでその契約を固定する。
    #[test]
    fn restore_bookmark_position_after_spread_restore_wins() {
        let mut viewer = archive_viewer();
        let mut cfg = ViewerConfig::default();

        viewer.restore_saved_spread(PageMode::SpreadLeft, 0, &mut cfg);
        assert_eq!(viewer.spread_base, 0, "見開き復元は先頭へリセットする");

        assert!(viewer.restore_bookmark_position("second"));

        assert_eq!(viewer.spread_base, 1, "しおり復帰が見開き復元を上書きして残る");
    }

    #[test]
    fn rating_click_updates_value_and_requests_an_absolute_save() {
        use crate::controller::RatingSaveAction;
        use crate::rating_overlay::RatingEvent;
        let mut viewer = archive_viewer();
        viewer.set_saved_rating(7);
        assert_eq!(viewer.rating_half, 7, "DB保存値で初期表示する");
        assert_eq!(viewer.take_rating_action(), None, "触らなければ保存要求は出ない");

        viewer.apply_rating_event(RatingEvent::Set(3));
        assert_eq!(viewer.rating_half, 3);
        assert_eq!(viewer.take_rating_action(), Some(RatingSaveAction::Set(3)));
        assert_eq!(viewer.take_rating_action(), None, "要求は1回で取り出される");

        // 同じ位置の連打は毎回同じ絶対値の保存要求になる
        viewer.apply_rating_event(RatingEvent::Set(3));
        viewer.apply_rating_event(RatingEvent::Set(3));
        assert_eq!(viewer.take_rating_action(), Some(RatingSaveAction::Set(3)));
    }

    #[test]
    fn rating_clear_requests_a_clear_even_when_already_unrated() {
        use crate::controller::RatingSaveAction;
        use crate::rating_overlay::RatingEvent;
        let mut viewer = archive_viewer();
        assert_eq!(viewer.rating_half, 0);
        viewer.apply_rating_event(RatingEvent::Unset);
        assert_eq!(viewer.rating_half, 0);
        assert_eq!(viewer.take_rating_action(), Some(RatingSaveAction::Clear));
    }

    #[test]
    fn rating_close_only_hides_the_overlay_and_never_requests_a_save() {
        use crate::rating_overlay::RatingEvent;
        let mut viewer = archive_viewer();
        viewer.set_saved_rating(4);
        viewer.apply_rating_event(RatingEvent::Close);
        assert!(viewer.rating_overlay_dismissed);
        assert_eq!(viewer.rating_half, 4, "Xでは評価値を変えない");
        assert_eq!(viewer.take_rating_action(), None);
    }

    #[test]
    fn bar_step_syncs_with_overlay_value_and_saves_absolute() {
        use crate::controller::RatingSaveAction;
        use crate::rating_overlay::RatingEvent;
        let mut viewer = archive_viewer();
        // 未評価から＋ → ★0.5
        viewer.step_rating_from_bar(true);
        assert_eq!(viewer.rating_half, 1);
        assert_eq!(viewer.take_rating_action(), Some(RatingSaveAction::Set(1)));
        // 巻末オーバーレイで★3.5にしたあと、barの＋は同じ値から続く（同期）
        viewer.apply_rating_event(RatingEvent::Set(7));
        viewer.take_rating_action();
        viewer.step_rating_from_bar(true);
        assert_eq!(viewer.rating_half, 8);
        assert_eq!(viewer.take_rating_action(), Some(RatingSaveAction::Set(8)));
        // ★0.5から－で未評価（トーストを伴うClearではなく、絶対値0の保存）
        viewer.set_saved_rating(1);
        viewer.step_rating_from_bar(false);
        assert_eq!(viewer.rating_half, 0);
        assert_eq!(viewer.take_rating_action(), Some(RatingSaveAction::Set(0)));
    }

    #[test]
    fn bar_step_at_limits_does_nothing() {
        let mut viewer = archive_viewer();
        viewer.step_rating_from_bar(false);
        assert_eq!(viewer.rating_half, 0);
        assert_eq!(viewer.take_rating_action(), None, "0で－は保存要求を出さない");
        viewer.set_saved_rating(crate::rating_overlay::MAX_HALF);
        viewer.step_rating_from_bar(true);
        assert_eq!(viewer.rating_half, crate::rating_overlay::MAX_HALF);
        assert_eq!(viewer.take_rating_action(), None, "★5.0で＋は保存要求を出さない");
    }

    #[test]
    fn saved_rating_above_max_is_clamped_for_display() {
        let mut viewer = archive_viewer();
        viewer.set_saved_rating(99);
        assert_eq!(viewer.rating_half, crate::rating_overlay::MAX_HALF);
    }
}

#[cfg(test)]
mod decode_edge_tests {
    use super::clamp_decode_edge;

    #[test]
    fn edge_within_limit_is_unchanged() {
        assert_eq!(clamp_decode_edge(4000, 8192), 4000);
        assert_eq!(clamp_decode_edge(8192, 8192), 8192);
    }

    #[test]
    fn edge_over_limit_is_clamped() {
        // 見開きの2倍・GUI設定の最大値の2倍でも、テクスチャ1辺の上限を超えない。
        assert_eq!(clamp_decode_edge(8000 * 2, 8192), 8192);
        assert_eq!(clamp_decode_edge(7680u32.saturating_mul(2), 8192), 8192);
        assert_eq!(clamp_decode_edge(u32::MAX, 8192), 8192);
    }

    #[test]
    fn edge_is_never_zero() {
        assert_eq!(clamp_decode_edge(0, 8192), 1);
        assert_eq!(clamp_decode_edge(100, 0), 1);
    }

    #[test]
    fn magnifier_target_widens_only_the_overflow_axis() {
        use super::magnifier_decode_target;
        use crate::magnifier::FitMode;
        assert_eq!(magnifier_decode_target(4000, 8192, FitMode::Contain), (4000, 4000));
        assert_eq!(magnifier_decode_target(4000, 8192, FitMode::Width), (4000, 8192));
        assert_eq!(magnifier_decode_target(4000, 8192, FitMode::Height), (8192, 4000));
        // 設定値がテクスチャ上限を超えても、上限で頭打ちになる。
        assert_eq!(magnifier_decode_target(15360, 8192, FitMode::Width), (8192, 8192));
    }

    #[test]
    fn width_fit_keeps_a_tall_webtoon_wide_enough() {
        use super::magnifier_decode_target;
        use crate::magnifier::FitMode;
        // 800x6000 の縦長は、幅フィットなら縮められず原寸のままデコードされる（従来の正方形目標だと 533x4000）。
        let (tw, th) = magnifier_decode_target(4000, 8192, FitMode::Width);
        assert_eq!(crate::anim::fit_within(800, 6000, tw, th), (800, 6000));
        let (tw, th) = magnifier_decode_target(4000, 8192, FitMode::Contain);
        assert_eq!(crate::anim::fit_within(800, 6000, tw, th), (533, 4000));
        // 上限を超える 800x20000 は、テクスチャ上限（8192）までの縮小で止まる（幅は 327px）。
        let (tw, th) = magnifier_decode_target(4000, 8192, FitMode::Width);
        assert_eq!(crate::anim::fit_within(800, 20000, tw, th), (327, 8192));
    }

    #[test]
    fn guardrail_target_follows_the_fit_mode_for_the_original_size_setting() {
        use crate::magnifier::FitMode;
        let v = super::ViewerState::new_raw(std::path::PathBuf::from("t.png"), [None; 4], None);
        // 単ページ・実測前のテクスチャ上限(8192)。全体は従来どおり正方形。
        assert_eq!(v.guardrail_decode_target(4000, FitMode::Contain), (4000, 4000));
        assert_eq!(v.guardrail_decode_target(4000, FitMode::Width), (4000, 8192));
        assert_eq!(v.guardrail_decode_target(4000, FitMode::Height), (8192, 4000));
    }

    #[test]
    fn height_fit_keeps_a_wide_panorama_tall_enough() {
        use super::magnifier_decode_target;
        use crate::magnifier::FitMode;
        let (tw, th) = magnifier_decode_target(4000, 8192, FitMode::Height);
        assert_eq!(crate::anim::fit_within(6000, 800, tw, th), (6000, 800));
    }
}

/// 虫眼鏡モードの入退場を、実際の `show()` を通して確かめる結合テスト（画面なし）。
#[cfg(test)]
mod magnifier_flow_tests {
    use super::*;
    use crate::cache::{PageCache, PageContent};

    const SCREEN: egui::Vec2 = egui::vec2(1000.0, 800.0);

    struct Harness {
        ctx: egui::Context,
        viewer: ViewerState,
        cache: PageCache,
        cfg: ViewerConfig,
        keymap: Keymap,
        time: f64,
        /// 新世代（入れ替え先）の番号。None なら世代は 0 のみ。
        prepare: Option<u64>,
        /// 直近のフレームが要求した次回再描画までの猶予（入力が無くても退場を判定させるのに必要）。
        last_repaint_delay: Option<std::time::Duration>,
        /// 直近のフレームで描かれた文字列（画像情報オーバーレイの検証用）。
        texts: Vec<String>,
        /// 描画に使う画面サイズ（ウィンドウ変形の再現用に差し替えられる）。
        screen: egui::Vec2,
    }

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| collect_texts(s, out)),
            _ => {}
        }
    }

    impl Harness {
        fn new() -> Self {
            let mut h = Self::new_unwarmed();
            // ツールパレットは画像の邪魔にならないよう隠しておく。
            h.cfg.tool_palette.visible = false;
            h.warm_up();
            h
        }

        fn warm_up(&mut self) {
            for _ in 0..3 {
                self.frame(vec![], egui::Modifiers::NONE);
            }
        }

        fn new_unwarmed() -> Self {
            let path = PathBuf::from("test.png");
            let mut cache = PageCache::new(256 * 1024 * 1024, 0);
            let img = image::RgbaImage::from_pixel(800, 1200, image::Rgba([200, 200, 200, 255]));
            cache.insert(path.clone(), 0, 0, PageContent::Static(img), &path, 0);
            Self {
                ctx: egui::Context::default(),
                viewer: ViewerState::new_raw(path, [None; 4], None),
                cache,
                cfg: ViewerConfig::default(),
                keymap: Keymap::default(),
                time: 1.0,
                prepare: None,
                last_repaint_delay: None,
                texts: Vec::new(),
                screen: SCREEN,
            }
        }

        /// 虫眼鏡のマスを登録したツールパレットを表示した状態で始める。
        fn with_palette_slot() -> Self {
            let mut h = Self::new_unwarmed();
            h.cfg.tool_palette.visible = true;
            h.cfg.tool_palette.set_top_left_offset(100.0, 100.0);
            h.cfg.tool_palette.slots[0] = crate::tool_palette::PaletteSlotContent::Toggle(crate::tool_palette::ToggleKind::Magnifier);
            h.warm_up();
            h
        }

        fn frame(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) {
            self.time += 0.016;
            self.run(events, modifiers);
        }

        /// 時間だけ進めて（入力なし）1フレーム描く。
        fn idle(&mut self, secs: f64) {
            self.time += secs;
            self.run(vec![], egui::Modifiers::NONE);
        }

        fn run(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.screen));
            raw.time = Some(self.time);
            raw.max_texture_side = Some(8192);
            raw.modifiers = modifiers;
            raw.events = events;
            let Self { ctx, viewer, cache, cfg, keymap, prepare, .. } = self;
            let preparing = *prepare;
            let output = ctx.run_ui(raw, |ui| {
                viewer.show(ui, cache, 0, preparing, cfg, keymap, false, false);
            });
            self.last_repaint_delay = output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|v| v.repaint_delay);
            self.texts.clear();
            for clipped in &output.shapes {
                collect_texts(&clipped.shape, &mut self.texts);
            }
        }

        /// 描かれた文字列のうち、寸法（`w*h (ow*oh) ...`）とページ数（`n/m`）のオーバーレイを取り出す。
        fn overlay(&self) -> (Option<&str>, Option<&str>) {
            let res = self.texts.iter().map(String::as_str).find(|t| t.starts_with(|c: char| c.is_ascii_digit()) && t.contains('*'));
            let page = self.texts.iter().map(String::as_str).find(|t| {
                t.split_once('/').is_some_and(|(a, b)| {
                    !a.is_empty() && !b.is_empty()
                        && a.trim_end_matches('A').chars().all(|c| c.is_ascii_digit())
                        && b.chars().all(|c| c.is_ascii_digit())
                })
            });
            (res, page)
        }

        fn wheel(&mut self, up: bool, modifiers: egui::Modifiers) {
            let center = egui::pos2(SCREEN.x / 2.0, SCREEN.y / 2.0);
            let delta = egui::vec2(0.0, if up { 1.0 } else { -1.0 });
            self.frame(
                vec![
                    egui::Event::PointerMoved(center),
                    egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta, phase: egui::TouchPhase::Move, modifiers },
                ],
                modifiers,
            );
        }

        fn state(&self) -> String {
            format!(
                "on={} view={:?} at_fit={}",
                self.cfg.magnifier_on,
                self.viewer.magnifier_view.map(|v| v.scale),
                self.viewer.magnifier_at_fit,
            )
        }
    }

    fn parse_wh(text: &str) -> (u32, u32) {
        let head = text.split_whitespace().next().unwrap();
        let (w, h) = head.split_once('*').unwrap();
        (w.parse().unwrap(), h.parse().unwrap())
    }

    #[test]
    fn overlay_shows_fitted_size_and_plain_page_counter() {
        let h = Harness::new();
        let (res, page) = h.overlay();
        assert_eq!(page, Some("1/1"), "texts={:?}", h.texts);
        let (w, hh) = parse_wh(res.unwrap_or_else(|| panic!("解像度が出ていない: {:?}", h.texts)));
        // 800×1200 の縦長をフィット → 縦横比が保たれ、レターボックスの余白は含まれない。
        assert!((w as f32 / hh as f32 - 800.0 / 1200.0).abs() < 0.01, "{w}x{hh}");
        assert!(w as f32 <= SCREEN.x && hh as f32 <= SCREEN.y);
        assert!(!res.unwrap().contains("(x"), "フィットでは倍率を出さない");
        // オリジナル寸法が未取得なら「(?)」。
        assert!(res.unwrap().ends_with(" (?)"), "{res:?}");
    }

    #[test]
    fn overlay_is_hidden_entirely_when_image_info_is_off() {
        let mut h = Harness::new();
        assert!(h.overlay().0.is_some() && h.overlay().1.is_some(), "既定はON: {:?}", h.texts);
        h.cfg.image_info_visible = false;
        h.frame(vec![], egui::Modifiers::NONE);
        // 寸法もページ数も描かない。
        assert_eq!(h.overlay(), (None, None), "texts={:?}", h.texts);
        // 虫眼鏡中も同様。
        h.wheel(true, egui::Modifiers::SHIFT);
        h.wheel(true, egui::Modifiers::SHIFT);
        assert!(h.viewer.magnifier_view.is_some());
        assert_eq!(h.overlay(), (None, None), "texts={:?}", h.texts);
        // パレットのトグルで戻せる。
        crate::tool_palette::execute_toggle(&mut h.cfg, crate::tool_palette::ToggleKind::ImageInfo);
        h.frame(vec![], egui::Modifiers::NONE);
        assert!(h.overlay().0.is_some() && h.overlay().1.is_some(), "texts={:?}", h.texts);
    }

    #[test]
    fn overlay_marks_animated_page_with_a() {
        let mut h = Harness::new();
        h.cache.record_meta(std::path::Path::new("test.png"), 0, crate::cache::PageMeta { orig: (800, 1200), animated: true });
        h.frame(vec![], egui::Modifiers::NONE);
        assert_eq!(h.overlay().1, Some("1A/1"), "texts={:?}", h.texts);
    }

    #[test]
    fn overlay_actual_size_shows_texture_size_with_original_in_parentheses() {
        let mut h = Harness::new();
        h.cfg.zoom_actual = true;
        h.frame(vec![], egui::Modifiers::NONE);
        assert_eq!(h.overlay().0, Some("800*1200 (?)"), "元寸法が無ければ「?」: {:?}", h.texts);
        h.cache.record_meta(std::path::Path::new("test.png"), 0, crate::cache::PageMeta { orig: (1600, 2400), animated: false });
        h.frame(vec![], egui::Modifiers::NONE);
        assert_eq!(h.overlay().0, Some("800*1200 (1600*2400)"), "texts={:?}", h.texts);
    }

    #[test]
    fn overlay_magnifier_shows_magnified_size_original_size_and_original_based_scale() {
        let mut h = Harness::new();
        // テクスチャ 800×1200 は元画像 1600×2400 の半分に縮小されている。
        h.cache.record_meta(std::path::Path::new("test.png"), 0, crate::cache::PageMeta { orig: (1600, 2400), animated: false });
        h.wheel(true, egui::Modifiers::SHIFT);
        h.wheel(true, egui::Modifiers::SHIFT);
        let scale = h.viewer.magnifier_view.expect("虫眼鏡が有効").scale;
        let text = h.overlay().0.unwrap_or_else(|| panic!("解像度が出ていない: {:?}", h.texts)).to_string();
        // 表示寸法は「基準の高さ(テクスチャ高さ1200) × 倍率」。オリジナルは括弧内で固定。
        let want_h = (1200.0 * scale).round() as u32;
        assert_eq!(parse_wh(&text).1, want_h, "{text}");
        assert!(text.contains(" (1600*2400) (x"), "{text}");
        let shown: f32 = text.split("(x").nth(1).unwrap().trim_end_matches(')').parse().unwrap();
        assert!((shown - scale * 0.5).abs() < 0.006, "shown={shown} scale={scale}");
    }

    fn view_scale(h: &Harness) -> f32 {
        h.viewer.magnifier_view.expect("虫眼鏡ビューがない").scale
    }

    /// Shift+ホイールで入場して拡大し、縮小の下限（フィットの25%）まで縮小する。
    /// 下限に着いても、待っても退場しない。フィット倍率を返す。
    fn shift_wheel_in_then_shrink_to_min(h: &mut Harness) -> f32 {
        h.wheel(true, egui::Modifiers::SHIFT);
        assert!(h.cfg.magnifier_on, "入場していない: {}", h.state());
        h.wheel(true, egui::Modifiers::SHIFT);
        assert!(h.viewer.magnifier_view.is_some_and(|v| !h.viewer.magnifier_at_fit && v.scale > 0.0), "拡大していない: {}", h.state());
        // 2ノッチ拡大しているので、フィット倍率は 1.25^2 で割り戻せる。
        let fit = view_scale(h) / 1.5625;
        for _ in 0..14 {
            h.wheel(false, egui::Modifiers::SHIFT);
        }
        assert!((view_scale(h) / fit - 0.25).abs() < 1e-3, "縮小の下限に着いていない: {}", h.state());
        h.idle(0.5);
        h.idle(3.0);
        assert!(h.cfg.magnifier_on, "下限で待つと退場してしまう: {}", h.state());
        fit
    }

    /// ハーネスで実際に中央パネルへ渡る viewport（画面からタイトル帯・余白を引いた矩形）。
    /// パレットは viewport 基準の寄せ先で置かれるので、テストの座標計算もこれを使う。
    fn real_viewport(screen: egui::Vec2) -> egui::Rect {
        egui::Rect::from_min_max(egui::pos2(8.0, 30.0), egui::pos2(screen.x - 8.0, screen.y - 8.0))
    }

    /// バーのモード終了ボタンを、実際のクリック操作（ホバー→押下→離す）で押す。
    fn click_exit_button(h: &mut Harness) {
        let viewport = real_viewport(h.screen);
        let center = h
            .cfg
            .magnifier
            .bar
            .resolve(viewport, true)
            .exit_button
            .expect("終了ボタンの領域がない")
            .center();
        let button = |pressed| egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        h.frame(vec![egui::Event::PointerMoved(center)], egui::Modifiers::NONE);
        h.frame(vec![button(true)], egui::Modifiers::NONE);
        h.frame(vec![button(false)], egui::Modifiers::NONE);
        h.frame(vec![], egui::Modifiers::NONE);
    }

    #[test]
    fn shift_wheel_entry_stays_until_the_exit_button_is_pressed() {
        let mut h = Harness::new();
        shift_wheel_in_then_shrink_to_min(&mut h);
        click_exit_button(&mut h);
        assert!(!h.cfg.magnifier_on, "終了ボタンで退場しない: {}", h.state());
        assert!(h.viewer.magnifier_view.is_none(), "退場後も倍率が残っている: {}", h.state());
        // 退場後は、また Shift+ホイールで入場できる。
        h.wheel(true, egui::Modifiers::SHIFT);
        assert!(h.cfg.magnifier_on, "退場後に再入場できない: {}", h.state());
    }

    #[test]
    fn wheel_down_stops_at_fit_then_continues_below_it_down_to_a_quarter() {
        let mut h = Harness::new();
        h.wheel(true, egui::Modifiers::SHIFT);
        h.wheel(true, egui::Modifiers::SHIFT);
        let fit = view_scale(&h) / 1.5625;
        // 縮小でフィットをまたぐ動きは、フィットぴったりで一度止まる。
        h.wheel(false, egui::Modifiers::SHIFT);
        h.wheel(false, egui::Modifiers::SHIFT);
        assert!(h.viewer.magnifier_at_fit, "フィットで止まらない: {}", h.state());
        assert!((view_scale(&h) - fit).abs() < 1e-5);
        // そこからさらに縮小できる（フィット未満。窓追従は外れる）。
        h.wheel(false, egui::Modifiers::SHIFT);
        assert!((view_scale(&h) / fit - 0.8).abs() < 1e-4, "{}", h.state());
        assert!(!h.viewer.magnifier_at_fit);
        for _ in 0..14 {
            h.wheel(false, egui::Modifiers::SHIFT);
        }
        assert!((view_scale(&h) / fit - 0.25).abs() < 1e-3, "下限で止まらない: {}", h.state());
        // 縮小側から拡大で戻ると、またフィットぴったりで止まる。
        for _ in 0..12 {
            h.wheel(true, egui::Modifiers::SHIFT);
            if h.viewer.magnifier_at_fit {
                break;
            }
        }
        assert!(h.viewer.magnifier_at_fit, "拡大で戻ってもフィットで止まらない: {}", h.state());
        assert!((view_scale(&h) - fit).abs() < 1e-5);
    }

    #[test]
    fn wheel_down_alone_enters_the_mode_and_shrinks() {
        let mut h = Harness::new();
        assert!(!h.cfg.magnifier_on);
        h.wheel(false, egui::Modifiers::SHIFT);
        assert!(h.cfg.magnifier_on, "縮小方向のホイールで入場しない: {}", h.state());
        assert!(!h.viewer.magnifier_at_fit, "入場時の縮小ぶんが効いていない: {}", h.state());
        // 1ノッチ戻すとフィットぴったり。
        h.wheel(true, egui::Modifiers::SHIFT);
        assert!(h.viewer.magnifier_at_fit, "{}", h.state());
    }

    #[test]
    fn window_resize_follows_at_fit_but_keeps_the_scale_below_it() {
        let mut h = Harness::new();
        h.wheel(true, egui::Modifiers::SHIFT);
        h.wheel(false, egui::Modifiers::SHIFT);
        assert!(h.viewer.magnifier_at_fit, "{}", h.state());
        let fit_before = view_scale(&h);
        h.screen = egui::vec2(600.0, 400.0);
        h.warm_up();
        // フィット表示のままなら、窓サイズにフィット倍率で追従する。
        assert!(h.viewer.magnifier_at_fit, "{}", h.state());
        assert!(view_scale(&h) < fit_before, "窓が小さくなったのに倍率が追従しない: {}", h.state());
        h.screen = SCREEN;
        h.warm_up();
        assert!(h.viewer.magnifier_at_fit, "{}", h.state());
        assert!((view_scale(&h) - fit_before).abs() < 1e-5, "窓を戻してもフィットに戻らない: {}", h.state());
        // フィット未満に縮めた状態は、窓が変わっても倍率を保つ（範囲内なら）。
        // （Harness のホイールは元の画面中央を指すので、画面を戻してから操作する。）
        h.wheel(false, egui::Modifiers::SHIFT);
        let below = view_scale(&h);
        assert!(!h.viewer.magnifier_at_fit);
        h.screen = egui::vec2(800.0, 500.0);
        h.warm_up();
        assert!((view_scale(&h) - below).abs() < 1e-5, "縮小中に窓を変えたら倍率が動いた: {}", h.state());
        assert!(!h.viewer.magnifier_at_fit, "{}", h.state());
    }

    #[test]
    fn exit_button_works_at_any_zoom_not_only_at_minimum() {
        let mut h = Harness::new();
        h.wheel(true, egui::Modifiers::SHIFT);
        h.wheel(true, egui::Modifiers::SHIFT);
        assert!(!h.viewer.magnifier_at_fit, "拡大していない: {}", h.state());
        click_exit_button(&mut h);
        assert!(!h.cfg.magnifier_on, "拡大中に終了ボタンで退場しない: {}", h.state());
    }

    #[test]
    fn exit_button_works_with_the_tool_palette_visible() {
        let mut h = Harness::new();
        h.cfg.tool_palette.visible = true;
        h.frame(vec![], egui::Modifiers::NONE);
        shift_wheel_in_then_shrink_to_min(&mut h);
        click_exit_button(&mut h);
        assert!(!h.cfg.magnifier_on, "パレット表示中に退場しない: {}", h.state());
    }

    #[test]
    fn exit_button_works_after_the_texture_is_swapped_to_a_larger_one() {
        let mut h = Harness::new();
        h.wheel(true, egui::Modifiers::SHIFT);
        h.wheel(true, egui::Modifiers::SHIFT);
        // 原寸デコードへの入れ替え（新世代・より大きい解像度）が、拡大中に届く。
        let path = PathBuf::from("test.png");
        let big = image::RgbaImage::from_pixel(1600, 2400, image::Rgba([200, 200, 200, 255]));
        h.cache.insert(path.clone(), 0, 1, PageContent::Static(big), &path, 0);
        h.prepare = Some(1);
        for _ in 0..3 {
            h.frame(vec![], egui::Modifiers::NONE);
        }
        assert!(h.cfg.magnifier_on, "入れ替えで入場が解除された: {}", h.state());
        click_exit_button(&mut h);
        assert!(!h.cfg.magnifier_on, "テクスチャ入れ替え後に退場しない: {}", h.state());
    }

    /// パレットの虫眼鏡マスを、実際のクリック操作（押下→離す）で切り替える。
    fn click_palette_magnifier_slot(h: &mut Harness) {
        let viewport = real_viewport(SCREEN);
        let palette = h.viewer.tool_palette_rect(viewport).expect("パレットが表示されていない");
        let slot = h.viewer.tool_palette.slot_size_px();
        let center = palette.min
            + egui::vec2(
                ViewerState::TOOL_PALETTE_PAD + ViewerState::TOOL_PALETTE_ROW_BTN_W + ViewerState::TOOL_PALETTE_ROW_BTN_GAP,
                ViewerState::TOOL_PALETTE_HEADER_H + ViewerState::TOOL_PALETTE_PAD,
            )
            + egui::vec2(slot / 2.0, slot / 2.0);
        let button = |pressed| egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        h.frame(vec![egui::Event::PointerMoved(center)], egui::Modifiers::NONE);
        h.frame(vec![button(true)], egui::Modifiers::NONE);
        h.frame(vec![button(false)], egui::Modifiers::NONE);
        h.frame(vec![], egui::Modifiers::NONE);
    }

    #[test]
    fn real_palette_clicks_toggle_the_mode_and_the_exit_button_ends_it() {
        let mut h = Harness::with_palette_slot();
        assert!(!h.cfg.magnifier_on);
        click_palette_magnifier_slot(&mut h);
        assert!(h.cfg.magnifier_on, "パレットのクリックでONにならない: {}", h.state());
        click_palette_magnifier_slot(&mut h);
        assert!(!h.cfg.magnifier_on, "パレットのクリックでOFFにならない: {}", h.state());
        // パレットで入場した場合も、終了ボタンで抜けられる。
        click_palette_magnifier_slot(&mut h);
        assert!(h.cfg.magnifier_on);
        click_exit_button(&mut h);
        assert!(!h.cfg.magnifier_on, "パレット入場後に終了ボタンで退場しない: {}", h.state());
    }

    // ── コマモード：状態と基準倍率（フェーズ2） ────────────────────────────────
    fn toggle_koma(h: &mut Harness) {
        crate::tool_palette::execute_toggle(&mut h.cfg, crate::tool_palette::ToggleKind::KomaMode);
        h.frame(vec![], egui::Modifiers::NONE);
    }

    #[test]
    fn koma_mode_toggle_enters_the_magnifier_and_captures_fit_as_the_base() {
        let mut h = Harness::new();
        assert!(!h.cfg.magnifier_on);
        toggle_koma(&mut h);
        assert!(h.cfg.koma_on && h.cfg.magnifier_on, "コマモードと同時に虫眼鏡に入る: {}", h.state());
        // 保存値がない入場は、フィット表示の倍率が基準。縦長ページは高さで決まるので、高さフィット相対は1.0。
        let rel = h.cfg.magnifier.koma_height_rel().expect("基準倍率が取り込まれていない");
        assert!((rel - 1.0).abs() < 1e-3, "rel={rel}");
    }

    #[test]
    fn koma_mode_captures_the_current_scale_when_toggled_while_magnified() {
        let mut h = Harness::new();
        // ホイールでの入場は最初の1ノッチも拡大に使われるので、フィット倍率は入場だけして読む。
        h.cfg.magnifier_on = true;
        h.frame(vec![], egui::Modifiers::NONE);
        let fit = h.viewer.magnifier_view.expect("虫眼鏡に入っていない").scale;
        h.wheel(true, egui::Modifiers::NONE);
        h.wheel(true, egui::Modifiers::NONE);
        let zoomed = h.viewer.magnifier_view.unwrap().scale;
        assert!(zoomed > fit * 1.2, "拡大していない: {}", h.state());
        // 前回の基準倍率が残っていても、拡大表示中に押した場合は、いまの倍率が優先される。
        h.cfg.magnifier.set_koma_height_rel(3.0);
        toggle_koma(&mut h);
        let rel = h.cfg.magnifier.koma_height_rel().unwrap();
        assert!((rel - zoomed / fit).abs() < 1e-3, "rel={rel} zoomed/fit={}", zoomed / fit);
        // 倍率そのものは動かさない。
        assert!((h.viewer.magnifier_view.unwrap().scale - zoomed).abs() < 1e-4);
    }

    #[test]
    fn koma_mode_applies_the_saved_base_when_entering_from_normal_view() {
        let mut h = Harness::new();
        h.cfg.magnifier.set_koma_height_rel(2.0);
        toggle_koma(&mut h);
        h.frame(vec![], egui::Modifiers::NONE);
        let view = h.viewer.magnifier_view.expect("虫眼鏡に入っていない");
        // 縦長ページのフィット倍率の2倍で始まる。保存値は上書きされない。
        let fit = crate::magnifier::fit_scale(egui::vec2(SCREEN.x, SCREEN.y), egui::vec2(800.0, 1200.0));
        assert!(view.scale > fit * 1.9 && view.scale < fit * 2.1, "scale={} fit={fit}", view.scale);
        assert_eq!(h.cfg.magnifier.koma_height_rel(), Some(2.0));
        // 先頭コマ（左綴じ・単ページ＝左上）から始まる。
        assert!(view.offset.x.abs() < 1.0 && view.offset.y.abs() < 1.0, "offset={:?}", view.offset);
    }

    #[test]
    fn koma_mode_turns_off_whenever_the_magnifier_is_off() {
        let mut h = Harness::new();
        toggle_koma(&mut h);
        assert!(h.cfg.koma_on);
        // 拡大表示だけをOFFにすると、コマモードも連動してOFF。
        h.cfg.magnifier_on = false;
        h.frame(vec![], egui::Modifiers::NONE);
        assert!(!h.cfg.koma_on, "虫眼鏡OFFでもコマモードが残った");
        // 再入場しても、勝手にコマモードには戻らない。
        h.cfg.magnifier_on = true;
        h.frame(vec![], egui::Modifiers::NONE);
        assert!(!h.cfg.koma_on);
    }

    #[test]
    fn koma_mode_turned_off_alone_keeps_the_magnifier_and_recaptures_on_the_next_on() {
        let mut h = Harness::new();
        toggle_koma(&mut h);
        toggle_koma(&mut h); // OFF
        assert!(!h.cfg.koma_on && h.cfg.magnifier_on, "{}", h.state());
        h.wheel(true, egui::Modifiers::SHIFT);
        h.wheel(true, egui::Modifiers::SHIFT);
        let zoomed = h.viewer.magnifier_view.unwrap().scale;
        toggle_koma(&mut h); // 再ON: いまの倍率を取り込み直す
        let rel = h.cfg.magnifier.koma_height_rel().unwrap();
        assert!(rel > 1.2, "再ONで基準が更新されない: rel={rel} zoomed={zoomed}");
    }

    // ── コマモード：コマ送りとページ跨ぎ（フェーズ3） ──────────────────────────
    impl Harness {
        /// `count` ページの書庫（各ページ `w`×`h_px`）。ツールパレットは隠す。
        fn with_pages(count: usize, w: u32, h_px: u32) -> Self {
            Self::with_sized_pages(&vec![(w, h_px); count])
        }

        /// ページごとに寸法（幅, 高さ）を指定した書庫。ツールパレットは隠す。
        fn with_sized_pages(sizes: &[(u32, u32)]) -> Self {
            let mut h = Self::new_unwarmed();
            let path = PathBuf::from("book.zip");
            h.viewer = ViewerState::new_raw(path.clone(), [None; 4], None);
            h.viewer.is_raw_file = false;
            h.viewer.entries.clear();
            h.cache = PageCache::new(256 * 1024 * 1024, 0);
            for (i, &(w, h_px)) in sizes.iter().enumerate() {
                h.viewer.entries.push(ViewerEntry {
                    entry_name: format!("{i}.png"),
                    display_name: format!("{i}.png"),
                    date_key: 0,
                    original_index: i,
                    stored_index: i,
                });
                let img = image::RgbaImage::from_pixel(w, h_px, image::Rgba([180, 180, 180, 255]));
                h.cache.insert(path.clone(), i, 0, PageContent::Static(img), &path, 0);
            }
            h.cfg.tool_palette.visible = false;
            h.warm_up();
            h
        }

        /// 基準倍率（高さフィット相対）を決めてコマモードに入る。
        fn start_koma(&mut self, base_rel: f32) {
            self.cfg.magnifier.set_koma_height_rel(base_rel);
            toggle_koma(self);
            for _ in 0..3 {
                self.frame(vec![], egui::Modifiers::NONE);
            }
        }

        fn koma_grid(&self) -> crate::koma::KomaGrid {
            let (img, vp) = self.viewer.koma_geom.expect("虫眼鏡の幾何がない");
            let view = self.viewer.magnifier_view.expect("虫眼鏡ビューがない");
            crate::koma::KomaGrid::new(img * view.scale, vp, self.viewer.koma_read_dir())
        }

        fn offset(&self) -> egui::Vec2 {
            self.viewer.magnifier_view.expect("虫眼鏡ビューがない").offset
        }
    }

    fn press(h: &mut Harness, key: egui::Key) {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        h.frame(vec![event(true)], egui::Modifiers::NONE);
        h.frame(vec![event(false)], egui::Modifiers::NONE);
        settle_koma_tween(h);
    }

    /// コマ移動のアニメーションが終わるまで時間を進める。
    fn settle_koma_tween(h: &mut Harness) {
        for _ in 0..3 {
            h.frame(vec![], egui::Modifiers::NONE);
        }
        h.idle(0.3);
        h.frame(vec![], egui::Modifiers::NONE);
        assert!(h.viewer.koma_tween.is_none(), "アニメーションが終わらない");
    }

    fn key_event(key: egui::Key, pressed: bool) -> egui::Event {
        egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    fn assert_offset_at(h: &Harness, expected: egui::Vec2, what: &str) {
        let got = h.offset();
        assert!((got - expected).abs().max_elem() < 1.5, "{what}: offset={got:?} expected={expected:?}");
    }

    /// 現在ページの全コマを、Spaceで順に辿る（先頭から最終まで）。
    fn walk_frames_with_space(h: &mut Harness) {
        let grid = h.koma_grid();
        assert!(grid.len() >= 3, "テスト前提: 複数コマ（{}）", grid.len());
        assert_offset_at(h, grid.first(), "先頭コマ");
        for i in 1..grid.len() {
            press(h, egui::Key::Space);
            assert_offset_at(h, grid.position(i), &format!("{i}コマ目"));
        }
    }

    #[test]
    fn koma_space_walks_frames_then_turns_the_page_to_its_first_frame() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.start_koma(2.5);
        assert_eq!(h.viewer.spread_lo(), 0);
        let scale = h.viewer.magnifier_view.unwrap().scale;
        walk_frames_with_space(&mut h);
        assert_eq!(h.viewer.spread_lo(), 0, "最終コマまではページは変わらない");
        // 最終コマでの「次」は通常のページ送り。新ページの先頭コマから始まり、フレームの大きさは同じ。
        press(&mut h, egui::Key::Space);
        assert_eq!(h.viewer.spread_lo(), 1, "最終コマでページが進まない: {}", h.state());
        assert_offset_at(&h, h.koma_grid().first(), "次ページの先頭コマ");
        assert!((h.viewer.magnifier_view.unwrap().scale - scale).abs() < 1e-4);
        assert!(h.cfg.koma_on, "ページを跨いでもコマモードは続く");
    }

    #[test]
    fn koma_up_from_the_first_frame_goes_to_the_previous_pages_last_frame() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.start_koma(2.5);
        walk_frames_with_space(&mut h);
        press(&mut h, egui::Key::Space); // 1ページ目の先頭コマ
        assert_eq!(h.viewer.spread_lo(), 1);
        press(&mut h, egui::Key::ArrowUp);
        assert_eq!(h.viewer.spread_lo(), 0, "先頭コマでの戻るでページが戻らない: {}", h.state());
        assert_offset_at(&h, h.koma_grid().last(), "前ページの最終コマ");
        // そこから更に戻ると、1つ前のコマ。
        let grid = h.koma_grid();
        press(&mut h, egui::Key::ArrowUp);
        assert_eq!(h.viewer.spread_lo(), 0);
        assert_offset_at(&h, grid.position(grid.len() - 2), "最終の1つ前のコマ");
    }

    #[test]
    fn koma_stops_at_the_last_frame_of_the_last_page_and_the_first_of_the_first_page() {
        let mut h = Harness::with_pages(2, 800, 1200);
        h.start_koma(2.5);
        // 先頭ページの先頭コマから戻っても何も起きない。
        let first = h.koma_grid().first();
        press(&mut h, egui::Key::ArrowUp);
        assert_eq!(h.viewer.spread_lo(), 0);
        assert_offset_at(&h, first, "先頭ページの先頭コマ");
        // 最終ページの最終コマから進んでも、そのまま。
        walk_frames_with_space(&mut h);
        press(&mut h, egui::Key::Space);
        assert_eq!(h.viewer.spread_lo(), 1);
        walk_frames_with_space(&mut h);
        let last = h.koma_grid().last();
        press(&mut h, egui::Key::Space);
        assert_eq!(h.viewer.spread_lo(), 1, "最終ページの最終コマで先へ進んだ");
        assert_offset_at(&h, last, "最終コマのまま");
    }

    #[test]
    fn page_keys_still_turn_pages_when_the_koma_mode_is_off() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.cfg.magnifier_on = true;
        h.frame(vec![], egui::Modifiers::NONE);
        assert!(!h.cfg.koma_on);
        press(&mut h, egui::Key::Space);
        assert_eq!(h.viewer.spread_lo(), 1, "コマモードOFFではSpaceは従来のページ送り");
        press(&mut h, egui::Key::ArrowUp);
        assert_eq!(h.viewer.spread_lo(), 0);
    }

    #[test]
    fn koma_wheel_zoom_updates_the_base_and_page_turns_keep_that_frame() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.start_koma(2.0);
        h.wheel(true, egui::Modifiers::NONE);
        h.frame(vec![], egui::Modifiers::NONE);
        let base = h.cfg.magnifier.koma_height_rel().unwrap();
        assert!((base - 2.0 * 1.25).abs() < 0.05, "ホイール拡大で基準が更新されない: {base}");
        // 拡縮後のフレームの大きさが、次ページでも保たれる。
        let scale = h.viewer.magnifier_view.unwrap().scale;
        let last = h.koma_grid().len() - 1;
        for _ in 0..last {
            press(&mut h, egui::Key::Space);
        }
        press(&mut h, egui::Key::Space);
        assert_eq!(h.viewer.spread_lo(), 1);
        assert!((h.viewer.magnifier_view.unwrap().scale - scale).abs() < 1e-4);
    }

    #[test]
    fn koma_chips_step_only_while_the_koma_mode_is_on() {
        let mut h = Harness::with_pages(3, 800, 1200);
        // マス内容はビューアー側のキャッシュが持つ（cfg は初回同期のみ）。
        h.cfg.tool_palette.visible = true;
        h.viewer.tool_palette.visible = true;
        h.viewer.tool_palette.set_top_left_offset(100.0, 100.0);
        h.viewer.tool_palette.slots[0] = crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::KomaNext);
        h.frame(vec![], egui::Modifiers::NONE);
        // コマモードOFF（拡大表示中でも、通常表示でも）: 何も起きない。
        click_palette_magnifier_slot(&mut h);
        assert_eq!(h.viewer.spread_lo(), 0, "コマモードOFFでチップがページを動かした");
        h.cfg.magnifier_on = true;
        h.frame(vec![], egui::Modifiers::NONE);
        let before = h.offset();
        click_palette_magnifier_slot(&mut h);
        assert_eq!(h.viewer.spread_lo(), 0);
        assert_offset_at(&h, before, "コマモードOFFでチップがスクロールさせた");
        // コマモードON: 次のコマへ。拡大表示中にONにすると現在倍率が基準になるので、一度抜けて入り直す。
        h.cfg.magnifier_on = false;
        h.frame(vec![], egui::Modifiers::NONE);
        h.start_koma(2.5);
        let grid = h.koma_grid();
        assert!(grid.len() >= 2);
        click_palette_magnifier_slot(&mut h);
        settle_koma_tween(&mut h);
        assert_offset_at(&h, grid.position(1), "チップでコマ送りされない");
    }

    #[test]
    fn koma_step_slides_gradually_and_lands_exactly_on_the_next_frame() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.start_koma(2.5);
        let grid = h.koma_grid();
        let (from, to) = (grid.first(), grid.position(1));
        h.frame(vec![key_event(egui::Key::Space, true)], egui::Modifiers::NONE);
        h.frame(vec![key_event(egui::Key::Space, false)], egui::Modifiers::NONE);
        // 進行中: 出発点からの移動距離が単調に増え、目標に届く前は途中の位置にいる。
        let total = (to - from).length();
        assert!(total > 10.0, "テスト前提: 十分な移動距離 {from:?}->{to:?}");
        let mut moved = Vec::new();
        for _ in 0..8 {
            h.frame(vec![], egui::Modifiers::NONE);
            moved.push((h.offset() - from).length());
        }
        assert!(moved.windows(2).all(|w| w[1] >= w[0] - 0.01), "戻っている: {moved:?}");
        assert!(moved.iter().any(|&d| d > 1.0 && d < total - 1.0), "途中の位置がない: {moved:?} total={total}");
        // 初速は遅く、後半のほうが1フレームあたりの移動が大きい。
        let steps: Vec<f32> = moved.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(steps[0] < steps[3], "加速していない: {steps:?}");
        settle_koma_tween(&mut h);
        assert_offset_at(&h, to, "着地");
    }

    #[test]
    fn koma_input_during_the_slide_is_ignored_until_it_finishes() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.start_koma(2.5);
        let grid = h.koma_grid();
        assert!(grid.len() >= 3);
        // 連打: 進行中の2回目・3回目は捨てられる（キューされない）。
        for _ in 0..3 {
            h.frame(vec![key_event(egui::Key::Space, true)], egui::Modifiers::NONE);
            h.frame(vec![key_event(egui::Key::Space, false)], egui::Modifiers::NONE);
        }
        settle_koma_tween(&mut h);
        assert_offset_at(&h, grid.position(1), "連打は最初の1回だけ");
        assert_eq!(h.viewer.spread_lo(), 0);
        // 完了後は、また受け付ける。
        press(&mut h, egui::Key::Space);
        assert_offset_at(&h, grid.position(2), "完了後のコマ送り");
    }

    #[test]
    fn koma_manual_zoom_is_ignored_during_the_slide_but_works_afterwards() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.start_koma(2.5);
        let scale = h.viewer.magnifier_view.unwrap().scale;
        h.frame(vec![key_event(egui::Key::Space, true)], egui::Modifiers::NONE);
        h.frame(vec![key_event(egui::Key::Space, false)], egui::Modifiers::NONE);
        h.frame(vec![], egui::Modifiers::NONE);
        assert!(h.viewer.koma_tween.is_some(), "アニメーションが始まっていない");
        h.wheel(true, egui::Modifiers::NONE);
        assert!((h.viewer.magnifier_view.unwrap().scale - scale).abs() < 1e-5, "アニメ中にホイール拡縮が効いた");
        settle_koma_tween(&mut h);
        h.wheel(true, egui::Modifiers::NONE);
        assert!(h.viewer.magnifier_view.unwrap().scale > scale * 1.1, "完了後は拡縮できる");
    }

    #[test]
    fn koma_mode_keeps_the_frame_ratio_when_the_window_height_changes() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.start_koma(2.0);
        let (img, vp0) = h.viewer.koma_geom.unwrap();
        let s0 = h.viewer.magnifier_view.unwrap().scale;
        h.screen = egui::vec2(SCREEN.x, SCREEN.y * 0.6);
        for _ in 0..3 {
            h.frame(vec![], egui::Modifiers::NONE);
        }
        let (_, vp1) = h.viewer.koma_geom.unwrap();
        let s1 = h.viewer.magnifier_view.unwrap().scale;
        assert!(vp1.y < vp0.y - 50.0, "窓の高さが変わっていない: {vp0:?} -> {vp1:?}");
        assert!(s1 < s0, "窓が縮んだのに倍率が保たれた: {s0} -> {s1}");
        let rel0 = crate::koma::height_rel_from_scale(s0, img.y, vp0.y);
        let rel1 = crate::koma::height_rel_from_scale(s1, img.y, vp1.y);
        assert!((rel0 - rel1).abs() < 1e-3, "高さ相対が変わった: {rel0} -> {rel1}");
        // 基準倍率（保存値）は窓の変化では動かない。
        assert_eq!(h.cfg.magnifier.koma_height_rel(), Some(2.0));
        // 変形後も、コマ送りはその窓寸法の格子で正しく進む。
        let grid = h.koma_grid();
        assert!(grid.len() >= 2);
        let first = grid.first();
        assert_offset_at(&h, first, "変形後も先頭コマ付近にいる");
        press(&mut h, egui::Key::Space);
        assert_offset_at(&h, grid.position(1), "変形後のコマ送り");
    }

    // ── 幅フィット／高さフィット ─────────────────────────────────────────────
    fn set_fit(h: &mut Harness, mode: crate::magnifier::FitMode) {
        h.cfg.fit_mode = mode;
        h.cfg.magnifier_on = true;
        for _ in 0..3 {
            h.frame(vec![], egui::Modifiers::NONE);
        }
    }

    #[test]
    fn fit_width_scales_the_page_to_the_window_width_and_starts_at_the_top() {
        let mut h = Harness::with_pages(3, 800, 1200);
        set_fit(&mut h, crate::magnifier::FitMode::Width);
        let (img, vp) = h.viewer.koma_geom.unwrap();
        let view = h.viewer.magnifier_view.unwrap();
        assert!((view.scale - vp.x / img.x).abs() < 1e-3, "幅に合っていない: {} vs {}", view.scale, vp.x / img.x);
        assert!(view.offset.y.abs() < 1e-3, "上端から始まっていない: {:?}", view.offset);
        assert!(h.viewer.magnifier_at_fit);
    }

    #[test]
    fn fit_height_scales_the_page_to_the_window_height() {
        let mut h = Harness::with_pages(3, 1200, 800);
        set_fit(&mut h, crate::magnifier::FitMode::Height);
        let (img, vp) = h.viewer.koma_geom.unwrap();
        let view = h.viewer.magnifier_view.unwrap();
        assert!((view.scale - vp.y / img.y).abs() < 1e-3, "高さに合っていない: {} vs {}", view.scale, vp.y / img.y);
    }

    #[test]
    fn fit_mode_switch_while_magnified_returns_to_the_new_fit() {
        let mut h = Harness::with_pages(3, 800, 1200);
        set_fit(&mut h, crate::magnifier::FitMode::Width);
        // 拡大してフィットから外す。
        let v = h.viewer.magnifier_view.unwrap();
        h.viewer.magnifier_view = Some(crate::magnifier::MagnifierView { scale: v.scale * 1.5, offset: v.offset });
        h.viewer.magnifier_at_fit = false;
        h.frame(vec![], egui::Modifiers::NONE);
        set_fit(&mut h, crate::magnifier::FitMode::Height);
        let (img, vp) = h.viewer.koma_geom.unwrap();
        let view = h.viewer.magnifier_view.unwrap();
        assert!((view.scale - vp.y / img.y).abs() < 1e-3, "新しい基準のフィットに戻らない: {}", view.scale);
    }

    #[test]
    fn fit_width_follows_the_window_width_and_survives_page_turns() {
        let mut h = Harness::with_pages(3, 800, 1200);
        set_fit(&mut h, crate::magnifier::FitMode::Width);
        h.screen = egui::vec2(SCREEN.x * 0.6, SCREEN.y);
        for _ in 0..3 {
            h.frame(vec![], egui::Modifiers::NONE);
        }
        let (img, vp) = h.viewer.koma_geom.unwrap();
        let view = h.viewer.magnifier_view.unwrap();
        assert!((view.scale - vp.x / img.x).abs() < 1e-3, "窓幅の変化に追従しない: {}", view.scale);
        press(&mut h, egui::Key::Space);
        for _ in 0..3 {
            h.frame(vec![], egui::Modifiers::NONE);
        }
        assert_eq!(h.cfg.fit_mode, crate::magnifier::FitMode::Width, "ページ送りでモードが外れた");
        let (img, vp) = h.viewer.koma_geom.unwrap();
        let view = h.viewer.magnifier_view.unwrap();
        assert!((view.scale - vp.x / img.x).abs() < 1e-3, "次ページが幅に合っていない: {}", view.scale);
    }

    fn wheel_n(h: &mut Harness, up: bool, modifiers: egui::Modifiers, n: usize) {
        for _ in 0..n {
            h.wheel(up, modifiers);
        }
        for _ in 0..4 {
            h.frame(vec![], egui::Modifiers::NONE);
        }
    }

    #[test]
    fn wheel_scrolls_the_overflow_axis_in_fit_width_when_scroll_mode_is_on() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.cfg.wheel_scroll = true;
        set_fit(&mut h, crate::magnifier::FitMode::Width);
        let s0 = h.viewer.magnifier_view.unwrap().scale;
        let page0 = h.viewer.spread_lo();
        wheel_n(&mut h, false, egui::Modifiers::NONE, 2);
        let view = h.viewer.magnifier_view.unwrap();
        assert!(view.offset.y > 1.0, "下回しで縦に進まない: {:?}", view.offset);
        assert!((view.scale - s0).abs() < 1e-6, "スクロールのはずが拡縮された: {} -> {}", s0, view.scale);
        assert_eq!(h.viewer.spread_lo(), page0, "スクロールでページが送られた");
        // 上回しで戻る（上端で止まり、負にはならない）。
        wheel_n(&mut h, true, egui::Modifiers::NONE, 10);
        assert!(h.viewer.magnifier_view.unwrap().offset.y.abs() < 1e-3, "上端で止まらない");
        assert_eq!(h.viewer.spread_lo(), page0);
    }

    #[test]
    fn wheel_zooms_when_scroll_mode_is_off_even_in_fit_width() {
        let mut h = Harness::with_pages(3, 800, 1200);
        set_fit(&mut h, crate::magnifier::FitMode::Width);
        let s0 = h.viewer.magnifier_view.unwrap().scale;
        wheel_n(&mut h, true, egui::Modifiers::NONE, 1);
        assert!(h.viewer.magnifier_view.unwrap().scale > s0, "既定は拡縮のまま: {}", h.state());
    }

    #[test]
    fn shift_wheel_still_zooms_in_scroll_mode() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.cfg.wheel_scroll = true;
        set_fit(&mut h, crate::magnifier::FitMode::Width);
        let s0 = h.viewer.magnifier_view.unwrap().scale;
        wheel_n(&mut h, true, egui::Modifiers::SHIFT, 1);
        assert!(h.viewer.magnifier_view.unwrap().scale > s0, "Shift+ホイールで拡縮できない: {}", h.state());
    }

    #[test]
    fn scroll_mode_is_ignored_outside_fit_and_in_koma_mode() {
        let mut cfg = ViewerConfig::default();
        cfg.wheel_scroll = true;
        assert!(!ViewerState::wheel_scroll_effective(&cfg), "全体フィットでは無効");
        cfg.fit_mode = crate::magnifier::FitMode::Height;
        assert!(ViewerState::wheel_scroll_effective(&cfg));
        cfg.koma_on = true;
        assert!(!ViewerState::wheel_scroll_effective(&cfg), "コマモード中は無効");
    }

    #[test]
    fn scroll_mode_flag_survives_an_archive_change() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.cfg.wheel_scroll = true;
        set_fit(&mut h, crate::magnifier::FitMode::Width);
        h.viewer.archive_path = PathBuf::from("other.png");
        h.frame(vec![], egui::Modifiers::NONE);
        assert_eq!(h.cfg.fit_mode, crate::magnifier::FitMode::Contain);
        assert!(h.cfg.wheel_scroll, "ホイールの好みは書庫切替で消さない");
    }

    #[test]
    fn exit_button_style_magnifier_off_returns_the_fit_mode_to_contain() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.cfg.set_fit_mode(crate::magnifier::FitMode::Width);
        h.frame(vec![], egui::Modifiers::NONE);
        assert!(h.cfg.magnifier_on);
        // 終了ボタン・トグルと同じ: 虫眼鏡だけが切れる。
        h.cfg.magnifier_on = false;
        h.frame(vec![], egui::Modifiers::NONE);
        assert_eq!(h.cfg.fit_mode, crate::magnifier::FitMode::Contain, "虫眼鏡が切れたのにフィットが残った");
        assert!(!h.cfg.fit_entered_magnifier);
    }

    #[test]
    fn cycling_back_to_contain_turns_the_magnifier_off_and_restores_double_click() {
        let mut h = Harness::with_pages(3, 800, 1200);
        for _ in 0..3 {
            h.cfg.set_fit_mode(h.cfg.fit_mode.next());
            h.frame(vec![], egui::Modifiers::NONE);
        }
        assert_eq!(h.cfg.fit_mode, crate::magnifier::FitMode::Contain);
        assert!(!h.cfg.magnifier_on, "一周しても虫眼鏡が残る: {}", h.state());
        assert!(h.viewer.magnifier_view.is_none());
    }

    #[test]
    fn archive_change_also_restores_the_magnifier_the_fit_mode_turned_on() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.cfg.set_fit_mode(crate::magnifier::FitMode::Width);
        h.frame(vec![], egui::Modifiers::NONE);
        h.viewer.archive_path = PathBuf::from("other.png");
        h.frame(vec![], egui::Modifiers::NONE);
        h.frame(vec![], egui::Modifiers::NONE);
        assert_eq!(h.cfg.fit_mode, crate::magnifier::FitMode::Contain);
        assert!(!h.cfg.magnifier_on, "書庫切替後も虫眼鏡が残る");
    }

    #[test]
    fn fit_mode_resets_to_contain_when_the_archive_changes() {
        let mut h = Harness::with_pages(3, 800, 1200);
        set_fit(&mut h, crate::magnifier::FitMode::Width);
        h.viewer.archive_path = PathBuf::from("other.png");
        h.frame(vec![], egui::Modifiers::NONE);
        assert_eq!(h.cfg.fit_mode, crate::magnifier::FitMode::Contain);
    }

    #[test]
    fn fit_mode_is_ignored_while_the_koma_mode_is_on() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.cfg.fit_mode = crate::magnifier::FitMode::Width;
        h.start_koma(1.0);
        assert_eq!(h.viewer.magnifier_fit_mode, crate::magnifier::FitMode::Contain);
    }

    #[test]
    fn koma_right_binding_starts_at_the_right_edge_and_reads_right_to_left() {
        let mut h = Harness::with_pages(6, 800, 1200);
        h.viewer.set_page_mode(PageMode::SpreadRight, &mut h.cfg);
        h.frame(vec![], egui::Modifiers::NONE);
        h.start_koma(2.0);
        assert_eq!(h.viewer.koma_read_dir(), crate::koma::ReadDir::RightToLeft);
        let grid = h.koma_grid();
        assert!(grid.len() >= 4, "テスト前提: 横にも複数コマ（{}）", grid.len());
        let first = grid.first();
        assert!(first.x > 1.0, "右綴じの先頭コマが右端にない: {first:?}");
        assert_offset_at(&h, first, "右綴じの先頭コマ");
        // 次は同じ行の左隣（xが小さくなる）。
        press(&mut h, egui::Key::Space);
        let second = h.offset();
        assert!(second.x < first.x - 1.0 && (second.y - first.y).abs() < 1.5, "左へ進んでいない: {first:?} -> {second:?}");
        // 最後まで辿ると、見開きが1組（2ページ）進み、新ページも右端の先頭コマから始まる。
        let lo_before = h.viewer.spread_lo();
        for _ in 2..grid.len() {
            press(&mut h, egui::Key::Space);
        }
        assert_eq!(h.viewer.spread_lo(), lo_before, "最終コマまではページは変わらない");
        press(&mut h, egui::Key::Space);
        assert_eq!(h.viewer.spread_lo(), lo_before + 2, "最終コマで見開きが進まない: {}", h.state());
        assert!(h.cfg.koma_on);
        assert_offset_at(&h, h.koma_grid().first(), "次の見開きの先頭コマ（右端）");
    }

    #[test]
    fn koma_prev_chip_goes_back_across_the_page_boundary() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.cfg.tool_palette.visible = true;
        h.viewer.tool_palette.visible = true;
        h.viewer.tool_palette.set_top_left_offset(100.0, 100.0);
        h.viewer.tool_palette.slots[0] = crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::KomaPrev);
        h.frame(vec![], egui::Modifiers::NONE);
        h.start_koma(2.5);
        walk_frames_with_space(&mut h);
        press(&mut h, egui::Key::Space); // 1ページ目の先頭コマ
        assert_eq!(h.viewer.spread_lo(), 1);
        click_palette_magnifier_slot(&mut h);
        settle_koma_tween(&mut h);
        assert_eq!(h.viewer.spread_lo(), 0, "コマ戻しチップでページが戻らない: {}", h.state());
        assert_offset_at(&h, h.koma_grid().last(), "前ページの最終コマ");
    }

    // ── コマモード：超過分の自動縮小（フェーズ3） ──────────────────────────────
    /// 窓（ビューポート）の寸法を、いったんコマモードに入って読み取る（読み取り後は虫眼鏡ごと抜ける）。
    fn learn_viewport(h: &mut Harness) -> egui::Vec2 {
        h.start_koma(1.0);
        let (_, vp) = h.viewer.koma_geom.expect("虫眼鏡の幾何がない");
        h.cfg.magnifier_on = false;
        h.frame(vec![], egui::Modifiers::NONE);
        h.frame(vec![], egui::Modifiers::NONE);
        assert!(!h.cfg.koma_on && h.viewer.magnifier_view.is_none());
        vp
    }

    #[test]
    fn koma_auto_shrink_fits_a_small_y_overflow_only_when_enabled() {
        // OFF（既定）: 高さが5%超過すると、縦に2コマ。
        let mut h = Harness::with_pages(2, 800, 1200);
        h.start_koma(1.05);
        assert_eq!(h.koma_grid().len(), 2, "前提: 縮小なしでは縦2コマ");
        // ON（しきい値10%）: 縮小して高さがちょうど収まり、1コマになる。
        let mut h = Harness::with_pages(2, 800, 1200);
        h.cfg.magnifier.set_koma_shrink_y(true);
        h.cfg.magnifier.set_koma_shrink_y_pct(10);
        h.start_koma(1.05);
        let (img, vp) = h.viewer.koma_geom.unwrap();
        assert_eq!(h.koma_grid().len(), 1, "縮小されていない: scale={}", view_scale(&h));
        assert!((view_scale(&h) - vp.y / img.y).abs() < 1e-4, "高さがちょうど収まる倍率ではない");
        // 基準倍率（保存値）は書き換えない。
        assert_eq!(h.cfg.magnifier.koma_height_rel(), Some(1.05));
    }

    #[test]
    fn koma_auto_shrink_also_trims_the_small_last_step_of_a_multi_frame_page() {
        // 細長いページ（横は収まる）を高さ2.16フレームで開く。最終コマの新規は16%。
        let mut h = Harness::with_pages(2, 400, 1200);
        h.start_koma(2.16);
        assert_eq!(h.koma_grid().len(), 3, "前提: 縮小なしでは縦3コマ");
        let (_, vp) = h.viewer.koma_geom.unwrap();
        let grid = h.koma_grid();
        let last_step = (grid.last().y - grid.position(1).y) / vp.y;
        assert!((last_step - 0.16).abs() < 0.01, "前提: 最終コマの新規は16%前後: {last_step}");
        // Y 16%: 高さがちょうど2フレーム分になり、縦2コマ。基準倍率は不変。
        let mut h = Harness::with_pages(2, 400, 1200);
        h.cfg.magnifier.set_koma_shrink_y(true);
        h.cfg.magnifier.set_koma_shrink_y_pct(16);
        h.start_koma(2.16);
        let (img, vp) = h.viewer.koma_geom.unwrap();
        assert_eq!(h.koma_grid().len(), 2, "縮小されていない: scale={}", view_scale(&h));
        assert!((view_scale(&h) * img.y - 2.0 * vp.y).abs() < 1.0, "高さがちょうど2フレーム分ではない");
        assert_eq!(h.cfg.magnifier.koma_height_rel(), Some(2.16));
        // 最終コマは、先頭からフレームぴったり1つぶん進んだ位置（重なりなし＝新規100%）。
        let grid = h.koma_grid();
        assert!((grid.last().y - grid.first().y - vp.y).abs() < 1.0, "縮小後の最終コマ: {:?}", grid.last());
        press(&mut h, egui::Key::Space);
        assert_offset_at(&h, grid.last(), "縮小後の最終コマへ移る");
    }

    #[test]
    fn koma_auto_shrink_respects_the_threshold_and_the_axis_switch() {
        // 12%超過: しきい値10%は対象外、12%は対象。
        let mut h = Harness::with_pages(2, 800, 1200);
        h.cfg.magnifier.set_koma_shrink_y(true);
        h.cfg.magnifier.set_koma_shrink_y_pct(10);
        h.start_koma(1.12);
        assert_eq!(h.koma_grid().len(), 2, "しきい値を超える超過は縮小しない");
        let mut h = Harness::with_pages(2, 800, 1200);
        h.cfg.magnifier.set_koma_shrink_y(true);
        h.cfg.magnifier.set_koma_shrink_y_pct(12);
        h.start_koma(1.12);
        assert_eq!(h.koma_grid().len(), 1, "しきい値ちょうどは縮小する");
        // チェックOFFなら、しきい値が大きくても縮小しない（Yのチェックだけ入れても、Xは対象外）。
        let mut h = Harness::with_pages(2, 800, 1200);
        h.cfg.magnifier.set_koma_shrink_x(true);
        h.cfg.magnifier.set_koma_shrink_y_pct(30);
        h.start_koma(1.12);
        assert_eq!(h.koma_grid().len(), 2, "Yのチェックが無いのにYが縮小された");
    }

    #[test]
    fn koma_auto_shrink_fits_a_small_x_overflow() {
        // 縦長ページ800×1200。基準倍率を、幅がちょうど5%超過するように決める（窓の寸法は事前に読み取る）。
        let mut probe = Harness::with_pages(2, 800, 1200);
        let vp = learn_viewport(&mut probe);
        let rel = 1.05 * (1200.0 / 800.0) * (vp.x / vp.y);
        // OFF: 横に2コマ（2コマ目は右へ動く）。
        let mut h = Harness::with_pages(2, 800, 1200);
        h.start_koma(rel);
        assert!(h.koma_grid().position(1).x > 1.0, "前提: 縮小なしでは横2コマ");
        // ON: 横は1コマに収まり、2コマ目は下へ動く。
        let mut h = Harness::with_pages(2, 800, 1200);
        h.cfg.magnifier.set_koma_shrink_x(true);
        h.cfg.magnifier.set_koma_shrink_x_pct(10);
        h.start_koma(rel);
        let grid = h.koma_grid();
        assert!(grid.position(1).x.abs() < 1.0 && grid.position(1).y > 1.0, "横が1コマに収まっていない");
        // 縦横比は保たれる（縮小は一様）。基準倍率は不変。
        assert!((view_scale(&h) - rel * vp.y / 1200.0 / 1.05).abs() < 1e-3);
        assert_eq!(h.cfg.magnifier.koma_height_rel(), Some(rel));
    }

    #[test]
    fn koma_auto_shrink_is_assessed_again_for_every_page() {
        // 0ページ目は幅が5%超過（縮小対象）、1ページ目は1.5倍の幅（フレームの1.575倍＝端数57%で対象外）。
        let mut probe = Harness::with_pages(2, 800, 1200);
        let vp = learn_viewport(&mut probe);
        let rel = 1.05 * (1200.0 / 800.0) * (vp.x / vp.y);
        let base_scale = rel * vp.y / 1200.0;
        let mut h = Harness::with_sized_pages(&[(800, 1200), (1200, 1200)]);
        h.cfg.magnifier.set_koma_shrink_x(true);
        h.cfg.magnifier.set_koma_shrink_x_pct(10);
        h.start_koma(rel);
        assert!((view_scale(&h) - base_scale / 1.05).abs() < 1e-3, "0ページ目が縮小されていない");
        // 最後のコマまで進んで、1ページ目へ。端数がしきい値を超えるので、基準倍率のまま。
        for _ in 0..20 {
            if h.viewer.spread_lo() == 1 {
                break;
            }
            press(&mut h, egui::Key::Space);
        }
        assert_eq!(h.viewer.spread_lo(), 1);
        assert!((view_scale(&h) - base_scale).abs() < 1e-3, "1ページ目は縮小しない: {}", view_scale(&h));
        // 戻ると、0ページ目はもう一度縮小される。
        for _ in 0..20 {
            if h.viewer.spread_lo() == 0 {
                break;
            }
            press(&mut h, egui::Key::ArrowUp);
        }
        assert_eq!(h.viewer.spread_lo(), 0);
        assert!((view_scale(&h) - base_scale / 1.05).abs() < 1e-3, "戻った0ページ目が縮小されていない");
    }

    #[test]
    fn koma_auto_shrink_respects_a_zoom_the_user_already_chose() {
        let mut h = Harness::with_pages(2, 800, 1200);
        h.cfg.magnifier.set_koma_shrink_y(true);
        h.cfg.magnifier.set_koma_shrink_y_pct(30);
        // 拡大表示中に1ノッチ拡大（高さ25%超過＝しきい値内）してからコマモードに入る。
        h.cfg.magnifier_on = true;
        h.frame(vec![], egui::Modifiers::NONE);
        h.wheel(true, egui::Modifiers::NONE);
        let zoomed = view_scale(&h);
        toggle_koma(&mut h);
        assert!(h.cfg.koma_on);
        assert!((view_scale(&h) - zoomed).abs() < 1e-5, "ユーザーが選んだ倍率が縮小された");
    }

    #[test]
    fn koma_auto_shrink_is_not_reapplied_after_the_user_zooms() {
        let mut h = Harness::with_pages(2, 800, 1200);
        h.cfg.magnifier.set_koma_shrink_y(true);
        h.cfg.magnifier.set_koma_shrink_y_pct(10);
        h.start_koma(1.05);
        let shrunk = view_scale(&h);
        h.wheel(true, egui::Modifiers::NONE);
        h.frame(vec![], egui::Modifiers::NONE);
        assert!(view_scale(&h) > shrunk * 1.2, "拡縮が縮小に打ち消された: {} -> {}", shrunk, view_scale(&h));
        // 拡縮後の倍率が、新しい基準倍率になる。
        let base = h.cfg.magnifier.koma_height_rel().unwrap();
        assert!(base > 1.2, "基準倍率が更新されていない: {base}");
    }

    // ── コマモード：窓寸法・拡縮での再査定 ────────────────────────────────────
    fn y_shrink_cfg(pct: u32) -> crate::magnifier::MagnifierConfig {
        let mut m = crate::magnifier::MagnifierConfig::default();
        m.set_koma_shrink_y(true);
        m.set_koma_shrink_y_pct(pct);
        m
    }

    #[test]
    fn koma_assessed_scale_shrinks_unless_a_zoom_in_would_be_cancelled() {
        let (img, vp, range) = (egui::vec2(400.0, 1200.0), egui::vec2(1000.0, 1000.0), (0.01, 10.0));
        let frames = |f: f32| f * vp.y / img.y; // 高さがフレームの f 倍になる倍率
        let cfg = y_shrink_cfg(16);
        // 査定のみ（ページを開く・窓の変形）: 端数10% → 高さ1.00フレームへ縮む。
        assert!((koma_assessed_scale(&cfg, frames(1.10), None, img, vp, range) - frames(1.0)).abs() < 1e-5);
        // 縮小方向の操作（直前の倍率のほうが大きい）: 縮小する。
        assert!((koma_assessed_scale(&cfg, frames(1.10), Some(frames(1.375)), img, vp, range) - frames(1.0)).abs() < 1e-5);
        // 拡大方向で、縮小すると操作前（1.00）以下に戻る: 縮小しない（拡大を通す）。
        assert_eq!(koma_assessed_scale(&cfg, frames(1.10), Some(frames(1.0)), img, vp, range), frames(1.10));
        // 拡大方向でも、整数フレームをまたいで縮小後が操作前より大きいなら、縮小する（2.10 → 2.00）。
        assert!((koma_assessed_scale(&cfg, frames(2.10), Some(frames(1.68)), img, vp, range) - frames(2.0)).abs() < 1e-5);
        // しきい値外・対象軸なし・範囲による丸め。
        assert_eq!(koma_assessed_scale(&cfg, frames(1.30), None, img, vp, range), frames(1.30));
        let off = crate::magnifier::MagnifierConfig::default();
        assert_eq!(koma_assessed_scale(&off, frames(1.10), None, img, vp, range), frames(1.10));
        let low = (frames(1.05), 10.0);
        assert_eq!(koma_assessed_scale(&cfg, frames(1.10), None, img, vp, low), frames(1.05), "縮小後は範囲の下限へ丸める");
    }

    #[test]
    fn koma_window_width_change_reassesses_the_auto_shrink() {
        // 幅が5%超過で開く（X縮小16%）。窓を5%狭めると端数10.5%→再び縮小してX=1.0フレーム、コマ数は2のまま。
        let mut probe = Harness::with_pages(2, 800, 1200);
        let vp = learn_viewport(&mut probe);
        let rel = 1.05 * (1200.0 / 800.0) * (vp.x / vp.y);
        let mut h = Harness::with_pages(2, 800, 1200);
        h.cfg.magnifier.set_koma_shrink_x(true);
        h.cfg.magnifier.set_koma_shrink_x_pct(16);
        h.start_koma(rel);
        let x_frames = |h: &Harness| {
            let (img, vp) = h.viewer.koma_geom.unwrap();
            img.x * view_scale(h) / vp.x
        };
        assert!((x_frames(&h) - 1.0).abs() < 0.01, "前提: 開いた直後はXが縮小されて1.0: {}", x_frames(&h));
        let rows = h.koma_grid().len();
        h.screen = egui::vec2(SCREEN.x * 0.95, SCREEN.y);
        for _ in 0..3 {
            h.frame(vec![], egui::Modifiers::NONE);
        }
        assert!((x_frames(&h) - 1.0).abs() < 0.01, "窓を狭めた後にXが再縮小されていない: {}", x_frames(&h));
        assert_eq!(h.koma_grid().len(), rows, "窓を狭めるとコマ数が増えた");
        // 窓を元より広げると、縮小しすぎた状態は解け、基準倍率のままになる（Xは1.0未満）。
        h.screen = egui::vec2(SCREEN.x * 1.2, SCREEN.y);
        for _ in 0..3 {
            h.frame(vec![], egui::Modifiers::NONE);
        }
        let (img, vp2) = h.viewer.koma_geom.unwrap();
        let base = crate::koma::scale_from_height_rel(h.cfg.magnifier.koma_height_rel().unwrap(), img.y, vp2.y);
        assert!((view_scale(&h) - base).abs() < 1e-3, "広げた後は基準倍率に戻る: {} vs {}", view_scale(&h), base);
        assert!(x_frames(&h) < 0.95);
    }

    #[test]
    fn koma_window_height_change_keeps_the_whole_frame_count() {
        // 高さがちょうど2フレームになるよう縮小された状態で、窓の高さを変えても、縦2コマのまま。
        let mut h = Harness::with_pages(2, 400, 1200);
        h.cfg.magnifier.set_koma_shrink_y(true);
        h.cfg.magnifier.set_koma_shrink_y_pct(16);
        h.start_koma(2.10);
        assert_eq!(h.koma_grid().len(), 2);
        for factor in [0.7f32, 0.85, 1.0] {
            h.screen = egui::vec2(SCREEN.x, SCREEN.y * factor);
            for _ in 0..3 {
                h.frame(vec![], egui::Modifiers::NONE);
            }
            assert_eq!(h.koma_grid().len(), 2, "窓の高さ x{factor} でコマ数が変わった");
            let (img, vp) = h.viewer.koma_geom.unwrap();
            assert!((view_scale(&h) * img.y - 2.0 * vp.y).abs() < 1.0, "x{factor}: 高さが2フレーム分でない");
        }
    }

    #[test]
    fn koma_wheel_zoom_out_snaps_to_whole_frames_and_keeps_the_raw_base() {
        let mut h = Harness::with_pages(2, 400, 1200);
        h.cfg.magnifier.set_koma_shrink_y(true);
        h.cfg.magnifier.set_koma_shrink_y_pct(16);
        h.start_koma(1.375);
        // 1ノッチ縮小（÷1.25）で高さ1.10フレーム → 端数10%なので、1.00フレームへ縮む。
        h.wheel(false, egui::Modifiers::NONE);
        h.frame(vec![], egui::Modifiers::NONE);
        let (img, vp) = h.viewer.koma_geom.unwrap();
        assert!((view_scale(&h) * img.y - vp.y).abs() < 1.0, "縮小操作で整数フレームへ寄っていない: {}", view_scale(&h) * img.y / vp.y);
        assert_eq!(h.koma_grid().len(), 1);
        // 基準倍率は縮小前の選んだ倍率（1.10）のまま。
        let base = h.cfg.magnifier.koma_height_rel().unwrap();
        assert!((base - 1.10).abs() < 0.01, "基準は縮小前の値: {base}");
    }

    #[test]
    fn koma_wheel_zoom_in_is_not_cancelled_by_the_shrink() {
        // しきい値30%: フィット（1.00フレーム）から1ノッチ拡大すると1.25フレーム（端数25%）。縮小で戻すと詰まるので、通す。
        let mut h = Harness::with_pages(2, 400, 1200);
        h.cfg.magnifier.set_koma_shrink_y(true);
        h.cfg.magnifier.set_koma_shrink_y_pct(30);
        h.start_koma(1.0);
        let before = view_scale(&h);
        h.wheel(true, egui::Modifiers::NONE);
        h.frame(vec![], egui::Modifiers::NONE);
        assert!((view_scale(&h) / before - 1.25).abs() < 0.01, "拡大が打ち消された: {before} -> {}", view_scale(&h));
        // さらに拡大しても進む。
        let mid = view_scale(&h);
        h.wheel(true, egui::Modifiers::NONE);
        h.frame(vec![], egui::Modifiers::NONE);
        assert!(view_scale(&h) > mid * 1.2, "2ノッチ目が進まない");
    }

    #[test]
    fn koma_wheel_zoom_in_across_a_whole_frame_snaps_and_page_turns_follow_the_raw_base() {
        let mut h = Harness::with_pages(2, 400, 1200);
        h.cfg.magnifier.set_koma_shrink_y(true);
        h.cfg.magnifier.set_koma_shrink_y_pct(16);
        h.start_koma(1.68);
        // 1ノッチ拡大（×1.25）で高さ2.10フレーム → 2.00フレームへ縮む（操作前の1.68より大きいので有効）。
        h.wheel(true, egui::Modifiers::NONE);
        h.frame(vec![], egui::Modifiers::NONE);
        let (img, vp) = h.viewer.koma_geom.unwrap();
        assert!((view_scale(&h) * img.y - 2.0 * vp.y).abs() < 1.0, "整数フレームへ寄っていない: {}", view_scale(&h) * img.y / vp.y);
        let base = h.cfg.magnifier.koma_height_rel().unwrap();
        assert!((base - 2.10).abs() < 0.01, "基準は縮小前の値: {base}");
        // 次のページも、縮小前の基準（2.10）から決めて、同じ2.00フレームに収まる。
        let snapped = view_scale(&h);
        for _ in 0..6 {
            if h.viewer.spread_lo() == 1 {
                break;
            }
            press(&mut h, egui::Key::Space);
        }
        assert_eq!(h.viewer.spread_lo(), 1);
        assert!((view_scale(&h) - snapped).abs() < 1e-4, "次ページの倍率が違う: {} vs {snapped}", view_scale(&h));
    }

    #[test]
    fn koma_slide_is_dropped_when_the_mode_is_turned_off() {
        let mut h = Harness::with_pages(3, 800, 1200);
        h.start_koma(2.5);
        h.frame(vec![key_event(egui::Key::Space, true)], egui::Modifiers::NONE);
        h.frame(vec![key_event(egui::Key::Space, false)], egui::Modifiers::NONE);
        h.frame(vec![], egui::Modifiers::NONE);
        assert!(h.viewer.koma_tween.is_some());
        h.cfg.koma_on = false;
        h.frame(vec![], egui::Modifiers::NONE);
        assert!(h.viewer.koma_tween.is_none(), "コマモードOFFでアニメが残った");
    }

    // ── ツールパレットのドラッグ：クランプ中の座標蓄積 ─────────────────────────
    fn palette_rect(h: &Harness) -> egui::Rect {
        let viewport = real_viewport(h.screen);
        h.viewer.tool_palette_rect(viewport).expect("パレットが表示されていない")
    }

    /// ヘッダーのドラッグ領域（ロック〜サイズ〜✕の間）の中央。
    fn palette_drag_handle(h: &Harness) -> egui::Pos2 {
        let r = palette_rect(h);
        let mid_w = if h.viewer.tool_palette_header_compact() {
            ViewerState::TOOL_PALETTE_BTN_W
        } else {
            ViewerState::TOOL_PALETTE_WIDE_BTN_W
        };
        let min_x = r.min.x + ViewerState::TOOL_PALETTE_BTN_W * 2.0 + mid_w * 2.0;
        let max_x = r.max.x - ViewerState::TOOL_PALETTE_BTN_W;
        egui::pos2((min_x + max_x) / 2.0, r.min.y + ViewerState::TOOL_PALETTE_HEADER_H / 2.0)
    }

    /// ヘッダーを掴んで (0, dy) だけポインタを動かして離す（10px刻み）。
    fn drag_palette_header_by(h: &mut Harness, dy: f32) {
        let start = palette_drag_handle(h);
        let button = |pressed| egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        h.frame(vec![egui::Event::PointerMoved(start)], egui::Modifiers::NONE);
        h.frame(vec![button(true)], egui::Modifiers::NONE);
        let steps = (dy.abs() / 10.0).ceil() as i32;
        for i in 1..=steps {
            let y = start.y + dy.signum() * (10.0 * i as f32).min(dy.abs());
            h.frame(vec![egui::Event::PointerMoved(egui::pos2(start.x, y))], egui::Modifiers::NONE);
        }
        h.frame(vec![button(false)], egui::Modifiers::NONE);
        h.frame(vec![], egui::Modifiers::NONE);
    }

    #[test]
    fn palette_drag_right_after_window_shrink_follows_immediately() {
        let mut h = Harness::with_palette_slot();
        // 大きな画面の下端に置いた状態（生値が縮小後の範囲を大きく超える）。
        h.viewer.tool_palette.set_top_left_offset(100.0, 700.0);
        h.frame(vec![], egui::Modifiers::NONE);
        h.screen = egui::vec2(1000.0, 300.0);
        h.warm_up();
        let clamped_y = palette_rect(&h).min.y;
        assert!(clamped_y < 300.0, "縮小後にパレットが範囲外: {clamped_y}");

        drag_palette_header_by(&mut h, -100.0);
        let after_y = palette_rect(&h).min.y;
        assert!(
            after_y <= clamped_y - 50.0,
            "クランプ中の生値が蓄積され、上へ100pxドラッグしても追従しない: {clamped_y} -> {after_y} (offset={:?})",
            h.viewer.tool_palette.offset
        );
    }

    #[test]
    fn palette_drag_pressed_against_edge_does_not_accumulate() {
        let mut h = Harness::with_palette_slot();
        let bottom_y = {
            h.viewer.tool_palette.set_top_left_offset(100.0, 10_000.0);
            h.warm_up();
            palette_rect(&h).min.y
        };
        // 下端に押し付けたままさらに下へドラッグし続ける（表示は動かない）。
        drag_palette_header_by(&mut h, 300.0);
        drag_palette_header_by(&mut h, 300.0);
        assert_eq!(palette_rect(&h).min.y, bottom_y);
        // 逆方向へ動かせば、蓄積分を消費せず即座に追従するはず。
        drag_palette_header_by(&mut h, -100.0);
        let after_y = palette_rect(&h).min.y;
        assert!(
            after_y <= bottom_y - 50.0,
            "端に押し付けた分が蓄積され、逆方向へ動かしても追従しない: {bottom_y} -> {after_y} (offset={:?})",
            h.viewer.tool_palette.offset
        );
    }

    /// 案Aの性質：ドラッグしなければ、ウィンドウを元の大きさに戻すとパレットも元の位置へ戻る。
    #[test]
    fn palette_returns_to_original_position_when_window_restored_without_drag() {
        let mut h = Harness::with_palette_slot();
        h.viewer.tool_palette.set_top_left_offset(100.0, 600.0);
        h.warm_up();
        let original = palette_rect(&h).min;
        h.screen = egui::vec2(1000.0, 300.0);
        h.warm_up();
        assert_ne!(palette_rect(&h).min, original);
        h.screen = SCREEN;
        h.warm_up();
        assert_eq!(palette_rect(&h).min, original);
    }

    /// 自動ハイドのメニューバーが出てツールボックスの上端と重なったら、バーの下へ押し下げる。
    #[test]
    fn palette_is_pushed_below_overlay_menubar_only_when_overlapping() {
        let mut h = Harness::with_palette_slot();
        let viewport = real_viewport(h.screen);
        // バーが出ていなければ何もしない。
        h.viewer.tool_palette.set_top_left_offset(100.0, 4.0);
        h.viewer.menubar_overlay_h = 0.0;
        h.viewer.push_palette_below_overlay_menubar(viewport);
        assert_eq!(h.viewer.tool_palette.offset, (100.0, 4.0));
        // バーが出て重なっていれば、バー高＋余白の位置まで下げる（offsetが更新される）。
        h.viewer.menubar_overlay_h = 30.0;
        h.viewer.push_palette_below_overlay_menubar(viewport);
        assert_eq!(h.viewer.tool_palette_rect(viewport).unwrap().min.y, viewport.min.y + 30.0 + MENUBAR_KEEP_MARGIN);
        assert_eq!(h.viewer.tool_palette.offset.1, 30.0 + MENUBAR_KEEP_MARGIN);
        // 重なっていない位置は動かさない。
        h.viewer.tool_palette.set_top_left_offset(100.0, 200.0);
        h.viewer.push_palette_below_overlay_menubar(viewport);
        assert_eq!(h.viewer.tool_palette.offset, (100.0, 200.0));
    }

    /// 右下に置いたパレットは、窓を拡大しても右下の隅に追従する（左上の絶対座標のままだと取り残される）。
    #[test]
    fn palette_dragged_to_bottom_right_follows_window_growth() {
        use crate::tool_palette::Align;
        let mut h = Harness::with_palette_slot();
        h.viewer.tool_palette.set_top_left_offset(10_000.0, 10_000.0);
        h.warm_up();
        // ヘッダーを少しだけ掴んで動かし、離して寄せ先を確定させる。
        drag_palette_header_by(&mut h, -10.0);
        assert_eq!(h.viewer.tool_palette.anchor, (Align::End, Align::End), "右下へ寄せ先が決まらない");
        let gap_before = h.screen.y - palette_rect(&h).max.y;
        let right_gap_before = h.screen.x - palette_rect(&h).max.x;

        h.screen = egui::vec2(h.screen.x + 400.0, h.screen.y + 300.0);
        h.warm_up();
        let r = palette_rect(&h);
        assert!((h.screen.y - r.max.y - gap_before).abs() < 0.5, "下端からの距離が窓拡大で変わった");
        assert!((h.screen.x - r.max.x - right_gap_before).abs() < 0.5, "右端からの距離が窓拡大で変わった");
    }

    /// 左上へ置いた場合は従来どおり左上基準のまま（窓拡大で動かない）。
    #[test]
    fn palette_dragged_to_top_left_stays_put_on_window_growth() {
        use crate::tool_palette::Align;
        let mut h = Harness::with_palette_slot();
        h.viewer.tool_palette.set_top_left_offset(20.0, 20.0);
        h.warm_up();
        drag_palette_header_by(&mut h, 10.0);
        assert_eq!(h.viewer.tool_palette.anchor, (Align::Start, Align::Start));
        let before = palette_rect(&h).min;
        h.screen = egui::vec2(h.screen.x + 400.0, h.screen.y + 300.0);
        h.warm_up();
        assert_eq!(palette_rect(&h).min, before);
    }

    /// ツールボックスの割り当てキーを1回押す（押下→離し）。
    fn press_palette_key(h: &mut Harness, key: egui::Key) {
        h.frame(vec![key_event(key, true)], egui::Modifiers::NONE);
        h.frame(vec![key_event(key, false)], egui::Modifiers::NONE);
    }

    #[test]
    fn palette_key_runs_slot_even_while_palette_is_hidden() {
        let mut h = Harness::with_pages(5, 800, 1200);
        assert!(!h.viewer.tool_palette.visible);
        h.viewer.tool_palette.slots[3] = crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::NextPage);
        h.keymap.assign_palette_keyboard("action:next_page", Some(crate::keymap::KeyCombo::plain(egui::Key::N)));
        let before = h.viewer.spread_lo();
        press_palette_key(&mut h, egui::Key::N);
        assert!(h.viewer.spread_lo() > before, "割り当てキーでページが進まない: {}", h.state());
    }

    #[test]
    fn palette_key_does_nothing_when_function_is_not_on_palette() {
        let mut h = Harness::with_pages(5, 800, 1200);
        h.keymap.assign_palette_keyboard("action:next_page", Some(crate::keymap::KeyCombo::plain(egui::Key::N)));
        let before = h.viewer.spread_lo();
        press_palette_key(&mut h, egui::Key::N);
        assert_eq!(h.viewer.spread_lo(), before);
    }

    #[test]
    fn key_assign_dialog_captures_keys_instead_of_the_viewer() {
        let mut h = Harness::with_pages(5, 800, 1200);
        h.viewer.tool_palette.slots[3] = crate::tool_palette::PaletteSlotContent::Action(crate::tool_palette::ActionKind::NextPage);
        h.viewer.tool_palette_key_assign_request = Some(3);
        h.frame(vec![], egui::Modifiers::NONE);
        assert!(h.viewer.tool_palette_key_assign.is_some(), "ダイアログが開かない");
        let before = h.viewer.spread_lo();
        press_palette_key(&mut h, egui::Key::ArrowDown);
        assert_eq!(h.viewer.spread_lo(), before, "ダイアログ表示中にページが送られた");
        let dialog = h.viewer.tool_palette_key_assign.as_ref().expect("ダイアログが閉じた");
        assert_eq!(dialog.combo(), Some(crate::keymap::KeyCombo::plain(egui::Key::ArrowDown)));
        // Esc では閉じず、割り当ても変わらない
        press_palette_key(&mut h, egui::Key::Escape);
        let dialog = h.viewer.tool_palette_key_assign.as_ref().expect("Escで閉じた");
        assert_eq!(dialog.combo(), Some(crate::keymap::KeyCombo::plain(egui::Key::ArrowDown)));
    }

    #[test]
    fn palette_key_opens_dialog_and_shows_hidden_palette() {
        let mut h = Harness::with_pages(5, 800, 1200);
        h.viewer.tool_palette.slots[0] = crate::tool_palette::PaletteSlotContent::Dialog(crate::tool_palette::DialogKind::ImageFilter);
        h.keymap.assign_palette_keyboard("dialog:image_filter", Some(crate::keymap::KeyCombo::plain(egui::Key::G)));
        press_palette_key(&mut h, egui::Key::G);
        assert!(h.viewer.tool_palette.visible);
        assert_eq!(h.viewer.tool_palette_open_dialog, Some(0));
        press_palette_key(&mut h, egui::Key::G);
        assert_eq!(h.viewer.tool_palette_open_dialog, None, "2回目で閉じない");
    }
}

/// GPUテクスチャの保持窓（VRAM予算に応じた絞り込み）を、実際の `show()` で確かめるテスト。
#[cfg(test)]
mod texture_window_flow_tests {
    use super::*;
    use crate::cache::{PageCache, PageContent};

    const SCREEN: egui::Vec2 = egui::vec2(1000.0, 800.0);
    const PAGES: usize = 30;

    struct Harness {
        ctx: egui::Context,
        viewer: ViewerState,
        cache: PageCache,
        cfg: ViewerConfig,
        keymap: Keymap,
        time: f64,
    }

    impl Harness {
        /// `PAGES` ページの書庫。各ページは `page_w`×`page_h` のRGBA。
        fn new(page_w: u32, page_h: u32) -> Self {
            let path = PathBuf::from("book.zip");
            let mut viewer = ViewerState::new_raw(path.clone(), [None; 4], None);
            viewer.is_raw_file = false;
            viewer.entries.clear();
            let mut cache = PageCache::new(512 * 1024 * 1024, 0);
            for i in 0..PAGES {
                viewer.entries.push(ViewerEntry {
                    entry_name: format!("{i}.png"),
                    display_name: format!("{i}.png"),
                    date_key: 0,
                    original_index: i,
                    stored_index: i,
                });
                let img = image::RgbaImage::from_pixel(page_w, page_h, image::Rgba([180, 180, 180, 255]));
                cache.insert(path.clone(), i, 0, PageContent::Static(img), &path, 0);
            }
            let mut cfg = ViewerConfig::default();
            cfg.tool_palette.visible = false;
            Self { ctx: egui::Context::default(), viewer, cache, cfg, keymap: Keymap::default(), time: 1.0 }
        }

        fn frames(&mut self, n: usize) {
            for _ in 0..n {
                self.time += 0.016;
                let mut raw = egui::RawInput::default();
                raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN));
                raw.time = Some(self.time);
                raw.max_texture_side = Some(8192);
                let Self { ctx, viewer, cache, cfg, keymap, .. } = self;
                let _ = ctx.run_ui(raw, |ui| {
                    viewer.show(ui, cache, 0, None, cfg, keymap, false, false);
                });
            }
        }

        fn textured_pages(&self) -> std::collections::BTreeSet<usize> {
            self.viewer.textures.keys().copied().collect()
        }
    }

    #[test]
    fn small_pages_keep_the_full_window() {
        let mut h = Harness::new(100, 150);
        h.frames(40);
        // 先頭では、後ろに余りがないので 0..=10（11枚）。従来と同じ。
        assert_eq!(h.textured_pages(), (0..11).collect());
    }

    #[test]
    fn large_pages_narrow_the_window_to_the_budget() {
        // 1000×1500 RGBA ≒ 5.7MiB。予算64MBなら 64 ÷ 5.72 ≒ 11枚。
        let mut h = Harness::new(1000, 1500);
        h.cfg.texture_window.set_vram_budget_mb(64);
        h.frames(40);
        assert_eq!(h.textured_pages(), (0..11).collect());
    }

    #[test]
    fn window_slides_with_the_page_and_frees_the_old_textures() {
        let mut h = Harness::new(1000, 1500);
        h.cfg.texture_window.set_vram_budget_mb(64);
        h.frames(40);
        // 10ページ目へ移動 → 窓は 後ろ2・前8 の 8..19。外へ出たページのテクスチャは解放される。
        h.viewer.spread_base = 10;
        h.frames(40);
        assert_eq!(h.textured_pages(), (8..19).collect());
        // RAMのデコード結果（PageCache）は残っている。戻れば上げ直せる。
        h.viewer.spread_base = 0;
        h.frames(40);
        assert_eq!(h.textured_pages(), (0..11).collect());
    }

    #[test]
    fn background_uploads_are_limited_per_frame_but_the_visible_page_is_immediate() {
        let mut h = Harness::new(1000, 1500);
        h.cfg.texture_window.set_vram_budget_mb(64);
        h.frames(1);
        // 最初のフレーム: 表示ページ + 背景1枚まで。
        let first = h.textured_pages();
        assert!(first.contains(&0), "表示ページが上がっていない: {first:?}");
        assert!(first.len() <= 2, "1フレームに上げすぎている: {first:?}");
        // 数フレームで窓が埋まる。しかも進行方向の先（次のページ）が先に上がる。
        h.frames(2);
        let after = h.textured_pages();
        assert!(after.contains(&1), "次のページが先に上がっていない: {after:?}");
        h.frames(30);
        assert_eq!(h.textured_pages().len(), 11);
    }

    #[test]
    fn spread_mode_keeps_both_visible_pages_within_the_narrow_window() {
        let mut h = Harness::new(1000, 1500);
        h.cfg.texture_window.set_vram_budget_mb(64);
        h.viewer.page_mode = PageMode::SpreadLeft;
        h.viewer.spread_base = 10;
        h.frames(40);
        let pages = h.textured_pages();
        assert!(pages.contains(&10) && pages.contains(&11), "{pages:?}");
        assert!(pages.len() <= 11, "{pages:?}");
    }
}

/// 読み込みに失敗したページの表示。
#[cfg(test)]
mod failed_page_tests {
    use super::*;
    use crate::cache::{PageCache, PageContent};

    /// 2ページの本を数フレーム描き、「読み込めない」の文の中心X（左→右）を返す。`loaded` は画像が届いているページ。
    fn message_positions(mode: PageMode, loaded: &[usize], failed: &[usize]) -> Vec<f32> {
        let path = PathBuf::from("book.zip");
        let mut cache = PageCache::new(64 << 20, 0);
        for &i in loaded {
            let img = image::RgbaImage::from_pixel(60, 90, image::Rgba([200, 200, 200, 255]));
            cache.insert(path.clone(), i, 0, PageContent::Static(img), &path, 0);
        }
        let entries = (0..2)
            .map(|i| crate::fs::archive::ImageEntry { display_name: format!("{i}.png"), entry_name: format!("{i}.png"), date_key: 0, stored_index: i })
            .collect();
        let mut viewer = ViewerState::from_image_entries(path, entries, [None; 4], None, false);
        viewer.page_mode = mode;
        let (ctx, mut cfg, keymap) = (egui::Context::default(), ViewerConfig::default(), Keymap::default());
        let mut out = Vec::new();
        for n in 0..40 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0))),
                time: Some(1.0 + n as f64 * 0.016),
                max_texture_side: Some(8192),
                ..Default::default()
            };
            viewer.set_failed_pages(failed.to_vec());
            let output = ctx.run_ui(raw, |ui| {
                viewer.show(ui, &mut cache, 0, None, &mut cfg, &keymap, false, false);
            });
            out = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == i18n::t().viewer_page_failed() => Some(t.pos.x + t.galley.size().x / 2.0),
                    _ => None,
                })
                .collect();
        }
        out.sort_by(f32::total_cmp);
        out
    }

    #[test]
    fn message_is_shown_only_on_failed_pages() {
        let near = |got: Vec<f32>, want: &[f32]| {
            assert_eq!(got.len(), want.len(), "{got:?}");
            assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 10.0), "{got:?} {want:?}");
        };
        near(message_positions(PageMode::Single, &[], &[0]), &[500.0]);
        near(message_positions(PageMode::Single, &[], &[]), &[]); // 読み込み中
        near(message_positions(PageMode::Single, &[0], &[0]), &[]); // 以前の画像が出ている
        near(message_positions(PageMode::Single, &[], &[1]), &[]); // 見えていないページ
        // 左開きは1ページ目が左、右開きは1ページ目が右。
        let left = message_positions(PageMode::SpreadLeft, &[1], &[0]);
        assert!(left.len() == 1 && left[0] < 480.0, "{left:?}");
        let right = message_positions(PageMode::SpreadRight, &[1], &[0]);
        assert!(right.len() == 1 && right[0] > 520.0, "{right:?}");
        assert!((left[0] + right[0] - 1000.0).abs() < 2.0, "左右対称の位置: {left:?} {right:?}");
        let both = message_positions(PageMode::SpreadLeft, &[], &[0, 1]);
        assert!(both.len() == 2 && both[0] < 480.0 && both[1] > 520.0, "{both:?}");
    }
}

/// 見開き時の画像情報オーバーレイ（ページ毎の寸法を画面の左→右で並べ、ページ数は先頭ページのみ）。
#[cfg(test)]
mod image_info_spread_tests {
    use super::*;
    use crate::cache::{PageCache, PageContent, PageMeta};

    const SCREEN: egui::Vec2 = egui::vec2(1000.0, 800.0);
    const PAGES: usize = 30;
    /// 偶数ページ・奇数ページで大きさ（縦横比）を変えて、左右の取り違えを検出できるようにする。
    const SIZE_EVEN: (u32, u32) = (600, 900);
    const SIZE_ODD: (u32, u32) = (500, 700);

    struct Harness {
        ctx: egui::Context,
        viewer: ViewerState,
        cache: PageCache,
        cfg: ViewerConfig,
        keymap: Keymap,
        time: f64,
        texts: Vec<String>,
    }

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| collect_texts(s, out)),
            _ => {}
        }
    }

    impl Harness {
        fn new(pages: usize, mode: PageMode) -> Self {
            let path = PathBuf::from("book.zip");
            let mut viewer = ViewerState::new_raw(path.clone(), [None; 4], None);
            viewer.is_raw_file = false;
            viewer.entries.clear();
            viewer.page_mode = mode;
            let mut cache = PageCache::new(512 * 1024 * 1024, 0);
            for i in 0..pages {
                viewer.entries.push(ViewerEntry {
                    entry_name: format!("{i}.png"),
                    display_name: format!("{i}.png"),
                    date_key: 0,
                    original_index: i,
                    stored_index: i,
                });
                let (w, h) = if i % 2 == 0 { SIZE_EVEN } else { SIZE_ODD };
                let img = image::RgbaImage::from_pixel(w, h, image::Rgba([180, 180, 180, 255]));
                cache.insert(path.clone(), i, 0, PageContent::Static(img), &path, 0);
                // 元画像はテクスチャのちょうど2倍。
                cache.record_meta(&path, i, PageMeta { orig: (w * 2, h * 2), animated: false });
            }
            let mut cfg = ViewerConfig::default();
            cfg.tool_palette.visible = false;
            let mut h = Self { ctx: egui::Context::default(), viewer, cache, cfg, keymap: Keymap::default(), time: 1.0, texts: Vec::new() };
            h.frames(5);
            h
        }

        fn run(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) {
            self.time += 0.016;
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN));
            raw.time = Some(self.time);
            raw.max_texture_side = Some(8192);
            raw.modifiers = modifiers;
            raw.events = events;
            let Self { ctx, viewer, cache, cfg, keymap, .. } = self;
            let output = ctx.run_ui(raw, |ui| {
                viewer.show(ui, cache, 0, None, cfg, keymap, false, false);
            });
            self.texts.clear();
            for clipped in &output.shapes {
                collect_texts(&clipped.shape, &mut self.texts);
            }
        }

        fn frames(&mut self, n: usize) {
            for _ in 0..n {
                self.run(vec![], egui::Modifiers::NONE);
            }
        }

        fn shift_wheel_up(&mut self) {
            let center = egui::pos2(SCREEN.x / 2.0, SCREEN.y / 2.0);
            let m = egui::Modifiers::SHIFT;
            self.run(
                vec![
                    egui::Event::PointerMoved(center),
                    egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, 1.0), phase: egui::TouchPhase::Move, modifiers: m },
                ],
                m,
            );
        }

        /// 寸法オーバーレイ（`*` を含む文字列）。
        fn resolution(&self) -> String {
            self.texts.iter().find(|t| t.starts_with(|c: char| c.is_ascii_digit()) && t.contains('*')).cloned().unwrap_or_else(|| panic!("寸法が出ていない: {:?}", self.texts))
        }

        /// ページ数オーバーレイ（`n/m` または `nA/m`）。
        fn page_counter(&self) -> String {
            self.texts
                .iter()
                .find(|t| t.split_once('/').is_some_and(|(a, b)| {
                    !a.is_empty() && a.trim_end_matches('A').chars().all(|c| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_digit()) && !b.is_empty()
                }))
                .cloned()
                .unwrap_or_else(|| panic!("ページ数が出ていない: {:?}", self.texts))
        }
    }

    fn parse_dims(token: &str) -> (u32, u32) {
        let (w, h) = token.trim_matches(|c| c == '(' || c == ')').split_once('*').unwrap();
        (w.parse().unwrap(), h.parse().unwrap())
    }

    /// 各ページの表示寸法（括弧の外）。
    fn dims(text: &str) -> Vec<(u32, u32)> {
        text.split_whitespace().filter(|t| t.contains('*') && !t.starts_with('(')).map(parse_dims).collect()
    }

    /// 各ページのオリジナル寸法（括弧の中）。
    fn origs(text: &str) -> Vec<(u32, u32)> {
        text.split_whitespace().filter(|t| t.contains('*') && t.starts_with('(')).map(parse_dims).collect()
    }

    fn aspect((w, h): (u32, u32)) -> f32 {
        w as f32 / h as f32
    }

    fn assert_aspect(actual: (u32, u32), expected: (u32, u32)) {
        assert!((aspect(actual) - aspect(expected)).abs() < 0.01, "{actual:?} vs {expected:?}");
    }

    #[test]
    fn mode_badge_shows_fit_then_actual_and_hides_for_magnifier() {
        let mut h = Harness::new(PAGES, PageMode::SpreadLeft);
        let fit = i18n::t().image_info_mode_fit();
        let actual = i18n::t().image_info_mode_actual();
        assert!(h.texts.iter().any(|t| t == fit), "追従の印が出ていない: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t == actual), "{:?}", h.texts);
        h.cfg.zoom_actual = true;
        h.frames(3);
        assert!(h.texts.iter().any(|t| t == actual), "原寸の印が出ていない: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t == fit), "{:?}", h.texts);
        // 虫眼鏡中はどちらも出さない。
        h.cfg.zoom_actual = false;
        h.frames(2);
        h.shift_wheel_up();
        h.shift_wheel_up();
        assert!(h.viewer.magnifier_view.is_some(), "虫眼鏡が有効でない: {:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t == fit || t == actual), "{:?}", h.texts);
    }

    #[test]
    fn mode_badge_falls_back_to_fit_while_rotated() {
        // 原寸は回転に未対応で、回転中はフィット表示へ落ちる。印もそれに合わせる。
        let mut h = Harness::new(PAGES, PageMode::Single);
        h.cfg.zoom_actual = true;
        let Harness { viewer, cfg, .. } = &mut h;
        viewer.rotate_cw(cfg);
        h.frames(3);
        assert_eq!(h.viewer.manual_rotation_angle(&h.cfg), 90);
        assert!(h.texts.iter().any(|t| t == i18n::t().image_info_mode_fit()), "{:?}", h.texts);
    }

    #[test]
    fn mode_badge_is_hidden_when_image_info_is_off() {
        let mut h = Harness::new(PAGES, PageMode::SpreadLeft);
        h.cfg.image_info_visible = false;
        h.frames(2);
        assert!(!h.texts.iter().any(|t| t == i18n::t().image_info_mode_fit() || t == i18n::t().image_info_mode_actual()), "{:?}", h.texts);
    }

    #[test]
    fn spread_left_fit_lists_both_pages_left_to_right() {
        let h = Harness::new(PAGES, PageMode::SpreadLeft);
        let d = dims(&h.resolution());
        assert_eq!(d.len(), 2, "{:?}", h.texts);
        // 画面の左が先頭ページ（0 = SIZE_EVEN）、右が次ページ（1 = SIZE_ODD）。
        assert_aspect(d[0], SIZE_EVEN);
        assert_aspect(d[1], SIZE_ODD);
        // オリジナルは画面サイズに依らず固定（テクスチャの2倍）で、表示寸法と同じ左右に並ぶ。
        assert_eq!(origs(&h.resolution()), vec![(1200, 1800), (1000, 1400)]);
        assert_eq!(h.page_counter(), "1/30", "ページ数は先頭ページだけ");
    }

    #[test]
    fn spread_right_keeps_screen_left_right_binding() {
        let h = Harness::new(PAGES, PageMode::SpreadRight);
        let d = dims(&h.resolution());
        assert_eq!(d.len(), 2, "{:?}", h.texts);
        // 右開き: 画面の左が次ページ（1）、右が先頭ページ（0）。寸法の左右も画面に合わせる。
        assert_aspect(d[0], SIZE_ODD);
        assert_aspect(d[1], SIZE_EVEN);
        assert_eq!(origs(&h.resolution()), vec![(1000, 1400), (1200, 1800)]);
        assert_eq!(h.page_counter(), "1/30");
    }

    #[test]
    fn spread_fit_sizes_share_one_height() {
        let h = Harness::new(PAGES, PageMode::SpreadLeft);
        let d = dims(&h.resolution());
        // 見開きは高さを揃えて描かれる。
        assert!((d[0].1 as i64 - d[1].1 as i64).abs() <= 1, "{d:?}");
        assert!((d[0].0 + d[1].0) as f32 <= SCREEN.x + 1.0);
    }

    #[test]
    fn spread_actual_lists_each_page_texture_and_original_size() {
        let mut h = Harness::new(PAGES, PageMode::SpreadLeft);
        h.cfg.zoom_actual = true;
        h.frames(3);
        assert_eq!(h.resolution(), "600*900 (1200*1800) 500*700 (1000*1400)", "{:?}", h.texts);
        assert_eq!(h.page_counter(), "1/30");
    }

    #[test]
    fn spread_omits_the_virtual_side() {
        // 1ページだけの書庫を見開きにすると、次ページ側は仮想ページ。実在する側だけ出す。
        let mut h = Harness::new(1, PageMode::SpreadLeft);
        h.cfg.zoom_actual = true;
        h.frames(3);
        assert_eq!(h.resolution(), "600*900 (1200*1800)", "{:?}", h.texts);
        assert_eq!(h.page_counter(), "1/1");
    }

    #[test]
    fn spread_magnifier_shows_both_sizes_and_one_scale_at_the_end() {
        let mut h = Harness::new(PAGES, PageMode::SpreadLeft);
        h.shift_wheel_up();
        h.shift_wheel_up();
        let text = h.resolution();
        assert!(h.viewer.magnifier_view.is_some(), "虫眼鏡が有効でない: {:?}", h.texts);
        assert_eq!(origs(&text), vec![(1200, 1800), (1000, 1400)], "{text}");
        // 表示寸法は「基準の高さ(900) × 倍率」に、ページ毎の縦横比を掛けたもの。
        let scale = h.viewer.magnifier_view.unwrap().scale;
        let d = dims(&text);
        assert_eq!(d.len(), 2, "{text}");
        let want_h = (900.0 * scale).round() as u32;
        assert_eq!((d[0].1, d[1].1), (want_h, want_h), "{text}");
        assert_aspect(d[0], SIZE_EVEN);
        assert_aspect(d[1], SIZE_ODD);
        assert_eq!(text.matches("(x").count(), 1, "倍率は1つだけ: {text}");
        assert!(text.ends_with(')'), "倍率は末尾: {text}");
        // 元画像はテクスチャの2倍なので、元寸法基準の倍率は、テクスチャ基準の半分。
        let shown: f32 = text.rsplit("(x").next().unwrap().trim_end_matches(')').parse().unwrap();
        assert!((shown - scale * 0.5).abs() < 0.006, "shown={shown} scale={scale}");
    }
}

#[cfg(test)]
mod backend_notice_width_tests {
    use super::ViewerState;

    #[test]
    fn unmeasured_grid_uses_default_width() {
        let ctx = egui::Context::default();
        assert_eq!(ViewerState::backend_notice_wrap_width(&ctx), ViewerState::BACKEND_NOTICE_DEFAULT_WIDTH);
    }

    #[test]
    fn follows_the_measured_grid_width() {
        let ctx = egui::Context::default();
        ViewerState::remember_window_pos_grid_width(&ctx, 540.0);
        assert_eq!(ViewerState::backend_notice_wrap_width(&ctx), 540.0);
        ViewerState::remember_window_pos_grid_width(&ctx, 610.0);
        assert_eq!(ViewerState::backend_notice_wrap_width(&ctx), 610.0);
    }

    #[test]
    fn very_narrow_grid_is_clamped_to_the_minimum() {
        let ctx = egui::Context::default();
        ViewerState::remember_window_pos_grid_width(&ctx, 100.0);
        assert_eq!(ViewerState::backend_notice_wrap_width(&ctx), ViewerState::BACKEND_NOTICE_MIN_WIDTH);
    }
}

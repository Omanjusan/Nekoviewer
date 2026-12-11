use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::cache::ThumbRequest;
use crate::i18n;
use crate::types::ExplorerSortKey;
use crate::fs::dir;
use crate::view_reader::{fit_rect_contain, sort_choice_button, sort_order_button, ViewerState, SORT_CHOICE_SELECTED};

/// ビューアーのデフォルト（任意）のキー候補（表示順）。
const VIEWER_DEFAULT_KEYS: [crate::types::ReaderSortKey; 5] = [
    crate::types::ReaderSortKey::Name,
    crate::types::ReaderSortKey::Natural,
    crate::types::ReaderSortKey::NaturalLayer,
    crate::types::ReaderSortKey::Date,
    crate::types::ReaderSortKey::Stored,
];

/// ビューアーのデフォルト（任意）の選択中の塗り色。基本キー（青）・評価キー（赤）と区別する緑。
const SORT_CHOICE_VIEWER_DEFAULT_SELECTED: egui::Color32 = egui::Color32::from_rgb(40, 130, 70);

/// 評価キー（スコア・訪問回数）の選択中の塗り色。基本キー（青）と区別する赤。
const SORT_CHOICE_RATING_SELECTED: egui::Color32 = egui::Color32::from_rgb(170, 40, 40);
use super::*;
use super::help::{help_tip, help_tip_auto};

/// カード情報帯のホバー横スクロールを回すフレーム間隔（ms）。
/// egui はフル再描画しかできないため、モニタのリフレッシュレート（120/144Hz等）で
/// 回すとサムネグリッド全体の再テッセレーションで CPU を食う。約30fpsに間引く。
/// スクロール位置は wall-clock 基準なので速度は変わらず、なめらかさだけ落ちる。
const MARQUEE_FRAME_MS: u64 = 33;

const THUMB_MARKER_TOP: f32 = 4.0;
const THUMB_MARKER_BOTTOM_PADDING: f32 = 4.0;
const THUMB_MARKER_LINE_H: f32 = 21.0;
const SAVED_SETTING_MARKER_SIZE: f32 = 17.0;
const SAVED_SETTING_MARKER_SLOT_H: f32 = 21.0;
const SAVED_SETTING_MARKER_MARGIN: f32 = 4.0;

/// タグ機能・レイアウト器: 右タグパネルを折りたたんだ時に残す、
/// 展開ツマミぶんだけの幅。
const PANEL_TAB_WIDTH: f32 = 32.0;
/// タグパネル: D&Dリサイズ時の最小/最大幅。開閉ボタンとは独立した機構で、
/// どれだけ幅を詰めても自動で折りたたみには切り替わらない。
const TAG_PANEL_MIN_WIDTH: f32 = 180.0;
const TAG_PANEL_MAX_WIDTH: f32 = 600.0;
const TAG_PANEL_HANDLE_WIDTH: f32 = 6.0;
/// D&Dハンドルの実際の当たり判定・見た目の高さ（縦方向中央に配置）。
const TAG_PANEL_HANDLE_HEIGHT: f32 = 56.0;
/// タグパネルのサムネプレビューが伸びられる縦幅の上限。
const TAG_PANEL_PREVIEW_MAX_HEIGHT: f32 = 500.0;
/// タグパネル高画質プレビュー: 専用の生成長辺上限(px)。グリッドのサムネ設定
/// （`config.thumb_size`）とは独立した固定値。
const TAG_PREVIEW_DECODE_EDGE: u32 = 1200;
/// 選択してから高画質プレビューの生成を始めるまでの待ち（デバウンス）。ダブルクリックで本を開くとき、
/// 1回目のクリックの選択でプレビューの先頭画像読みが始まり、開く処理と同じアーカイブを冷たいディスクから
/// 取り合っていた（計測: 一覧の読みが 760〜860ms、ページ送りが 470〜1770ms に延びた）。
/// 待つ間はグリッド用サムネで表示する。矢印キーで選択を動かしている間も、通り過ぎる行の生成を省ける。
const TAG_PREVIEW_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(400);
/// アーカイブを開く処理・ページ読みが終わってから、高画質プレビューの生成を始めるまでに空ける静けさ。
const TAG_PREVIEW_FG_QUIET: std::time::Duration = std::time::Duration::from_millis(500);

/// メインタグ選択UI: 行の高さ。
const TAG_MAIN_ROW_HEIGHT: f32 = 40.0;
/// メインタグ選択UI: 選択値の文字サイズ。前後の値はこれに`TAG_MAIN_SIDE_SCALE`を掛ける。
const TAG_MAIN_FONT_CENTER: f32 = 17.0;
const TAG_MAIN_SIDE_SCALE: f32 = 0.6;
/// メインタグ選択UI: 矢印1個分の幅（ヒット領域とは別に、矢印グリフの確保幅）。
const TAG_MAIN_ARROW_W: f32 = 28.0;
/// メインタグ選択UI: 選択値の背景の左右余白の合計。
const TAG_MAIN_CENTER_PAD: f32 = 20.0;
/// タグマネージャー: 左カラム（カテゴリ一覧）の幅。
const TAG_MANAGER_CATEGORY_COL_WIDTH: f32 = 200.0;
/// タグマネージャー: カテゴリリスト左端の並べ替えボタン用の縦エリア幅。
const TAG_MANAGER_REORDER_STRIP_WIDTH: f32 = 26.0;
/// タグマネージャー: tier行の番号ラベル部分の固定幅。"neg-tier"有無で幅が
/// ズレないよう、ポジティブ/ネガティブ問わず同じ幅のセルに揃える。
const TAG_MANAGER_TIER_PREFIX_WIDTH: f32 = 72.0;

fn favorite_marker_layout(cell_h: f32, has_error_marker: bool) -> (f32, usize) {
    let top = THUMB_MARKER_TOP
        + if has_error_marker {
            THUMB_MARKER_LINE_H
        } else {
            0.0
        };
    let max_lines = ((cell_h - top - THUMB_MARKER_BOTTOM_PADDING) / THUMB_MARKER_LINE_H)
        .floor()
        .max(0.0) as usize;
    (top, max_lines)
}

fn saved_setting_marker_rect(rect: egui::Rect, slot: usize) -> Option<egui::Rect> {
    let top = rect.min.y
        + SAVED_SETTING_MARKER_MARGIN
        + slot as f32 * SAVED_SETTING_MARKER_SLOT_H;
    let left = rect.max.x - SAVED_SETTING_MARKER_MARGIN - SAVED_SETTING_MARKER_SIZE;
    if top + SAVED_SETTING_MARKER_SIZE + SAVED_SETTING_MARKER_MARGIN > rect.max.y {
        return None;
    }
    Some(egui::Rect::from_min_size(
        egui::pos2(left, top),
        egui::vec2(SAVED_SETTING_MARKER_SIZE, SAVED_SETTING_MARKER_SIZE),
    ))
}

pub(super) fn saved_setting_marker_labels(
    settings: crate::spread_state::SavedArchiveSettings,
) -> [Option<&'static str>; 4] {
    let spread = match settings.spread_mode {
        Some(crate::types::PageMode::SpreadLeft) => Some("L"),
        Some(crate::types::PageMode::SpreadRight) => Some("R"),
        _ => None,
    };
    [
        spread,
        settings.has_saved_sort.then_some("S"),
        settings.has_custom_thumbnail.then_some("T"),
        settings.has_bookmark.then_some("B"),
    ]
}

fn paint_saved_setting_marker(
    ui: &egui::Ui,
    thumbnail_rect: egui::Rect,
    slot: usize,
    label: &str,
) {
    let Some(marker_rect) = saved_setting_marker_rect(thumbnail_rect, slot) else {
        return;
    };
    ui.painter().rect_filled(
        marker_rect,
        2.0,
        egui::Color32::from_rgba_unmultiplied(64, 64, 64, 191),
    );
    ui.painter().text(
        marker_rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::monospace(13.0),
        egui::Color32::WHITE,
    );
}

impl NekoviewApp {
    /// エクスプローラー窓の中身を描画する（旧 eframe::App::ui 相当）。
    /// 呼び出し元が CentralPanel の Ui を渡す。
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let events = ctx.input(|i| i.events.clone());
        if !events.is_empty() {
            self.thumb_last_user_activity = std::time::Instant::now();
        }
        // 手すき生成のタイマーは、マウス移動・ホイール・ドラッグ（スワイプ等）では戻さない（`idle_last_activity` 参照）。
        // 押下位置を覚えるため、全イベントを順に渡す（途中で止めない）。
        let mut deliberate = false;
        for event in &events {
            deliberate |= self.idle_op_tracker.feed(event);
        }
        if deliberate {
            self.idle_last_activity = std::time::Instant::now();
        }
        // ウィンドウサイズを毎フレーム記録
        let rect = ctx.input(|i| i.viewport_rect());
        self.window_size = (rect.width() as u32, rect.height() as u32);

        self.poll_workers(&ctx);
        self.prefetch_pages();
        self.poll_pending_open();

        egui::Panel::top("menu_bar").show(ui, |ui| {
            self.draw_menu_bar(ui);
        });
        super::help::sync_help_flag(&ctx, self.help_enabled);

        {
            let style_clone = ui.style().clone();
            egui::Panel::left("folder_panel")
                .exact_size(self.folder_panel_width())
                // exact_sizeは幅を固定するだけで、resizableが既定trueのままだと境界線の
                // ホバーでリサイズカーソルが出るのに実際には動かせない。幅の変更は
                // タグ検索タブの中央グリップ（自前ドラッグ）だけが担う。
                .resizable(false)
                .frame({
                    let mut f = egui::Frame::side_top_panel(&style_clone);
                    f.inner_margin.right = 0;
                    f
                })
                .show(ui, |ui| {
                    self.draw_folder_panel(ui);
                });
        }

        // タグパネルはCentralPanelの上にフローティングするオーバーレイとして描画する
        // （egui::Panel::rightドック方式は、パネル内部のコンテンツ量でCentralPanel側の
        // 確保幅が引きずられてズレる侵食バグの温床だったため廃止した。CentralPanelは
        // 常にフォルダパネル分を引いた全幅を使うので、タグパネルの中身が幅計算に
        // 影響しなくなる）。
        //
        // 描画順はCentralPanel（グリッド）より必ず先にする。egui内部では
        // Areaの当たり判定用サイズ(AreaState.size、layer_id_atが参照する)は
        // Area::show完了時にメモリへ書き込まれるため、後から呼ぶとグリッド側の
        // 各カードのinteract()判定が「1フレーム前のタグパネル矩形」を参照してしまい、
        // リサイズ中は境界付近の列でクリックが不安定に、幅が急変した直後は
        // ズレが大きくなり広範囲のカードに波及する（実際に発生した不具合）。
        // CentralPanelがまだ無い時点でも、折りたたみ済みパネル(200px)を除いた
        // 残り矩形は`available_rect_before_wrap`で先読みできる。
        let central_area = ui.available_rect_before_wrap();
        // 詳細モードはタグも詳細UIの一部として出すので、タグパネル（開閉タブを含む）は描かない。
        if self.view_mode.mode != super::view_mode::ViewMode::Detail {
            self.draw_tag_panel_floating(&ctx, central_area);
        }

        let central_resp = {
            let style_clone = ui.style().clone();
            egui::CentralPanel::default()
                .frame({
                    let mut f = egui::Frame::central_panel(&style_clone);
                    f.inner_margin.right = 0;
                    f
                })
                .show(ui, |ui| {
                    self.draw_central_panel(ui);
                })
        };

        self.tag_manager_area_rect = central_resp.response.rect;
        if self.tag_manager_open {
            self.draw_tag_manager_overlay(&ctx);
        }

        // 設定ダイアログ（egui::Modal）は自動でキーボード入力をブロックしないため、開いている
        // 間はエクスプローラー本体のキー操作を止める。止めないと、ダイアログのキーアサイン
        // 変更キャプチャ中に裏でF2(Rename)等が同時に反応し、キャプチャ側の入力検出と競合する。
        if !self.settings_is_open()
            && !self.search_date_start_calendar.is_open()
            && !self.search_date_end_calendar.is_open()
            && self.pending_open.is_none()
            && self.tag_scan_job.is_none()
            && self.tag_confirm.is_none()
            && self.tag_learn.is_none()
            && !self.tag_rules_open
            && !self.tag_entry_menu_open
            && self.tag_apply_job.is_none()
            && self.tag_discard_job.is_none()
            && self.tag_trial_dialog.is_none()
            && self.similar_dismiss_confirm.is_none()
            && self.tree_sort_dialog.is_none()
            && !self.tag_manager_open
            && self.db_bulk.is_none()
            && !self.tag_search_filter_focused(&ctx)
            && !self.tag_edit_filter_focused(&ctx)
        {
            self.handle_explorer_keys(&ctx);
        }

        // アーカイブオープン中はegui::Modalで背後のマウス入力を遮断しつつ、
        // 中央に進捗＋キャンセルボタンを表示する。他パネルの描画自体は止めない
        // （マウス入力はModalが自動遮断、キーボードは上のガードで止めている）。
        self.render_pending_open_overlay(&ctx);
        // egui標準のTab/矢印キーによるネイティブなウィジェットフォーカス移動
        // （Memory::focus_direction、選択ラベル/ボタンも対象になる）は、今回自前で
        // 構築したFocusPaneベースのキーボード操作と二重に動いてしまう
        // （例: MenuBarのボタンがネイティブフォーカスを奪い、それを起点に矢印キーで
        // 隣接ウィジェットへ移り歩いてしまい、ツリー等の自前カーソル移動と競合して見える）。
        // Filter欄だけは実際のテキスト入力フォーカスが必要なので、それ以外は毎フレーム
        // ネイティブフォーカスを解除し、見た目上のカーソル表現を自前のハイライトに一本化する。
        // 設定ダイアログ（翻訳機能タブのURL/モデル名入力欄など）が開いている間は、
        // 自前カーソル用の強制フォーカス解除を止める。解除したままだと入力した
        // 次フレームで即座にフォーカスが外れ、テキスト入力が一切通らなくなる。
        if self.focused_pane != FocusPane::Filter
            && self.focused_pane != FocusPane::SearchForm
            && !self.settings_is_open()
            && self.favorite_dialog.is_none()
            && self.favorite_detail_dialog.is_none()
            && !self.virtual_text_input_open()
            && !self.tag_manager_open
            // タグ検索の要素フィルタ欄。許可しないと毎フレームここでフォーカスを外され、入力できない。
            && !self.tag_search_filter_focused(&ctx)
            // タグ編集モードの絞り込み欄も同じ（許可しないとクリックしても入力できない）。
            && !self.tag_edit_filter_focused(&ctx)
        {
            ctx.memory_mut(|mem| mem.stop_text_input());
        }
        // 矢印キーによるネイティブなwidget間移動（Memory::focus_direction）は常時無効化する。
        // Filter/SearchForm中のテキスト編集（左右キーでのカーソル内移動等）はTextEditが
        // vertical/horizontal_arrowsで自分のイベントとして先取りするため影響しない一方、
        // 一度何らかの理由でテキスト欄以外（ボタン等）にネイティブフォーカスが渡ってしまうと、
        // 以後は誰も event_filter で握っていないためこの move_focus が無いと上下キーで
        // 次々に別ウィジェットへ渡り歩いてしまう（実測: focused_pane は SearchForm のまま
        // 動かず、egui内部のfocused widget idだけが上下キー毎に変わり続けていた）。
        // タグマネージャーのインライン要素編集も同じ理由で除外する（除外しないと
        // request_focus()した直後にこのmove_focusで即座に打ち消されてしまう）。
        if !self.settings_is_open() && !self.tag_manager_open {
            ctx.memory_mut(|mem| mem.move_focus(egui::FocusDirection::None));
        }
        // release ビルドは ROOT 内フローティングウィンドウのため ui() で描画する。
        // debug ビルドの独立 deferred viewport は logic() 側で駆動する（上記参照）。
        #[cfg(not(debug_assertions))]
        self.draw_status_window(&ctx);
        self.draw_toast(&ctx);
        self.draw_identity_resolve_dialogs(&ctx);
        self.draw_memory_warning_dialog(&ctx);
        self.draw_magnifier_zoom_notice(&ctx);
        self.draw_decode_edge_prompt(&ctx);
        self.draw_favorite_dialog(&ctx);
        self.draw_virtual_dialogs(&ctx);
        self.draw_tree_sort_dialog(&ctx);
        self.draw_favorite_delete_confirm_dialog(&ctx);
        self.draw_favorite_detail_dialog(&ctx);
        self.draw_relink_dialogs(&ctx);
        self.draw_key_pick_dialog(&ctx);
        self.draw_key_notice_dialog(&ctx);
        self.run_pending_key_search();
        self.run_pending_tag_search();
        self.draw_unreachable_clean_dialogs(&ctx);
        self.draw_db_bulk_dialogs(&ctx);
        self.draw_reveal_dialog(&ctx);
        self.draw_marker_popup(&ctx);
        self.draw_goto_virtual_menu(&ctx);
        // 描かれた行のうち、まだ判定していないものの「？」の照合を依頼する（検索タブの新モードの結果のみ）。
        self.submit_sim_cross_requests();
        self.draw_dismissed_window(&ctx);
        self.draw_similar_dismiss_confirm(&ctx);
        self.draw_search_notice_dialog(&ctx);
        self.draw_detail_window(&ctx);
        self.draw_tag_scan_overlay(&ctx);
        self.draw_tag_confirm(&ctx);
        self.draw_tag_learn(&ctx);
        self.draw_tag_rules_window(&ctx);
        self.draw_tag_entry_modal(&ctx);
        self.draw_tag_incr_first_modal(&ctx);
        self.draw_tag_apply_overlay(&ctx);
        self.draw_tag_trial_dialog(&ctx);
        self.draw_tag_discard_overlay(&ctx);
        self.draw_sort_condition_dialog(&ctx);
        self.draw_bookmark_setting_dialog(&ctx);
        self.draw_spread_setting_dialog(&ctx);
        self.draw_rating_setting_dialog(&ctx);
        self.draw_card_band_dialog(&ctx);
        self.draw_backup_failure_dialog(&ctx);
        self.draw_perf_fixture_dialogs(&ctx);
        self.draw_release_notice_dialog(&ctx);
        self.draw_settings_dialog(&ctx);
        // 旧来の無条件 ctx.request_repaint() は撤去（イベント駆動化）。
        // ROOT は入力イベント・各ワーカーの起床通知・ステータス窓の1Hzハートビートで再描画される。
    }

    /// タグ機能・レイアウト器: 右タグパネルを`central_area`（CentralPanelの実矩形）の
    /// 右端に浮かせて描画する。`draw_tag_manager_overlay`と同じ
    /// `egui::Area`（`Order::Foreground`）方式で、CentralPanel側のレイアウトには
    /// 一切関与しない。開閉トグル(▶/◀)・D&Dリサイズハンドル・幅は従来のPanel版と同じ。
    fn draw_tag_panel_floating(&mut self, ctx: &egui::Context, central_area: egui::Rect) {
        let open = self.tag_panel_open;
        // 左ペイン幅（タグ検索タブ）を優先するため、足りないときは右パネル側を狭める。
        let panel_w = (if open { self.tag_panel_width } else { PANEL_TAB_WIDTH }).min(central_area.width());
        let panel_rect = egui::Rect::from_min_size(
            egui::pos2(central_area.right() - panel_w, central_area.top()),
            egui::vec2(panel_w, central_area.height()),
        );
        egui::Area::new(egui::Id::new("tag_panel_floating"))
            .order(egui::Order::Foreground)
            .fixed_pos(panel_rect.min)
            // Areaはデフォルトconstrain(true)で「画面右端からはみ出さないよう自動で
            // 左へ位置をずらす」。パネル内部のコンテンツ（ドラム/タグボタン列など）が
            // panel_rectの幅に収まらないと、egui側の「収まらない時はmin_rect/max_rectを
            // 自動拡張する」仕様でAreaの記録サイズ(state.size)がpanel_rectより広くなり、
            // constrainがその分だけ矩形全体を左（グリッド側）へシフトさせて当たり判定が
            // 食い込んでいた（パネルが狭いほどシフト量が増え、最小幅で全カード選択不能に
            // なっていた原因）。位置はfixed_posで確定させているので、はみ出す分は
            // 右へ（画面外へ）逃がせば十分。magnifier_bar(view_reader.rs)と同じ対処。
            .constrain(false)
            .show(ctx, |ui| {
                ui.scope_builder(egui::UiBuilder::new().max_rect(panel_rect), |ui| {
                    // egui::Panelは自身の矩形へ自動でclip_rectを掛けるが、Area+scope_builderは
                    // 掛けない。明示しないと、幅が狭い時にパネル内部のウィジェット（ドラム/
                    // タグボタン列など）がpanel_rectをはみ出して左側（グリッド側）まで
                    // 広がり、Foreground層の当たり判定として乗ってしまう
                    // （タグパネルを最小幅まで詰めると全カードが選択不能になった不具合の原因）。
                    ui.set_clip_rect(panel_rect.intersect(ui.clip_rect()));
                    // 背後グリッドへの全面クリックブロッカーは置かない。グリッド側の列数計算
                    // （draw_archive_grid）が常にこのパネル分の幅を除外しているので、
                    // 下にカードが存在すること自体がない。動的にリサイズされるこの
                    // Foreground Areaに毎フレーム矩形サイズの異なるSense::click_and_dragの
                    // ブロッカーを乗せていたところ、当たり判定がパネルを開いた時点の幅に
                    // 固着し、隣接列のクリックが不安定になる不具合があったため撤去した。
                    let bg = ui.visuals().panel_fill;
                    ui.painter().rect_filled(panel_rect, 0.0, bg);

                    if open {
                        // `ui.horizontal(...)`は親がTopDownレイアウトの場合、行の高さを
                        // `interact_size.y`程度（数十px）に制約してしまい、その中でネストした
                        // `ui.vertical(...)`側も同じ制約を引き継いでパネル下端まで伸びない
                        // （egui 0.35のnext_frame_ignore_wrap仕様）。ここでは残り領域を
                        // 矩形として先に切り出し、`scope_builder`で明示的に高さいっぱいの
                        // max_rectを与えてから左右に並べる。
                        let row_rect =
                            egui::Rect::from_min_size(ui.cursor().min, ui.available_size());
                        ui.scope_builder(
                            egui::UiBuilder::new()
                                .max_rect(row_rect)
                                .layout(egui::Layout::left_to_right(egui::Align::Min)),
                            |ui| {
                                self.draw_tag_panel_resize_handle(ui);
                                ui.vertical(|ui| {
                                    if ui.button("▶").clicked() {
                                        self.tag_panel_open = false;
                                    }
                                    self.draw_tag_panel(ui);
                                });
                            },
                        );
                    } else {
                        self.draw_tag_panel_collapsed(ui);
                    }
                });
            });
    }

    /// MenuBarの各ボタンの並び順・有効状態を計算する（MENU_BAR_ORDERに対応）。
    /// draw_menu_barの描画とhandle_menu_bar_keysの移動対象決定の両方から参照する単一の情報源。
    /// 見開き群のビューアー移設後、残る項目はすべて常時有効。
    pub(super) fn menu_bar_items(&self) -> Vec<(MenuBarButton, bool)> {
        MENU_BAR_ORDER.iter().map(|&b| {
            let enabled = match b {
                MenuBarButton::ViewerRecover => self.viewer_is_open(),
                _ => true,
            };
            (b, enabled)
        }).collect()
    }

    /// ソートキー・昇降順の変更後に共通で行う後処理（クリック・キーボード両経路で使う）。
    pub(super) fn finish_sort_change(&mut self) {
        self.sort_archives();
        // ソート変更で archives の並びが変わり、インデックスベースの複数選択が
        // 無関係な項目を指す可能性があるため安全側に倒して解除する
        self.multi_selected.clear();
        self.select_anchor = None;
    }

    /// MenuBarキーボード操作（Enter確定）から、指定ボタンのクリック相当処理を発火する。
    /// 呼び出し側で有効/無効チェック済みであることを前提とする。
    pub(super) fn activate_menu_button(&mut self, button: MenuBarButton) {
        match button {
            MenuBarButton::Reload => {
                self.reload_current();
            }
            MenuBarButton::Sort => {
                // カーソルが乗った時点で自動展開されるが、マウスで閉じた後などはEnterで開き直す。
                if self.sort_menu_open {
                    self.close_sort_menu();
                } else {
                    self.open_sort_menu_by_keyboard();
                }
            }
            MenuBarButton::CardBand => {
                self.open_card_band_dialog();
            }
            MenuBarButton::ThemeToggle => {
                self.toggle_theme();
            }
            MenuBarButton::StatusToggle => {
                self.show_status_window = !self.show_status_window;
            }
            MenuBarButton::HelpToggle => {
                self.help_enabled = !self.help_enabled;
            }
            MenuBarButton::Convenience => {
                // カーソルが乗った時点で自動展開されるが、マウスで閉じた後などはEnterで開き直す。
                if self.convenience_menu_open {
                    self.close_convenience_menu();
                } else {
                    self.open_convenience_menu_by_keyboard();
                }
            }
            MenuBarButton::ViewerRecover => {
                if self.viewer_is_open() {
                    self.viewer_recover_requested = true;
                }
            }
            MenuBarButton::Settings => {
                self.open_settings();
            }
        }
    }

    /// 現在の UI テーマ。`winit_app` が各窓の Context へ行き渡らせるために参照する。
    pub fn theme_mode(&self) -> crate::ui_theme::ThemeMode {
        self.theme_mode
    }

    /// UIベースカラーを入れ替え、エクスプローラー窓の Context に反映して保存する（他窓へは winit_app が次の描画で反映する）。
    fn toggle_theme(&mut self) {
        self.theme_mode = self.theme_mode.toggled();
        self.theme_mode.apply(&self.egui_ctx);
        self.persist_state();
    }

    /// ソートボタンの表示文字。評価キーがONなら「評価キー → 基本キー」の順に並べる（優先順）。
    fn sort_button_label(&self) -> String {
        let t = i18n::t();
        let order = |asc: bool| if asc { t.sort_asc() } else { t.sort_desc() };
        let trim = |s: &str| s.trim_matches(['[', ']']).to_string();
        let main = format!("{} {}", trim(self.sort_key.label()), trim(order(self.sort_ascending)));
        match self.rating_sort.key {
            Some(rk) => format!(
                "{}: {} {} > {}",
                t.sort_button_prefix(),
                trim(rk.label()),
                trim(order(self.rating_sort.ascending)),
                main,
            ),
            None => format!("{}: {}", t.sort_button_prefix(), main),
        }
    }

    /// ソート展開メニューのキーボードカーソル対象を、上から下へ1列に並べたもの。
    /// 評価キーがOFFの間は、評価キーの昇降ボタン（押せない）を含めない。
    pub(super) fn sort_menu_items(&self) -> Vec<SortMenuItem> {
        use crate::explorer_sort::RatingSortKey;
        let mut items = vec![
            SortMenuItem::PrimaryOrder,
            SortMenuItem::PrimaryKey(ExplorerSortKey::Name),
            SortMenuItem::PrimaryKey(ExplorerSortKey::Date),
            SortMenuItem::PrimaryKey(ExplorerSortKey::Size),
        ];
        if self.rating_sort.key.is_some() {
            items.push(SortMenuItem::RatingOrder);
        }
        items.push(SortMenuItem::RatingKey(RatingSortKey::Score));
        items.push(SortMenuItem::RatingKey(RatingSortKey::Visits));
        items.push(SortMenuItem::RatingKey(RatingSortKey::Pages));
        items.push(SortMenuItem::RatingKey(RatingSortKey::SourceRating));
        // ビューアーのデフォルト（任意）。キー未指定の間は昇降ボタン（押せない）を含めない
        if self.viewer_cfg.lock().unwrap().default_sort_key.is_some() {
            items.push(SortMenuItem::ViewerDefaultOrder);
        }
        for key in VIEWER_DEFAULT_KEYS {
            items.push(SortMenuItem::ViewerDefaultKey(key));
        }
        items
    }

    /// メニュー項目の実行（クリック・Enter共通）。
    fn apply_sort_menu_item(&mut self, item: SortMenuItem) {
        match item {
            SortMenuItem::PrimaryOrder => {
                self.sort_ascending = !self.sort_ascending;
                self.finish_sort_change();
            }
            SortMenuItem::PrimaryKey(key) => {
                if self.sort_key != key {
                    self.sort_key = key;
                    self.finish_sort_change();
                }
            }
            SortMenuItem::RatingOrder => {
                if self.rating_sort.key.is_some() {
                    self.rating_sort.ascending = !self.rating_sort.ascending;
                    self.finish_sort_change();
                    self.persist_state();
                }
            }
            SortMenuItem::RatingKey(key) => {
                self.rating_sort.toggle(key);
                self.finish_sort_change();
                self.persist_state();
            }
            // ビューアーのデフォルトは次にファイルを開くときから効く。いま開いているファイルや
            // エクスプローラーの並びは変えない。
            SortMenuItem::ViewerDefaultOrder => {
                {
                    let mut cfg = self.viewer_cfg.lock().unwrap();
                    if cfg.default_sort_key.is_none() {
                        return;
                    }
                    cfg.default_sort_ascending = !cfg.default_sort_ascending;
                }
                self.persist_state();
            }
            SortMenuItem::ViewerDefaultKey(key) => {
                {
                    // 選択中のキーをもう一度押すと指定なし（従来どおり名前・昇順）に戻る
                    let mut cfg = self.viewer_cfg.lock().unwrap();
                    cfg.default_sort_key = if cfg.default_sort_key == Some(key) { None } else { Some(key) };
                }
                self.persist_state();
            }
        }
    }

    /// キーボードでメニューを開き、カーソルを最上位の項目へ置く。
    pub(super) fn open_sort_menu_by_keyboard(&mut self) {
        self.sort_menu_open = true;
        self.sort_menu_cursor = Some(0);
    }

    pub(super) fn close_sort_menu(&mut self) {
        self.sort_menu_open = false;
        self.sort_menu_cursor = None;
    }

    /// ソート展開メニュー内のキー操作（メニュー内カーソルがあるときだけ呼ぶ）。
    /// ↑↓=全ボタンを1列として移動（先頭で↑ならメニューを閉じる。末尾で↓は何も起きない。
    /// 隣のメニュー項目には移らない）、←→=メニューを閉じてバー側カーソルをその方向へ動かす、Enter=実行。
    pub(super) fn handle_sort_menu_keys(&mut self, ctx: &egui::Context) {
        let km = &self.config.keymap;
        let (up, down, left, right, enter) = ctx.input(|i| (
            km.explorer_binding(crate::keymap::ExplorerAction::NavUp).key_pressed(i),
            km.explorer_binding(crate::keymap::ExplorerAction::NavDown).key_pressed(i),
            km.explorer_binding(crate::keymap::ExplorerAction::NavLeft).key_pressed(i),
            km.explorer_binding(crate::keymap::ExplorerAction::NavRight).key_pressed(i),
            km.explorer_binding(crate::keymap::ExplorerAction::Confirm).key_pressed(i),
        ));
        if !(up || down || left || right || enter) {
            return;
        }
        if left || right {
            self.close_sort_menu();
            self.step_menu_cursor(right);
            return;
        }
        let items = self.sort_menu_items();
        let mut idx = self.sort_menu_cursor.unwrap_or(0).min(items.len() - 1);
        if up {
            if idx == 0 {
                self.close_sort_menu();
                return;
            }
            idx -= 1;
        }
        if down && idx + 1 < items.len() {
            idx += 1;
        }
        if enter {
            let item = items[idx];
            self.apply_sort_menu_item(item);
            // 評価キーの昇降ボタンが増減して添字がずれるため、同じ項目を探し直す
            let items = self.sort_menu_items();
            idx = items.iter().position(|&x| x == item).unwrap_or(idx.min(items.len() - 1));
        }
        self.sort_menu_cursor = Some(idx);
    }

    /// バー側カーソルを、隣の有効なボタンへ1つ動かす。
    pub(super) fn step_menu_cursor(&mut self, forward: bool) {
        let items = self.menu_bar_items();
        let new_pos = if forward {
            (self.menu_cursor + 1..items.len()).find(|&i| items[i].1)
        } else {
            (0..self.menu_cursor).rev().find(|&i| items[i].1)
        };
        if let Some(pos) = new_pos {
            self.menu_cursor = pos;
        }
    }

    /// ソート展開メニューの中身。基本キー（名前・日付・サイズ＋昇降）と評価キー（スコア・訪問回数＋昇降）。
    /// キーボードカーソルのある項目にはリングを描く。
    fn draw_sort_menu(&mut self, ui: &mut egui::Ui) {
        let t = i18n::t();
        ui.set_max_width(360.0);

        let help_on = self.help_enabled;
        let cur_item = self.sort_menu_cursor.and_then(|i| self.sort_menu_items().get(i).copied());
        let mut clicked: Option<SortMenuItem> = None;

        // 基本キー：＜見出し＞ [昇降]、その下にキーを横並び
        let r_primary = ui
            .horizontal(|ui| {
                let r = ui.strong(format!("＜{}＞", t.sort_menu_primary()));
                let rb = sort_order_button(ui, self.sort_ascending);
                if cur_item == Some(SortMenuItem::PrimaryOrder) { draw_cursor_ring(ui, rb.rect); }
                if rb.clicked() { clicked = Some(SortMenuItem::PrimaryOrder); }
                r
            })
            .inner;
        help_tip(&r_primary, help_on, &t.help_sort_primary());
        ui.horizontal(|ui| {
            for key in [ExplorerSortKey::Name, ExplorerSortKey::Date, ExplorerSortKey::Size] {
                let active = self.sort_key == key;
                let rb = sort_choice_button(ui, active, key.label(), SORT_CHOICE_SELECTED);
                if cur_item == Some(SortMenuItem::PrimaryKey(key)) { draw_cursor_ring(ui, rb.rect); }
                if rb.clicked() { clicked = Some(SortMenuItem::PrimaryKey(key)); }
            }
        });

        ui.separator();

        // 評価キー（任意）：同じ形。選択中のキーをもう一度押すとOFF。赤で基本キー（青）と区別する。
        let r_rating = ui
            .horizontal(|ui| {
                let r = ui.strong(format!("＜{}＞", t.sort_menu_rating()));
                let enabled = self.rating_sort.key.is_some();
                let rb = ui
                    .add_enabled_ui(enabled, |ui| sort_order_button(ui, self.rating_sort.ascending))
                    .inner;
                if cur_item == Some(SortMenuItem::RatingOrder) { draw_cursor_ring(ui, rb.rect); }
                if rb.clicked() { clicked = Some(SortMenuItem::RatingOrder); }
                r
            })
            .inner;
        help_tip(&r_rating, help_on, &t.help_sort_rating());
        ui.horizontal(|ui| {
            for key in [
                crate::explorer_sort::RatingSortKey::Score,
                crate::explorer_sort::RatingSortKey::Visits,
                crate::explorer_sort::RatingSortKey::Pages,
                crate::explorer_sort::RatingSortKey::SourceRating,
            ] {
                let active = self.rating_sort.key == Some(key);
                let rb = sort_choice_button(ui, active, key.label(), SORT_CHOICE_RATING_SELECTED);
                if cur_item == Some(SortMenuItem::RatingKey(key)) { draw_cursor_ring(ui, rb.rect); }
                if rb.clicked() { clicked = Some(SortMenuItem::RatingKey(key)); }
            }
        });

        ui.weak(t.sort_menu_rating_note());

        ui.separator();

        // ビューアーのデフォルト（任意）：保存済みソートが無いファイルをビューアーで開くときの条件。
        // 選択中のキーをもう一度押すと指定なし。緑で他の2ブロックと区別する。
        let (default_key, default_asc) = {
            let cfg = self.viewer_cfg.lock().unwrap();
            (cfg.default_sort_key, cfg.default_sort_ascending)
        };
        ui.horizontal(|ui| {
            ui.strong(format!("＜{}＞", t.sort_menu_viewer_default()));
            let rb = ui
                .add_enabled_ui(default_key.is_some(), |ui| sort_order_button(ui, default_asc))
                .inner;
            if cur_item == Some(SortMenuItem::ViewerDefaultOrder) { draw_cursor_ring(ui, rb.rect); }
            if rb.clicked() { clicked = Some(SortMenuItem::ViewerDefaultOrder); }
        });
        ui.horizontal(|ui| {
            for key in VIEWER_DEFAULT_KEYS {
                let label = match key {
                    crate::types::ReaderSortKey::Name => t.sort_name(),
                    crate::types::ReaderSortKey::Natural => t.sort_natural(),
                    crate::types::ReaderSortKey::NaturalLayer => t.sort_natural_layer(),
                    crate::types::ReaderSortKey::Date => t.sort_date(),
                    crate::types::ReaderSortKey::Stored => t.sort_stored(),
                };
                let rb = sort_choice_button(ui, default_key == Some(key), label, SORT_CHOICE_VIEWER_DEFAULT_SELECTED);
                if cur_item == Some(SortMenuItem::ViewerDefaultKey(key)) { draw_cursor_ring(ui, rb.rect); }
                if rb.clicked() { clicked = Some(SortMenuItem::ViewerDefaultKey(key)); }
            }
        });

        if let Some(item) = clicked {
            self.apply_sort_menu_item(item);
        }

        ui.weak(t.sort_menu_note());
    }

    fn draw_menu_bar(&mut self, ui: &mut egui::Ui) {
        let menu_focused = self.focused_pane == FocusPane::MenuBar;
        let cursor_button = MENU_BAR_ORDER.get(self.menu_cursor).copied();
        let is_cursor = |b: MenuBarButton| menu_focused && cursor_button == Some(b);
        let help_on = self.help_enabled;
        let help_reload = i18n::t().help_reload();
        let help_sort1 = i18n::t().help_sort_primary();
        let help_info = i18n::t().help_card_info();
        let help_thumb = i18n::t().help_thumbnail_status();
        ui.horizontal(|ui| {
            // 隠しファイル表示トグルは設定ダイアログの「共通」タブへ移設した。
            // ページ表示モード・見開き1Pシフト群はビューアーツールバーへ移設した（toolbar.rs 参照）。

            // ── リロード（ツリー・現在CD位置の再スキャン） ────────────────
            let r_reload = ui.button("⟳");
            if is_cursor(MenuBarButton::Reload) { draw_cursor_ring(ui, r_reload.rect); }
            // 類似ファイル一覧の間は役割が変わるので、ヘルプ表示OFFでも説明を出す。
            let r_reload = if self.viewing_similar.is_some() {
                r_reload.on_hover_text(i18n::as_ja(|| i18n::t().similar_reload_tip()))
            } else {
                help_tip(&r_reload, help_on, &help_reload);
                r_reload
            };
            if r_reload.clicked() {
                self.reload_current();
            }

            ui.separator();

            // ── ソート条件（展開メニュー1個） ─────────────────────────────
            let sort_label = self.sort_button_label();
            let r_sort = ui.button(sort_label);
            if is_cursor(MenuBarButton::Sort) { draw_cursor_ring(ui, r_sort.rect); }
            help_tip(&r_sort, help_on, &help_sort1);
            if r_sort.clicked() {
                if self.sort_menu_open {
                    self.close_sort_menu();
                } else {
                    // マウスで開いた場合はメニュー内カーソルを出さない（キー操作はバー側のまま）
                    self.sort_menu_open = true;
                    self.sort_menu_cursor = None;
                }
            }
            // バー側カーソルがソートボタンから外れたら、キーボードで開いたメニューは縮小する
            let on_sort = menu_focused && cursor_button == Some(MenuBarButton::Sort);
            if self.sort_menu_cursor.is_some() && !on_sort {
                self.close_sort_menu();
            }
            let mut open = self.sort_menu_open;
            egui::Popup::menu(&r_sort)
                .open_bool(&mut open)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| self.draw_sort_menu(ui));
            self.sort_menu_open = open;
            if !open {
                self.sort_menu_cursor = None;
            }

            ui.separator();

            // ── カード帯の設定ダイアログを開く（旧「情報」「情報2」の2ボタンを集約） ──────────
            let r_band = ui.button(i18n::t().card_band_button());
            if is_cursor(MenuBarButton::CardBand) { draw_cursor_ring(ui, r_band.rect); }
            help_tip(&r_band, help_on, &help_info);
            if r_band.clicked() {
                self.open_card_band_dialog();
            }

            ui.separator();

            // ── 便利機能（フォルダ本アクセス・スコアリング・ツールボックスの展開メニュー1個） ──────────
            self.draw_convenience_button(ui, is_cursor(MenuBarButton::Convenience), help_on);

            // ── ステータスウィンドウボタン（右端） ────────────────────────
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // 右→左レイアウトのため最初に追加した方が最も右端（[?]が視覚上の右端）。
                // MENU_BAR_ORDERは操作可能な項目の視覚上の左→右順。
                let r_help = ui.scope(|ui| {
                    if help_on {
                        ui.visuals_mut().selection.bg_fill = egui::Color32::from_rgb(30, 100, 200);
                        ui.visuals_mut().selection.stroke.color = egui::Color32::WHITE;
                    }
                    ui.selectable_label(help_on, i18n::t().help_toggle_button())
                }).inner;
                if is_cursor(MenuBarButton::HelpToggle) { draw_cursor_ring(ui, r_help.rect); }
                if r_help.clicked() {
                    self.help_enabled = !self.help_enabled;
                }

                // ── UIベースカラー（ダーク⇄ライト）切替（1ボタン・永続） ──────
                // RightToLeftレイアウトのため、[?]の次に置くと視覚上は[?]の左隣（[stat]の右隣）になる。
                let r_theme = ui.button(i18n::t().theme_button(self.theme_mode));
                if is_cursor(MenuBarButton::ThemeToggle) { draw_cursor_ring(ui, r_theme.rect); }
                if r_theme.clicked() {
                    self.toggle_theme();
                }

                let r_status = ui.button(i18n::t().status_button());
                if is_cursor(MenuBarButton::StatusToggle) { draw_cursor_ring(ui, r_status.rect); }
                if r_status.clicked() {
                    self.show_status_window = !self.show_status_window;
                }

                ui.separator();

                let r_settings = ui.button(i18n::t().settings_button());
                if is_cursor(MenuBarButton::Settings) { draw_cursor_ring(ui, r_settings.rect); }
                if r_settings.clicked() {
                    self.open_settings();
                }

                // ── 言語（設定ボタンの左隣）。1つのボタンで、押すたびに 日本語 → English → 中文 → 日中（テスト）の順に切り替える。
                // 「日中（テスト）」は、日本語と中国語を併記して、訳を確認するための表示 ──
                ui.separator();
                let current = i18n::display();
                let next = current.next();
                let r_lang = ui.button(format!("[{}]", current.native_name())).on_hover_text(format!("{} → {}", current.native_name(), next.native_name()));
                if r_lang.clicked() {
                    i18n::set_display(next);
                    self.persist_state();
                }

                ui.separator();

                // ── ビューアー復帰（画面外へ行った窓を中央へ戻す単発ボタン）─────────
                // ビューアーが開いていないときは押せない。
                let viewer_open = self.viewer_is_open();
                let r_recover = ui.add_enabled(viewer_open, egui::Button::new(i18n::t().viewer_recover_button()));
                if is_cursor(MenuBarButton::ViewerRecover) { draw_cursor_ring(ui, r_recover.rect); }
                help_tip(&r_recover, help_on, &i18n::t().help_viewer_recover());
                if r_recover.clicked() {
                    self.viewer_recover_requested = true;
                }

                ui.separator();

                // 横断表示（お気に入り・検索・タグ検索・類似）では、実フォルダ向けのサムネイル数・ID取得状況は意味が無いので出さない。
                if !self.in_cross_view() {
                    ui.separator();
                    let r_thumb = ui.label(self.thumbnail_status_text());
                    help_tip(&r_thumb, help_on, &help_thumb);
                }

                // DB内の重複の解決（サムネイル n/m の左）。未解決が無いときはグレーで押せない。
                // ID層が止まっている間（バックアップ失敗でOFFを選んだ時など）は出さない。
                if crate::file_identity::is_enabled() {
                    // 横断表示ではラベルを出さないので、区切り線が二重にならないよう省く。
                    if !self.in_cross_view() {
                        ui.separator();
                    }
                    let (resolve_label, resolve_enabled) = self.identity_resolve_button();
                    let r_resolve = ui.add_enabled(resolve_enabled, egui::Button::new(resolve_label));
                    if r_resolve.clicked() {
                        self.open_identity_resolve();
                    }
                    // DBを一括更新（「DB内の重複の解決」の左）。
                    ui.separator();
                    self.draw_db_bulk_button(ui);
                }
            });
        });
    }

    /// 中央のアイテム欄が実ディレクトリ由来ではなく、横断一覧（お気に入り・検索・タグ検索・類似）になっているか。
    fn in_cross_view(&self) -> bool {
        !self.folder_pane_tab.shows_real_dir()
            || self.viewing_favorites.is_some()
            || self.viewing_search.is_some()
            || self.viewing_similar.is_some()
    }

    fn thumbnail_status_text(&self) -> String {
        let (current, total, replacing_old) = self.cd_summary.as_ref()
            .filter(|(path, _, _, _)| path == &self.current_dir)
            .map(|(_, current, total, replacing_old)| (*current, *total, *replacing_old))
            .unwrap_or((0, self.archives.len(), false));
        let errors = self.thumb_failed.iter()
            .filter(|path| path.parent().is_some_and(|parent| parent == self.current_dir))
            .count();
        i18n::t().thumbnail_status(current, total, errors, replacing_old, self.identity_gauge())
    }

    /// 左ペインのタブを切り替える唯一の入口。folder_pane_tab の変更は必ずこの関数を通し、
    /// 「今のタブ以外の横断表示（お気に入り一覧・検索結果一覧）は必ず終了する」ことを保証する。
    /// 個別のクリック/フォーカスハンドラ側で exit_favorite_view/exit_search_view を
    /// 書き忘れる事故を構造的に防ぐ（背後の非同期スキャンが横断表示を汚染したバグの再発防止）。
    pub(super) fn switch_folder_tab(&mut self, tab: FolderPaneTab) {
        // 実際に別のタブへ入るときだけ、そのタブの保存位置を開く（同じタブの押し直しでは開き直さない）
        let entering = self.folder_pane_tab != tab;
        if entering {
            // 他のタブで仮想フォルダの登録が変わったかもしれない。移動アイコンの逆引きは、次の描画で引き直す。
            self.virtual_lookup_loaded = false;
        }
        self.folder_pane_tab = tab;
        // 検索タブへの初回入場時のみ、その時点のPWDを検索基点の初期値にする。
        // 既にユーザーがツリー/ドライブで基点を選んでいれば（Some）上書きしない。
        if tab == FolderPaneTab::Search && self.search_form.base_dir.is_none() {
            self.search_form.base_dir = Some(self.default_search_dir());
        }
        if tab == FolderPaneTab::VirtualFolders {
            // 仮想タブに入る／タブを押し直すたびにDBから読み直す
            self.refresh_virtual_nodes();
        }
        if tab != FolderPaneTab::VirtualFolders {
            self.exit_virtual_view();
        }
        if tab != FolderPaneTab::Favorites {
            self.exit_favorite_view();
        }
        if tab != FolderPaneTab::Search {
            self.exit_search_view();
        }
        if tab != FolderPaneTab::TagSearch {
            self.exit_tag_search_view();
        }
        if entering {
            self.exit_similar_view();
        }
        // 他タブの表示を畳んだ後で、入ったタブの保存位置（無い・外れていれば既定）を開く
        if entering {
            self.remember_active_tab(tab);
            match tab {
                FolderPaneTab::Favorites => self.restore_favorites_position(),
                FolderPaneTab::VirtualFolders => self.restore_virtual_position(),
                FolderPaneTab::TagSearch => self.enter_tag_search_view(),
                FolderPaneTab::Search => self.resume_search_view(),
                FolderPaneTab::RealTree => {}
            }
        }
    }

    /// タグパネル: 展開中の左端に置くD&Dリサイズハンドル。開閉ボタン（▶）とは独立した
    /// 機構で、ここをドラッグしても格納状態には影響しない。
    fn draw_tag_panel_resize_handle(&mut self, ui: &mut egui::Ui) {
        // レイアウト確保用に縦幅いっぱいの領域を取っておき、実際のドラッグ判定・
        // 見た目のグリップはその中央だけに短く配置する。
        let total_height = ui.available_height();
        let (full_rect, _) = ui.allocate_exact_size(
            egui::vec2(TAG_PANEL_HANDLE_WIDTH, total_height),
            egui::Sense::hover(),
        );
        let handle_height = TAG_PANEL_HANDLE_HEIGHT.min(total_height);
        let handle_rect = egui::Rect::from_center_size(
            full_rect.center(),
            egui::vec2(TAG_PANEL_HANDLE_WIDTH, handle_height),
        );
        let response = ui.interact(
            handle_rect,
            ui.id().with("tag_panel_resize_handle"),
            egui::Sense::drag(),
        );
        if response.dragged() {
            self.tag_panel_width = (self.tag_panel_width - response.drag_delta().x)
                .clamp(TAG_PANEL_MIN_WIDTH, TAG_PANEL_MAX_WIDTH);
        }
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        let visuals = ui.style().interact(&response);
        ui.painter().rect_filled(handle_rect, 3.0, visuals.bg_fill);
        let center = handle_rect.center();
        for dy in [-6.0, 0.0, 6.0] {
            ui.painter()
                .circle_filled(center + egui::vec2(0.0, dy), 1.5, visuals.fg_stroke.color);
        }
    }

    /// タグ機能・レイアウト器: 右タグパネルを閉じている時の中身（展開ツマミのみ）。
    fn draw_tag_panel_collapsed(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            if ui.button("◀").clicked() {
                self.tag_panel_open = true;
            }
        });
    }

    /// タグ機能・レイアウト器: 右タグパネルの中身。
    fn draw_tag_panel(&mut self, ui: &mut egui::Ui) {
        // パネル内の使える幅を、何も描く前に確定させておく。eguiは中身が収まらないと
        // 親Uiのmax_rectごと右へ拡張するため（ドラム等の固定幅要素が原因）、後から
        // `available_width()`を取ると実際のパネル幅より広い値になり、下段の
        // horizontal_wrapped が折り返さず見切れていた。
        let content_w = ui.available_width();
        // 試用バナーの下に、入口「🏷 タグ管理」を1個だけ置く。学習・取得・タグ抽出ルール・タグ・カテゴリ編集は、
        // その子のポップアップメニューにある（tag_menu_ui.rs）。
        self.draw_tag_trial_banner(ui);
        self.draw_tag_entry_menu(ui);
        ui.add_space(4.0);
        let path = self.selected_archive_index.and_then(|idx| self.archives.get(idx).cloned());
        let Some(path) = path else {
            // 選択中のファイルが無いときは、紐付け先の無いメイン/属性タグUIを
            // 表示しても意味が無い（宙に浮いたタグに見えてしまう）ため、
            // 「タグ表示対象なし」を残り領域いっぱいに上下左右中央表示する。
            let rect = egui::Rect::from_min_size(ui.cursor().min, ui.available_size());
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.centered_and_justified(|ui| {
                    ui.weak(i18n::t().tag_panel_no_target());
                });
            });
            return;
        };
        self.sync_tag_binding(&path);
        ui.add_space(10.0);
        // 画像が出ているときだけ、その直下に高画質プレビューのトグルを置く。
        if self.draw_tag_panel_preview(ui).is_some() {
            ui.vertical_centered(|ui| {
                // タグパネルのプレビューを、グリッドサムネの引き伸ばし（軽量・低画質）ではなく
                // 専用解像度で再デコードした高画質表示に切り替えるトグル。低スペックPC・
                // 小さいモニタでは重くなりうるため既定OFF。
                let hq = self.tag_preview_high_quality;
                if ui.selectable_label(hq, i18n::t().tag_panel_hq_preview_toggle()).clicked() {
                    self.tag_preview_high_quality = !hq;
                }
            });
        }
        ui.add_space(8.0);
        self.draw_tag_panel_main_tags(ui);
        ui.separator();
        // ネストしたhorizontal/vertical越しだと`ui.available_height()`がパネル下端まで
        // 届かないことがあるため、残り領域を矩形として明示的に切り出してから描く。
        // 幅は冒頭で確定した`content_w`を使う（上記の拡張の影響を受けないように）。
        let attr_rect = egui::Rect::from_min_size(
            ui.cursor().min,
            egui::vec2(content_w, ui.available_height()),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(attr_rect), |ui| {
            self.draw_tag_panel_attr_tags(ui);
        });
    }

    /// 旧タグ管理画面（オーバーレイ）を開く。「タグ・カテゴリ編集」から呼ぶ。
    pub(super) fn open_tag_manager_overlay(&mut self) {
        self.tag_manager_open = true;
        self.tag_manager_session_snapped.set(false);
        self.tag_master_gen_ui = None;
        self.tag_danger_open = false;
        self.tag_danger_clear_stage = 0;
        self.tag_danger_recovery_ask = 0;
    }

    /// タグ付けレイアウト・ドラムUI: メインタグ編集トグルをOFFへ戻し、現在のタグ選択を
    /// 確定保存する。トグルボタンの手動OFF操作、および他ファイル／他フォルダへの
    /// フォーカス離脱時の自動OFFの両方から呼ぶ。
    pub(crate) fn deactivate_tag_main_edit(&mut self) {
        if !self.tag_main_edit_toggle {
            return;
        }
        self.tag_main_edit_toggle = false;
        self.tag_edit_filter_draft.clear();
        self.tag_edit_filter.clear();
        self.commit_tag_main_edit();
    }

    /// メインタグ編集確定フック。`tag_binding_path`（現在タグ状態が紐付いている
    /// ファイル）へ、メイン＋属性タグの選択（tier_idの集合）をまとめて保存する。
    fn commit_tag_main_edit(&mut self) {
        let Some(path) = self.tag_binding_path.clone() else { return };
        let Some(db) = self.spread_db.as_ref() else { return };
        let Some(dir) = path.parent() else { return };
        let Some(filename) = path.file_name().and_then(|n| n.to_str()) else { return };
        let mut ids = self.tag_attr_selected.clone();
        ids.extend(self.tag_attr_dormant.iter().copied());
        // 「未設定」の仮想エントリはDBへ書かない（何も選ばれていない状態を表す）。
        if let Some(main_id) = self.tag_main_selected {
            if main_id != crate::tag_manager::TAG_MAIN_UNSET_ID {
                ids.push(main_id);
            }
        }
        // 手動で付け直した（新しく付けた）タグは、自動付与の記録から外す。再抽出の「前回分を外して付け直す」で消されないようにする。
        let before = crate::spread_state::read_archive_tags(db, dir, filename);
        let newly: Vec<u64> = ids.iter().copied().filter(|id| !before.contains(id)).collect();
        if crate::spread_state::write_archive_tags(db, dir, filename, &ids) && !newly.is_empty() {
            crate::tag_auto_record::remove_ids(db, dir, filename, &newly);
        }
    }

    /// タグパネル: 選択中ファイルと`tag_main_selected`/`tag_attr_selected`の紐付けを
    /// 同期する。選択が変わっていれば、編集モード中だった旧ファイルをまず確定保存し
    /// （編集モード自体はONを維持し、連続タグ付け作業を妨げない）、新ファイルの
    /// 保存済みタグを読み込む。
    pub(super) fn sync_tag_binding(&mut self, path: &std::path::Path) {
        if self.tag_binding_path.as_deref() == Some(path) {
            return;
        }
        // 他のフォーカス離脱経路（ビューア終了・ディレクトリ移動等）と同じく、
        // ファイル選択の切り替えも編集モードOFFのトリガーとして扱う
        // （確定保存＋トグルOFF）。
        self.deactivate_tag_main_edit();
        // 編集モードのカテゴリの折りたたみは、アーカイブごとに全部展開へ戻す。
        self.tag_edit_collapsed.clear();
        self.tag_binding_path = Some(path.to_path_buf());
        self.load_tag_binding(path);
    }

    /// `tag_binding_path`向けに保存済みタグを読み込み、main/attrへ振り分ける。
    /// 読み込んだtier_idのうち現存しないもの（tier削除済みの孤立参照）は自己修復
    /// 的に除去して書き戻す（1ファイル単位、ディレクトリ一括GCは行わない）。
    fn load_tag_binding(&mut self, path: &std::path::Path) {
        let dir = path.parent();
        let filename = path.file_name().and_then(|n| n.to_str());
        let loaded: Vec<u64> = match (self.spread_db.as_ref(), dir, filename) {
            (Some(db), Some(dir), Some(filename)) => crate::spread_state::read_archive_tags(db, dir, filename),
            _ => Vec::new(),
        };

        let valid_ids: std::collections::HashSet<u64> = self
            .tag_manager_categories
            .iter()
            .flat_map(|c| c.tiers.iter().filter(|t| t.element.is_some()).map(|t| t.id))
            .collect();
        let cleaned: Vec<u64> = loaded.iter().copied().filter(|id| valid_ids.contains(id)).collect();
        if cleaned.len() != loaded.len() {
            if let (Some(db), Some(dir), Some(filename)) = (self.spread_db.as_ref(), dir, filename) {
                crate::spread_state::write_archive_tags(db, dir, filename, &cleaned);
            }
        }

        self.tag_main_selected = cleaned
            .iter()
            .copied()
            .find(|id| self.tag_main_options.iter().any(|(oid, _)| oid == id))
            .or(Some(crate::tag_manager::TAG_MAIN_UNSET_ID));
        self.tag_attr_selected = cleaned
            .into_iter()
            .filter(|id| !self.tag_main_options.iter().any(|(oid, _)| oid == id))
            .collect();
        self.tag_attr_dormant = crate::tag_manager::enforce_single_select(&self.tag_manager_categories, &mut self.tag_attr_selected);
    }

    /// メインタグドラムの実効選択肢。`tag_main_selected`が「未設定」仮想エントリの
    /// 間はそのまま（仮想エントリを含む）返す。実タグへ一度でも決定していれば
    /// 仮想エントリを除外する——一度実タグへ決定したファイルは、ドラッグでも
    /// 「未設定」へは戻せない設計のため、ドラムの回転対象自体から外す。
    fn tag_main_effective_options(&self) -> Vec<(u64, String)> {
        if self.tag_main_selected == Some(crate::tag_manager::TAG_MAIN_UNSET_ID) {
            self.tag_main_options.clone()
        } else {
            self.tag_main_options
                .iter()
                .filter(|(id, _)| *id != crate::tag_manager::TAG_MAIN_UNSET_ID)
                .cloned()
                .collect()
        }
    }

    /// タグ付けレイアウト: メインタグ(排他)の選択UI。中央に選択値（メインカテゴリ色の
    /// 背景）を出し、編集モードONの間だけ左右に「前の値◀ 選択値 ▶次の値」の矢印と
    /// 前後の値（縮小・薄色）を出す。矢印＋前後の値の領域全体がクリック判定で、
    /// 中央の選択値は無反応。端では該当側の矢印ごと消す（循環しない）。閲覧モード
    /// （編集OFF）では選択値のみ。「未設定」は最左で、一度実タグへ動くと選択肢から
    /// 外れ二度と戻れない一方通行（`tag_main_effective_options`）。
    pub(super) fn draw_tag_panel_main_tags(&mut self, ui: &mut egui::Ui) {
        // メインカテゴリ設定色。選択値の背景はこの色で統一する（以前は青固定）。
        let main_color = self
            .tag_manager_categories
            .iter()
            .find(|c| c.is_main)
            .map(|c| c.color)
            .unwrap_or(egui::Color32::from_rgb(30, 100, 200));

        // 編集モードトグルは単独行で中央寄せ表示（選択UIとは別行）。
        ui.vertical_centered(|ui| {
            let edit_on = self.tag_main_edit_toggle;
            let r_edit = ui.scope(|ui| {
                if edit_on {
                    ui.visuals_mut().selection.bg_fill = main_color;
                    ui.visuals_mut().selection.stroke.color = contrasting_text_color(main_color);
                }
                ui.selectable_label(edit_on, i18n::t().tag_main_edit_toggle_button(edit_on))
            }).inner;
            if r_edit.clicked() {
                if edit_on {
                    self.deactivate_tag_main_edit();
                } else {
                    self.tag_main_edit_toggle = true;
                }
            }
        });

        let options = self.tag_main_effective_options();
        let idx = self
            .tag_main_selected
            .and_then(|id| options.iter().position(|(oid, _)| *oid == id))
            .unwrap_or(0);
        let Some((_, selected_name)) = options.get(idx) else { return };
        let edit_on = self.tag_main_edit_toggle;

        let avail_w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(egui::vec2(avail_w, TAG_MAIN_ROW_HEIGHT), egui::Sense::hover());
        let cy = rect.center().y;
        let text_color = ui.visuals().text_color();
        let center_font = egui::FontId::proportional(TAG_MAIN_FONT_CENTER);
        let side_font = egui::FontId::proportional(TAG_MAIN_FONT_CENTER * TAG_MAIN_SIDE_SCALE);
        let arrow_font = egui::FontId::proportional(TAG_MAIN_FONT_CENTER);

        // 幅が足りない時は前後の値→選択値の順で削る。編集ON時は左右の矢印分を常に確保。
        let arrows_w = if edit_on { TAG_MAIN_ARROW_W * 2.0 } else { 0.0 };
        let center_max_w = (avail_w - arrows_w - TAG_MAIN_CENTER_PAD).max(20.0);
        let center_galley = truncated_galley(ui, selected_name, center_font, contrasting_text_color(main_color), center_max_w);
        let center_w = (center_galley.size().x + TAG_MAIN_CENTER_PAD).min(avail_w - arrows_w).max(20.0);
        let center_rect = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, cy),
            egui::vec2(center_w, TAG_MAIN_ROW_HEIGHT * 0.75),
        );
        ui.painter().rect_filled(center_rect, 6.0, main_color);
        ui.painter().galley(
            egui::pos2(center_rect.center().x - center_galley.size().x / 2.0, cy - center_galley.size().y / 2.0),
            center_galley,
            main_color,
        );
        // 閲覧モードのときだけ、選択値の左クリックで「この要素をタグ検索」を出す（編集モードでは抑制）。
        if !edit_on {
            let (main_id, main_name) = (options[idx].0, selected_name.clone());
            let center_resp = ui.interact(center_rect, ui.id().with("tag_main_center"), egui::Sense::click());
            let mut search_req = None;
            let searchable = main_id != crate::tag_manager::TAG_MAIN_UNSET_ID;
            Self::tag_chip_search_popup(&center_resp, &mut self.tag_chip_menu, &mut search_req, main_id, &main_name, searchable);
            if let Some(id) = search_req {
                self.request_tag_search(id);
            }
        }

        if !edit_on {
            return;
        }
        // (方向, 隣の選択肢, 領域)。領域は中央矩形の外側〜パネル端まで（大きめのヒット領域）。
        let left_region = egui::Rect::from_min_max(rect.left_top(), egui::pos2(center_rect.left(), rect.bottom()));
        let right_region = egui::Rect::from_min_max(egui::pos2(center_rect.right(), rect.top()), rect.right_bottom());
        let prev = idx.checked_sub(1).and_then(|i| options.get(i));
        let next = options.get(idx + 1);
        let mut new_selected = None;
        for (is_left, neighbor, region) in [(true, prev, left_region), (false, next, right_region)] {
            let Some((nid, nname)) = neighbor else { continue };
            let resp = ui.interact(region, ui.id().with(("tag_main_step", is_left)), egui::Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let arrow_color = if resp.hovered() { text_color } else { text_color.gamma_multiply(0.7) };
            let (arrow, arrow_x, align) = if is_left {
                ("◀", region.right() - TAG_MAIN_ARROW_W / 2.0, egui::Align2::CENTER_CENTER)
            } else {
                ("▶", region.left() + TAG_MAIN_ARROW_W / 2.0, egui::Align2::CENTER_CENTER)
            };
            ui.painter().text(egui::pos2(arrow_x, cy), align, arrow, arrow_font.clone(), arrow_color);
            let name_max_w = region.width() - TAG_MAIN_ARROW_W - 4.0;
            if name_max_w > 16.0 {
                let g = truncated_galley(ui, nname, side_font.clone(), text_color.gamma_multiply(0.55), name_max_w);
                let x = if is_left {
                    region.right() - TAG_MAIN_ARROW_W - g.size().x
                } else {
                    region.left() + TAG_MAIN_ARROW_W
                };
                ui.painter().galley(egui::pos2(x, cy - g.size().y / 2.0), g, text_color);
            }
            if resp.clicked() {
                new_selected = Some(*nid);
            }
        }
        if let Some(id) = new_selected {
            self.tag_main_selected = Some(id);
        }
    }

    /// タグ付けレイアウト・編集/閲覧モード: 区切り線から下の属性タグエリア。
    /// `tag_main_edit_toggle`（編集モードトグル、メインタグドラムと共通）がONの間は
    /// カテゴリ別に全要素を並べてワンクリックで選択/非選択をトグルできる編集モード、
    /// OFFの間は選択済み要素だけを並べる閲覧モードに切り替わる。
    /// `tag_manager_categories`（メインカテゴリを除く）を実データとして直接参照する。
    pub(super) fn draw_tag_panel_attr_tags(&mut self, ui: &mut egui::Ui) {
        if self.tag_main_edit_toggle {
            // 編集モードでは検索ポップアップを出さない。開いていたものは閉じておく（戻ったとき勝手に開かないように）。
            self.tag_chip_menu = None;
            self.draw_tag_attr_edit_mode(ui);
        } else {
            self.draw_tag_attr_view_mode(ui);
        }
    }

    /// 編集モード: カテゴリ見出し＋全要素を`horizontal_wrapped`で並べ、クリックで
    /// 選択/非選択をトグルする。選択済みは通常輝度、非選択は文字・枠を暗転させて
    /// 見分けやすくする。単一選択カテゴリはクリックで同カテゴリ内の他要素を排他的に
    /// 外し（ラジオ的挙動）、最大1個を維持する（選択中要素の再クリックで全解除＝0個に戻せる）。
    fn draw_tag_attr_edit_mode(&mut self, ui: &mut egui::Ui) {
        // 一覧の上に固定する絞り込み（[語] [検索] [クリア]）。一覧と一緒にスクロールしない。
        self.draw_tag_edit_filter_bar(ui);
        let filter = self.tag_edit_filter.clone();
        egui::ScrollArea::vertical()
            .id_salt("tag_attr_edit_scroll")
            .auto_shrink([false, false])
            // 要素が多いときのために、カードリストと同じく左ドラッグでスクロール（離すと慣性）。
            // チップは Sense::click なので、短いクリックの選択/解除はそのまま効く。
            .scroll_source(egui::scroll_area::ScrollSource::ALL)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let dimmed_fg = ui.visuals().text_color().gamma_multiply(0.4);
                let categories: Vec<(String, bool, egui::Color32, Vec<(u64, String)>)> = self
                    .tag_manager_categories
                    .iter()
                    .filter(|c| !c.is_main)
                    .map(|c| {
                        (
                            c.name.clone(),
                            c.single_select,
                            c.color,
                            c.tiers.iter().filter_map(|t| t.element.clone().map(|name| (t.id, name))).collect(),
                        )
                    })
                    .filter(|(_, _, _, elements): &(String, bool, egui::Color32, Vec<(u64, String)>)| !elements.is_empty())
                    .collect();
                if !filter.is_empty() && !categories.iter().any(|(c, _, _, els)| tag_filter_hits(&filter, c, els).next().is_some()) {
                    ui.weak(i18n::t().tag_edit_filter_no_match());
                }
                let mut drawn_any = false;
                for (cat_name, single_select, cat_color, elements) in categories.iter() {
                    // 絞り込み中は、当たった要素だけを出す（カテゴリ名に当たれば、そのカテゴリは全部）。
                    // 単一選択の排他は、絞り込みに関係なくカテゴリの全要素に対して行う（`elements` のまま）。
                    let shown: Vec<&(u64, String)> = tag_filter_hits(&filter, cat_name, elements).collect();
                    if shown.is_empty() {
                        continue;
                    }
                    if drawn_any {
                        ui.add_space(8.0);
                    }
                    drawn_any = true;
                    // 見出しの先頭に展開[+]／折りたたみ[−]。絞り込み中は、当たったものが見えるよう折りたたみを無視する。
                    let collapsed = filter.is_empty() && self.tag_edit_collapsed.contains(cat_name);
                    ui.horizontal(|ui| {
                        let (mark, hint) = if collapsed {
                            ("+", i18n::t().tag_edit_category_expand())
                        } else {
                            ("−", i18n::t().tag_edit_category_collapse())
                        };
                        // 幅を固定して、+ と − の切り替えでカテゴリ名が左右にずれないようにする。
                        let btn = egui::Button::new(mark).small().min_size(egui::vec2(18.0, 0.0));
                        if ui.add(btn).on_hover_text(hint).clicked() {
                            if collapsed {
                                self.tag_edit_collapsed.remove(cat_name);
                            } else {
                                self.tag_edit_collapsed.insert(cat_name.clone());
                            }
                        }
                        ui.label(egui::RichText::new(cat_name).strong().color(*cat_color));
                        // （選んでいる数/カテゴリの要素数）。折りたたみに関係なく常に出す（0件も出す）。
                        let n = elements.iter().filter(|(id, _)| self.tag_attr_selected.contains(id)).count();
                        ui.weak(format!("({n}/{})", elements.len()));
                    });
                    if collapsed {
                        continue;
                    }
                    let full_w = ui.available_width();
                    ui.horizontal_wrapped(|ui| {
                        for (elem_id, elem_name) in shown {
                            let selected = self.tag_attr_selected.contains(elem_id);
                            // 選択済みはカテゴリ色でハイライトし、どのカテゴリのタグか
                            // ひと目でわかるようにする。非選択は文字を暗転させる。
                            let (fill, text_color) = if selected {
                                (*cat_color, contrasting_text_color(*cat_color))
                            } else {
                                (egui::Color32::TRANSPARENT, dimmed_fg)
                            };
                            let resp = tag_chip(ui, elem_name, full_w, fill, text_color, egui::Sense::click(), !selected);
                            if resp.clicked() {
                                if selected {
                                    // 単一選択でも再クリックで全解除できる（0個は未タグ付けの正常状態）。
                                    self.tag_attr_selected.retain(|s| s != elem_id);
                                } else {
                                    if *single_select {
                                        let elem_ids: Vec<u64> = elements.iter().map(|(id, _)| *id).collect();
                                        self.tag_attr_selected.retain(|s| !elem_ids.contains(s));
                                        // 明示的な置き換え。同カテゴリの休眠値もここで初めて破棄する。
                                        self.tag_attr_dormant.retain(|s| !elem_ids.contains(s));
                                    }
                                    self.tag_attr_selected.push(*elem_id);
                                }
                            }
                        }
                    });
                }
            });
    }

    /// タグ編集モードの絞り込みの行: [語の入力] [検索] [クリア]。Enter でも検索する。
    /// 幅が狭いときは入力欄を縮め、ボタンは常に見える大きさを保つ。
    fn draw_tag_edit_filter_bar(&mut self, ui: &mut egui::Ui) {
        let t = i18n::t();
        ui.horizontal(|ui| {
            let btn_w = ui.spacing().interact_size.x * 2.0 + ui.spacing().item_spacing.x * 2.0 + 24.0;
            let edit_w = (ui.available_width() - btn_w).max(60.0);
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.tag_edit_filter_draft)
                    .hint_text(t.tag_edit_filter_hint())
                    .desired_width(edit_w),
            );
            // フォーカス中は、エクスプローラーのキー操作と毎フレームの入力解除を止める（描画後処理が読む）。
            if r.has_focus() {
                self.tag_edit_filter_focus_frame = Some(ui.ctx().cumulative_frame_nr());
            }
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button(t.tag_edit_filter_search()).clicked() || enter {
                self.tag_edit_filter = self.tag_edit_filter_draft.trim().to_owned();
            }
            if ui.add_enabled(!self.tag_edit_filter_draft.is_empty() || !self.tag_edit_filter.is_empty(), egui::Button::new(t.tag_edit_filter_clear())).clicked() {
                self.tag_edit_filter_draft.clear();
                self.tag_edit_filter.clear();
            }
        });
        ui.add_space(4.0);
    }

    /// タグ編集モードの絞り込み欄が、直近のフレームで入力フォーカスを持っていたか。
    pub(super) fn tag_edit_filter_focused(&self, ctx: &egui::Context) -> bool {
        self.tag_edit_filter_focus_frame.is_some_and(|f| ctx.cumulative_frame_nr().saturating_sub(f) <= 1)
    }

    /// 閲覧モード: 編集モードで選択済みの要素だけをフラット表示する読み取り専用表示。
    /// 各タグは所属カテゴリの色をネームプレート背景にして、どのカテゴリの
    /// タグかひと目でわかるようにする（タグ管理画面の要素表示と同じ配色ルール）。
    fn draw_tag_attr_view_mode(&mut self, ui: &mut egui::Ui) {
        // 編集モードの絞り込みの行と同じ位置に [簡易][詳細]（編集モードではこの行が絞り込みに入れ替わる）。
        let t = i18n::t();
        let mut detailed = self.tab_positions.tag_view_detailed;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut detailed, false, t.tag_view_simple());
            ui.selectable_value(&mut detailed, true, t.tag_view_detailed());
        });
        ui.add_space(4.0);
        if detailed != self.tab_positions.tag_view_detailed {
            self.tab_positions.tag_view_detailed = detailed;
            self.persist_state();
        }
        if detailed {
            self.draw_tag_attr_view_detailed(ui);
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("tag_attr_view_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let full_w = ui.available_width();
                let mut search_req: Option<u64> = None;
                // 「簡易」で隠すカテゴリのタグは出さず、数だけ数えて一覧の下に出す。
                let hidden = &self.tab_positions.tag_hidden_categories;
                let mut hidden_count = 0usize;
                let mut shown_count = 0usize;
                ui.horizontal_wrapped(|ui| {
                    if self.tag_attr_selected.is_empty() {
                        ui.weak(i18n::t().tag_panel_no_selected_tags());
                    } else {
                        // 選択した順は無視し、カテゴリ登録順→カテゴリ内の登録要素順で並べる。
                        // tier削除済みの孤立id（自己修復GC前）は走査対象に現れないので
                        // 表示上は自然に無視される。
                        for cat in self.tag_manager_categories.iter().filter(|c| !c.is_main) {
                            if hidden.contains(&cat.name) {
                                hidden_count += cat.tiers.iter()
                                    .filter(|t| t.element.is_some() && self.tag_attr_selected.contains(&t.id))
                                    .count();
                                continue;
                            }
                            let text_color = contrasting_text_color(cat.color);
                            for tier in &cat.tiers {
                                let Some(name) = tier.element.as_ref() else { continue };
                                if !self.tag_attr_selected.contains(&tier.id) {
                                    continue;
                                }
                                let resp = tag_chip(ui, name, full_w, cat.color, text_color, egui::Sense::click(), false);
                                Self::tag_chip_search_popup(&resp, &mut self.tag_chip_menu, &mut search_req, tier.id, name, true);
                                shown_count += 1;
                            }
                        }
                        // 選んだタグはあるが、全部が隠すカテゴリに入っている。
                        if shown_count == 0 && hidden_count > 0 {
                            ui.weak(i18n::t().tag_view_no_visible_categories());
                        }
                    }
                });
                if hidden_count > 0 {
                    ui.add_space(4.0);
                    ui.weak(i18n::t().tag_view_hidden_count(hidden_count));
                }
                if let Some(id) = search_req {
                    self.request_tag_search(id);
                }
            });
    }

    /// 閲覧モードの「詳細」: カテゴリ行（名前と（選んでいる数/要素数））の下に、選んでいる要素の行。
    /// 要素の行は必ずカテゴリ行の下から始める。選んでいる要素が無いカテゴリは「登録要素なし」。
    /// 要素が1つも定義されていないカテゴリは出さない（編集モードと同じ）。チップの左クリックでタグ検索できるのは簡易と同じ。
    fn draw_tag_attr_view_detailed(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .id_salt("tag_attr_view_detailed_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let full_w = ui.available_width();
                let mut search_req: Option<u64> = None;
                let mut toggle_hidden: Option<String> = None;
                let mut drawn_any = false;
                for cat in self.tag_manager_categories.iter().filter(|c| !c.is_main) {
                    let elements: Vec<(u64, &String)> = cat.tiers.iter().filter_map(|t| t.element.as_ref().map(|n| (t.id, n))).collect();
                    if elements.is_empty() {
                        continue;
                    }
                    if drawn_any {
                        ui.add_space(8.0);
                    }
                    drawn_any = true;
                    let chosen: Vec<&(u64, &String)> = elements.iter().filter(|(id, _)| self.tag_attr_selected.contains(id)).collect();
                    let is_hidden = self.tab_positions.tag_hidden_categories.contains(&cat.name);
                    ui.horizontal(|ui| {
                        // 隠すカテゴリは名前を薄くする（詳細では中身は全部出す。スイッチの入口なので）。
                        let color = if is_hidden { cat.color.gamma_multiply(0.45) } else { cat.color };
                        ui.label(egui::RichText::new(&cat.name).strong().color(color));
                        ui.weak(format!("({}/{})", chosen.len(), elements.len()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (label, hint) = if is_hidden {
                                (i18n::t().tag_view_category_hidden(), i18n::t().tag_view_category_switch_hint())
                            } else {
                                (i18n::t().tag_view_category_shown(), i18n::t().tag_view_category_switch_hint())
                            };
                            if ui.small_button(label).on_hover_text(hint).clicked() {
                                toggle_hidden = Some(cat.name.clone());
                            }
                        });
                    });
                    if chosen.is_empty() {
                        ui.weak(i18n::t().tag_view_no_elements());
                        continue;
                    }
                    let text_color = contrasting_text_color(cat.color);
                    ui.horizontal_wrapped(|ui| {
                        for (id, name) in chosen {
                            let resp = tag_chip(ui, name, full_w, cat.color, text_color, egui::Sense::click(), false);
                            Self::tag_chip_search_popup(&resp, &mut self.tag_chip_menu, &mut search_req, *id, name, true);
                        }
                    });
                }
                if let Some(name) = toggle_hidden {
                    let list = &mut self.tab_positions.tag_hidden_categories;
                    if let Some(pos) = list.iter().position(|n| *n == name) {
                        list.remove(pos);
                    } else {
                        list.push(name);
                    }
                    self.persist_state();
                }
                if let Some(id) = search_req {
                    self.request_tag_search(id);
                }
            });
    }

    /// タグマネージャー(フェーズTM0): カテゴリ・tier・要素を管理する独立画面。
    /// CentralPanel＋右タグパネルの合成矩形全体を覆うオーバーレイとして表示する
    /// （裏の表示はそのまま保持）。今回は開閉の器のみで中身はまだ空。
    /// タグマネージャー: マスタ定義（カテゴリ/tier/色）を即時保存する。専用の保存
    /// タイミングは持たず、編集操作が確定するたびにこれを呼ぶ。合わせて、メインタグ
    /// メインタグ／属性タグパレットの選択肢をマスタ定義から再生成して結びつける。
    /// メインカテゴリの要素0件ガード。補填が走った場合はトーストで知らせる。
    pub(super) fn ensure_tag_main_nonempty(&mut self) {
        if crate::tag_manager::ensure_main_category_nonempty(
            &mut self.tag_manager_categories,
            &mut self.tag_manager_next_tier_id,
        ) {
            self.set_toast(i18n::t().tag_main_default_element_toast());
        }
    }

    pub(super) fn save_tag_manager(&mut self) {
        let (main_options, attr_options) = crate::tag_manager::derive_tag_options(&self.tag_manager_categories);
        self.tag_main_options = main_options;
        // 選択中タグ自体が消えていれば（tier削除等）「未設定」へフォールバックする。
        let effective = self.tag_main_effective_options();
        if !self.tag_main_selected.is_some_and(|id| effective.iter().any(|(oid, _)| *oid == id)) {
            self.tag_main_selected = Some(crate::tag_manager::TAG_MAIN_UNSET_ID);
        }
        self.tag_attr_options = attr_options;
        // 休眠値も含めて再分離する（単一→複数で復活、複数→単一で休眠化。DBは書き換えない）。
        let mut all = std::mem::take(&mut self.tag_attr_selected);
        all.append(&mut self.tag_attr_dormant);
        all.retain(|s| self.tag_attr_options.contains(s));
        self.tag_attr_dormant = crate::tag_manager::enforce_single_select(&self.tag_manager_categories, &mut all);
        self.tag_attr_selected = all;
        self.save_tag_master_file();
    }

    /// タグマスターをファイルへ保存する。試用中は仮マスターへ、そうでなければ本物へ（本物は確定まで変えない）。
    pub(super) fn save_tag_master_file(&self) {
        // 本物へ書く前に、変更前の状態を世代として残す（連続編集はまとめる）。試用中は本物が変わらないので取らない。
        // タグ管理画面を開いている間は、最初の保存で「開く前の状態」を1世代だけ残す（以降の編集では増やさない）。
        // 画面を開いていない間の保存は、連続編集をまとめる従来の間隔で残す。
        if !self.tag_trial_active {
            let root = &self.config.config_root;
            if !self.tag_manager_open {
                crate::tag_master_gen::snapshot_before_save(root, self.tag_master_gen_keep(), false);
            } else if !self.tag_manager_session_snapped.get() {
                crate::tag_master_gen::snapshot_before_save(root, self.tag_master_gen_keep(), true);
                self.tag_manager_session_snapped.set(true);
            }
        }
        crate::tag_manager::save_slot(
            &self.config.config_root,
            self.tag_master_slot(),
            &self.tag_manager_categories,
            self.tag_manager_next_tier_id,
        );
    }

    /// いま読み書きするマスターの保存先。
    /// マスター世代を残す数（設定の「DB」タブ）。
    pub(super) fn tag_master_gen_keep(&self) -> usize {
        self.config.tag_master_generations as usize
    }

    pub(super) fn tag_master_slot(&self) -> crate::tag_manager::Slot {
        if self.tag_trial_active {
            crate::tag_manager::Slot::Trial
        } else {
            crate::tag_manager::Slot::Real
        }
    }

    fn draw_tag_manager_overlay(&mut self, ctx: &egui::Context) {
        let area_rect = self.tag_manager_area_rect;
        if !area_rect.is_positive() {
            return;
        }
        egui::Area::new(egui::Id::new("tag_manager_overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(area_rect.min)
            .show(ctx, |ui| {
                ui.scope_builder(egui::UiBuilder::new().max_rect(area_rect), |ui| {
                    let bg_rect = ui.max_rect();
                    // 背後のサムネグリッド・タグUIへクリックを貫通させない。
                    ui.interact(bg_rect, ui.id().with("tag_manager_bg"), egui::Sense::click());
                    let bg = ui.visuals().panel_fill;
                    // 95%不透明。裏のサムネ/タグUIはほぼ見えない程度に抑える。
                    let bg_95 = egui::Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), 242);
                    ui.painter().rect_filled(bg_rect, 0.0, bg_95);

                    const TAG_MANAGER_CLOSE_BTN: f32 = 20.0;
                    ui.horizontal(|ui| {
                        let row_h = ui.available_height().min(28.0);
                        let total_w = ui.available_width();
                        // タイトルを左右中央に置くため、閉じるボタンと同じ幅の余白を
                        // 左側にも確保する（3分割: 左マージン｜中央タイトル｜右閉じる）。
                        ui.allocate_ui_with_layout(
                            egui::vec2(TAG_MANAGER_CLOSE_BTN, row_h),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |_ui| {},
                        );
                        ui.allocate_ui_with_layout(
                            egui::vec2(total_w - TAG_MANAGER_CLOSE_BTN * 2.0, row_h),
                            egui::Layout::top_down(egui::Align::Center),
                            |ui| {
                                let title = ui.heading(i18n::t().tag_manager_title());
                                // タイトルは中央のまま、右隣に少し空けてロールバックボタンを置く。
                                let btn_rect = egui::Rect::from_min_size(
                                    egui::pos2(title.rect.right() + 16.0, title.rect.top()),
                                    egui::vec2(ui.available_width().max(0.0), title.rect.height()),
                                );
                                ui.scope_builder(
                                    egui::UiBuilder::new()
                                        .max_rect(btn_rect)
                                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                    |ui| {
                                        let r = ui.button(i18n::t().tag_gen_button());
                                        self.tag_master_gen_btn_rect = r.rect;
                                        if r.clicked() {
                                            self.toggle_tag_master_gen_window();
                                        }
                                        // 右隣に「危険な設定」。試用中は押せない。
                                        ui.add_space(8.0);
                                        let d = ui.add_enabled(
                                            !self.tag_trial_active,
                                            egui::Button::new(egui::RichText::new(i18n::t().tag_danger_button()).color(egui::Color32::from_rgb(230, 90, 80))),
                                        );
                                        let d = if self.tag_trial_active { d.on_disabled_hover_text(i18n::t().tag_danger_trial_tip()) } else { d };
                                        self.tag_danger_btn_rect = d.rect;
                                        if d.clicked() {
                                            self.toggle_tag_danger_window();
                                        }
                                    },
                                );
                            },
                        );
                        ui.allocate_ui_with_layout(
                            egui::vec2(TAG_MANAGER_CLOSE_BTN, row_h),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui.add(crate::ui_widgets::close_x_button(egui::vec2(TAG_MANAGER_CLOSE_BTN, TAG_MANAGER_CLOSE_BTN))).clicked() {
                                    self.tag_manager_open = false;
                                }
                            },
                        );
                    });
                    ui.separator();

                    // フェーズTM1/TM2: 左カラム(カテゴリ一覧)｜仕切り線｜右カラム(tier編集)。
                    // horizontalは中身の実高さに合わせて縮むため、外枠の高さを先に確定して
                    // 両カラムへ明示的に渡す（そうしないと右カラムのScrollAreaが左カラムの
                    // 少ないコンテンツ高さに引っ張られて縮んでしまう）。
                    let body_height = ui.available_height();
                    let body_width = ui.available_width();
                    ui.allocate_ui_with_layout(
                        egui::vec2(body_width, body_height),
                        egui::Layout::left_to_right(egui::Align::Min),
                        |ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(TAG_MANAGER_REORDER_STRIP_WIDTH, body_height),
                                egui::Layout::top_down(egui::Align::Center),
                                |ui| {
                                    self.draw_tag_manager_reorder_strip(ui);
                                },
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(TAG_MANAGER_CATEGORY_COL_WIDTH, body_height),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    self.draw_tag_manager_category_list(ui);
                                },
                            );
                            ui.separator();
                            let remaining_width = ui.available_width();
                            ui.allocate_ui_with_layout(
                                egui::vec2(remaining_width, body_height),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    let cat_idx = self.tag_manager_selected_category
                                        .filter(|&i| i < self.tag_manager_categories.len());
                                    match cat_idx {
                                        Some(i) => self.draw_tag_manager_tier_list(ui, i),
                                        None => {
                                            ui.label(i18n::t().tag_manager_select_category_prompt());
                                        }
                                    }
                                },
                            );
                        },
                    );
                });
            });
        self.draw_tag_master_gen_window(ctx);
        self.draw_tag_danger_window(ctx);
    }

    /// タグマネージャー: カテゴリリスト左端の縦貫通エリア。選択カテゴリの並べ替えボタンを
    /// Y軸中央に寄せて置く（↑↑最上段/↑1つ上｜スペーサー1ボタン分｜↓1つ下/↓↓最下段）。メインカテゴリは不動で、
    /// メイン選択中・端に居る時は該当ボタンを無効にする。
    fn draw_tag_manager_reorder_strip(&mut self, ui: &mut egui::Ui) {
        let sel = self.tag_manager_selected_category.filter(|&i| i < self.tag_manager_categories.len());
        // 移動可能範囲は非メインカテゴリのみ（メインは先頭固定）。
        let first_movable = self.tag_manager_categories.iter().position(|c| !c.is_main);
        let last_movable = self.tag_manager_categories.iter().rposition(|c| !c.is_main);
        let movable = sel.is_some_and(|i| !self.tag_manager_categories[i].is_main);
        let can_up = movable && sel > first_movable;
        let can_down = movable && sel < last_movable;
        let btn = |ui: &mut egui::Ui, label: &str, enabled: bool| {
            ui.add_enabled(
                enabled,
                egui::Button::new(egui::RichText::new(label).size(11.0))
                    .min_size(egui::vec2(TAG_MANAGER_REORDER_STRIP_WIDTH - 4.0, BTN_H)),
            )
        };
        const BTN_H: f32 = 22.0;
        const GAP: f32 = 3.0;
        ui.spacing_mut().item_spacing.y = GAP;
        // 4ボタン＋中央のスペーサー(1ボタン分)をY軸中央に寄せる。
        let group_h = BTN_H * 5.0 + GAP * 4.0;
        ui.add_space(((ui.available_height() - group_h) / 2.0).max(0.0));
        // 移動先index（メインは動かさないので、非メイン範囲内に収める）。
        let mut move_to: Option<usize> = None;
        if let (Some(i), Some(first), Some(last)) = (sel, first_movable, last_movable) {
            if btn(ui, "↑↑", can_up).clicked() {
                move_to = Some(first);
            }
            if btn(ui, "↑", can_up).clicked() {
                move_to = Some(i - 1);
            }
            ui.add_space(BTN_H);
            if btn(ui, "↓", can_down).clicked() {
                move_to = Some(i + 1);
            }
            if btn(ui, "↓↓", can_down).clicked() {
                move_to = Some(last);
            }
        } else {
            btn(ui, "↑↑", false);
            btn(ui, "↑", false);
            ui.add_space(BTN_H);
            btn(ui, "↓", false);
            btn(ui, "↓↓", false);
        }
        if let (Some(from), Some(to)) = (sel, move_to) {
            if from != to {
                let cat = self.tag_manager_categories.remove(from);
                self.tag_manager_categories.insert(to, cat);
                // 移動したカテゴリを選択したままにする。
                self.tag_manager_selected_category = Some(to);
                self.save_tag_manager();
            }
        }
    }

    /// タグマネージャー(フェーズTM1): 左カラムのカテゴリ一覧。クリックで選択、
    /// ＋で仮名の新規カテゴリを追加、－で削除する。名前編集・重複バリデーションは
    /// まだ無い（自動採番のみなので今のところ衝突しない）。
    fn draw_tag_manager_category_list(&mut self, ui: &mut egui::Ui) {
        const ADD_BTN_W: f32 = 24.0;
        ui.horizontal(|ui| {
            let row_h = ui.available_height().min(24.0);
            let total_w = ui.available_width();
            // 見出しを左右中央に置くため、＋ボタンと同じ幅の余白を左側にも確保する。
            ui.allocate_ui_with_layout(
                egui::vec2(ADD_BTN_W, row_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |_ui| {},
            );
            ui.allocate_ui_with_layout(
                egui::vec2((total_w - ADD_BTN_W * 2.0).max(0.0), row_h),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    ui.label(i18n::t().tag_manager_category_list());
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(ADD_BTN_W, row_h),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    if ui.button("＋").clicked() {
                        let n = self.tag_manager_categories.len() + 1;
                        let idx = crate::tag_master::TagMaster::new(
                            &mut self.tag_manager_categories,
                            &mut self.tag_manager_next_tier_id,
                        )
                        .add_category(i18n::t().tag_manager_new_category_name(n), false, None);
                        self.tag_manager_selected_category = Some(idx);
                        self.tag_manager_bulk_input.clear();
                        self.save_tag_manager();
                    }
                },
            );
        });
        ui.separator();

        // 要素を持つtierが1つも無いカテゴリは、ピッカー側から呼び出せない「未成立」状態。
        // メインカテゴリ（is_main）は常に先頭に固定表示され、削除不可。
        let rows: Vec<(String, bool, bool, bool)> = self
            .tag_manager_categories
            .iter()
            .map(|c| (c.display_name(), c.tiers.iter().any(|t| t.element.is_some()), c.is_main, c.system_kind.is_some()))
            .collect();
        let mut select_idx: Option<usize> = None;
        let mut delete_idx: Option<usize> = None;
        for (i, (name, established, is_main, is_system)) in rows.iter().enumerate() {
            let selected = self.tag_manager_selected_category == Some(i);
            ui.horizontal(|ui| {
                let label = if *is_main {
                    i18n::t().tag_manager_category_label_main(name)
                } else if *established {
                    name.clone()
                } else {
                    i18n::t().tag_manager_category_label_incomplete(name)
                };
                if ui.selectable_label(selected, label).clicked() {
                    select_idx = Some(i);
                }
                if *is_main {
                    ui.add_enabled(false, egui::Button::new("－"));
                } else if *is_system {
                    // システムカテゴリは削除できない（要素の増減・名前・色は自由）。
                    ui.add_enabled(false, egui::Button::new("－")).on_disabled_hover_text(i18n::t().tag_manager_system_category_tip());
                } else if ui.small_button("－").clicked() {
                    delete_idx = Some(i);
                }
            });
        }
        if let Some(i) = select_idx {
            self.tag_manager_selected_category = Some(i);
            self.tag_manager_bulk_input.clear();
        }
        // 「－」は確認待ちにするだけで、削除は確認ダイアログのOKで行う。
        if let Some(i) = delete_idx {
            self.tag_manager_delete_confirm = Some((i, rows[i].0.clone()));
        }
        let delete_idx = self.draw_tag_category_delete_confirm(ui.ctx());
        if let Some(i) = delete_idx
            && crate::tag_master::TagMaster::new(&mut self.tag_manager_categories, &mut self.tag_manager_next_tier_id)
                .remove_category(i)
                .is_ok()
        {
            let len = self.tag_manager_categories.len();
            self.tag_manager_selected_category = match self.tag_manager_selected_category {
                Some(sel) if sel == i => {
                    if len == 0 { None } else { Some(i.min(len - 1)) }
                }
                Some(sel) if sel > i => Some(sel - 1),
                other => other,
            };
            self.tag_manager_bulk_input.clear();
            self.ensure_tag_main_nonempty();
            self.save_tag_manager();
        }
    }

    /// カテゴリ削除の確認ダイアログを描き、OKが押されたら削除するカテゴリのindexを返す。
    /// 確認待ちのカテゴリが消えた・名前が変わった（別のカテゴリになった）ときは黙って破棄する。
    fn draw_tag_category_delete_confirm(&mut self, ctx: &egui::Context) -> Option<usize> {
        use crate::confirm_dialog::{draw_confirm_dialog, ConfirmDialogSpec, ConfirmOutcome};
        let (idx, name) = self.tag_manager_delete_confirm.clone()?;
        let Some(cat) = self.tag_manager_categories.get(idx).filter(|c| c.display_name() == name) else {
            self.tag_manager_delete_confirm = None;
            return None;
        };
        let elements = cat.tiers.iter().filter(|t| t.element.is_some()).count();
        let t = i18n::t();
        let outcome = draw_confirm_dialog(
            ctx,
            ConfirmDialogSpec {
                id_salt: "tag_manager_delete_category_window",
                title: t.tag_manager_delete_category_title(),
                ok_label: t.tag_manager_delete_category_ok(),
                cancel_label: t.favorite_dialog_cancel(),
                foreground: true,
            },
            |ui| {
                ui.label(t.tag_manager_delete_category_body(&name, elements));
            },
        );
        match outcome {
            ConfirmOutcome::None => None,
            ConfirmOutcome::Cancel => {
                self.tag_manager_delete_confirm = None;
                None
            }
            ConfirmOutcome::Ok => {
                self.tag_manager_delete_confirm = None;
                // 削除は取り返しがつかないので、間隔にかかわらず直前の状態を世代に残す。
                if !self.tag_trial_active {
                    crate::tag_master_gen::snapshot_before_save(&self.config.config_root, self.tag_master_gen_keep(), true);
                }
                Some(idx)
            }
        }
    }

    /// タグマネージャー(フェーズTM2): 右カラムのtier一覧。tier番号順の固定表示
    /// （並べ替え・中間差し込みは無し）。negative側は背景色で区別。最下段の
    /// tierマスに「＋ティア追加」ボタンを持たせ、末尾に新tierを追加する。
    /// 各tier行には要素名の一覧と「＋要素」ボタン（末尾に仮名の要素を追加）。
    fn draw_tag_manager_tier_list(&mut self, ui: &mut egui::Ui, cat_idx: usize) {
        // 選択カテゴリが切り替わったら、前のカテゴリの名前編集状態は自動的に破棄する。
        if self.tag_manager_editing_category_name.is_some_and(|i| i != cat_idx) {
            self.tag_manager_editing_category_name = None;
            self.tag_manager_editing_category_buffer.clear();
        }
        // 右カラムの使える幅を、何も描く前に確定させる。eguiは折り返さない行（下の見出し行
        // など）が収まらないと親Uiのmax_rectごと右へ広げ、以降の`available_width()`が
        // 実際に見えている幅より大きくなって折返しが効かなくなるため。
        let col_w = ui.available_width();
        let cat_name = self.tag_manager_categories[cat_idx].display_name();
        let cat_is_main = self.tag_manager_categories[cat_idx].is_main;
        // 狭い幅では折り返して、そもそも溢れないようにする。
        ui.horizontal_wrapped(|ui| {
            ui.label(i18n::t().tag_manager_selected_category_label());
            if self.tag_manager_editing_category_name == Some(cat_idx) {
                let text_edit_id = ui.id().with("tag_manager_cat_name_edit");
                if self.tag_manager_editing_category_focus_pending {
                    ui.memory_mut(|m| m.request_focus(text_edit_id));
                    self.tag_manager_editing_category_focus_pending = false;
                }
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.tag_manager_editing_category_buffer)
                        .id(text_edit_id)
                        .font(egui::FontId::proportional(28.0)),
                );
                if resp.lost_focus() {
                    if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        // Escape以外でのフォーカス喪失(Enter押下・他クリック)は確定を試みる。
                        // 空文字、または他カテゴリと名前が重複する場合は変更を破棄する。
                        let text = self.tag_manager_editing_category_buffer.trim().to_string();
                        let is_dup = self
                            .tag_manager_categories
                            .iter()
                            .enumerate()
                            .any(|(i, c)| i != cat_idx && c.display_name() == text);
                        if !text.is_empty() && !is_dup {
                            self.tag_manager_categories[cat_idx].name = text;
                            self.save_tag_manager();
                        }
                    }
                    self.tag_manager_editing_category_name = None;
                    self.tag_manager_editing_category_buffer.clear();
                }
            } else {
                ui.label(egui::RichText::new(&cat_name).size(28.0).strong());
                if ui.add_enabled(!cat_is_main, egui::Button::new(i18n::t().tag_manager_edit_button())).clicked() {
                    self.tag_manager_editing_category_name = Some(cat_idx);
                    self.tag_manager_editing_category_buffer = cat_name.clone();
                    self.tag_manager_editing_category_focus_pending = true;
                }
            }
            // 単一選択/複数選択の切替。メインカテゴリは常に単一選択固定のため操作不可
            // （表示は選択済みのまま灰色化）。
            ui.add_enabled_ui(!cat_is_main, |ui| {
                let mut single = self.tag_manager_categories[cat_idx].single_select;
                let before = single;
                ui.radio_value(&mut single, false, i18n::t().tag_manager_multi_select());
                ui.radio_value(&mut single, true, i18n::t().tag_manager_single_select());
                if single != before {
                    self.tag_manager_categories[cat_idx].single_select = single;
                    self.tag_manager_bulk_input.clear();
                    self.save_tag_manager();
                }
            });
            ui.separator();
            ui.label(i18n::t().tag_manager_category_color_label());
            let mut color = self.tag_manager_categories[cat_idx].color;
            let color_resp = ui.color_edit_button_srgba(&mut color);
            if color_resp.changed() {
                self.tag_manager_categories[cat_idx].color = color;
            }
            // ドラッグ中(スライダー操作)は毎フレームchanged()が発火するため、保存は
            // ドラッグ終了／フォーカス喪失(確定)のタイミングにまとめる。
            if color_resp.drag_stopped() || color_resp.lost_focus() {
                self.save_tag_manager();
            }
            if ui.small_button(i18n::t().tag_manager_random_color()).clicked() {
                let existing: Vec<egui::Color32> = self
                    .tag_manager_categories
                    .iter()
                    .enumerate()
                    .filter(|&(i, _)| i != cat_idx)
                    .map(|(_, c)| c.color)
                    .collect();
                self.tag_manager_categories[cat_idx].color = pick_distinct_tag_color(&existing);
                self.save_tag_manager();
            }
        });
        ui.separator();

        // 複数選択カテゴリ（メインカテゴリを除く）は、tier行の個別編集ではなく
        // フラットなバッジ一覧＋一括入力欄で要素を管理する（序列・negative区別は持たない）。
        if !cat_is_main && !self.tag_manager_categories[cat_idx].single_select {
            let rect = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(col_w, ui.available_height()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                self.draw_tag_manager_flat_elements(ui, cat_idx);
            });
            return;
        }

        let cat_color = self.tag_manager_categories[cat_idx].color;
        let tier_count = self.tag_manager_categories[cat_idx].tiers.len();
        let mut start_edit: Option<usize> = None;
        let mut finish_edit: Option<usize> = None;
        let mut cancel_edit: Option<usize> = None;
        let mut remove_element_tier: Option<usize> = None;
        let mut delete_tier: Option<usize> = None;
        // 挿入位置(Vec::insertのindex)。tier1の前(先頭=0)にも挿入できるよう、
        // 「このtierの直後」ではなく絶対位置で持つ。
        let mut add_tier_at: Option<usize> = None;

        // ティア・要素の描画エリアは残り高さの90%まで使ってよい（残り10%はマージン）。
        // auto_shrinkがデフォルトtrueだと中身が少ない時にエリア自体が縮んでしまうため、
        // 常にarea_height分の枠を確保するよう明示的にfalseにする。
        let area_height = ui.available_height() * 0.9;
        egui::ScrollArea::vertical()
            .id_salt("tag_manager_tier_scroll")
            .max_height(area_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // tier1の前(tier0位置)にも挿入したいが、tier行自体の＋は「このtierの後ろに
                // 追加」の意味なので、先頭挿入専用のUIをリストの一番上に置く。
                if ui.small_button(i18n::t().tag_manager_add_tier_at_top()).clicked() {
                    add_tier_at = Some(0);
                }
                for t_idx in 0..tier_count {
                    let (tier_no, negative, element) = {
                        let tier = &self.tag_manager_categories[cat_idx].tiers[t_idx];
                        (tier.tier_no, tier.negative, tier.element.clone())
                    };
                    let bg = if negative {
                        egui::Color32::from_rgba_unmultiplied(150, 40, 40, 130)
                    } else {
                        egui::Color32::from_rgba_unmultiplied(40, 120, 60, 110)
                    };
                    egui::Frame::default()
                        .fill(bg)
                        .inner_margin(6.0)
                        .corner_radius(4.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let prefix = if negative {
                                    format!("neg-tier{tier_no}")
                                } else {
                                    format!("tier{tier_no}")
                                };
                                // neg-プレフィックス有無で幅がズレないよう、ラベル部分を
                                // 固定幅セルにして揃える。
                                ui.add_sized(
                                    egui::vec2(TAG_MANAGER_TIER_PREFIX_WIDTH, ui.spacing().interact_size.y),
                                    egui::Label::new(egui::RichText::new(prefix).strong()),
                                );
                                ui.separator();

                                // ティアの＋／－（tier追加・削除）を左側に先に置く。
                                if ui.small_button("＋").clicked() {
                                    // 「このtierの直後に新tierを挿入する」。中間挿入になるため、
                                    // 実際の再序列(tier_no振り直し)は後段でまとめて行う。
                                    add_tier_at = Some(t_idx + 1);
                                }
                                if ui.small_button(i18n::t().tag_manager_delete_tier()).clicked() {
                                    delete_tier = Some(t_idx);
                                }
                                ui.separator();

                                // 要素の＋／－はネームプレート化: 「－ 要素名」または「＋ (空)」を
                                // ひとかたまりで表示する。要素名は長さが不定なので、これは常に
                                // tier側のボタンより右（後ろ）に置く。
                                let has_element = element.is_some();
                                let is_editing = self.tag_manager_editing_element == Some((cat_idx, t_idx));
                                if !is_editing {
                                    if ui.small_button(if has_element { "－" } else { "＋" }).clicked() {
                                        if has_element {
                                            remove_element_tier = Some(t_idx);
                                        } else {
                                            start_edit = Some(t_idx);
                                        }
                                    }
                                }
                                if is_editing {
                                    // ダイアログは使わず、その場でテキスト入力に切り替える。
                                    // request_focus()をwidget生成"後"に呼ぶと、生成タイミングの
                                    // ズレでフォーカスが実際には入らないことがあるため、明示的な
                                    // idを使って生成"前"にmemory側へ直接request_focusしておく。
                                    let text_edit_id = ui.id().with(("tag_manager_elem_edit", t_idx));
                                    if self.tag_manager_editing_focus_pending {
                                        ui.memory_mut(|m| m.request_focus(text_edit_id));
                                        self.tag_manager_editing_focus_pending = false;
                                    }
                                    let resp = ui.add(
                                        egui::TextEdit::singleline(&mut self.tag_manager_editing_buffer)
                                            .id(text_edit_id),
                                    );
                                    // eguiはEscapeキーでフォーカスをグローバルに外す（memory側の
                                    // 処理）ため、その時点でhas_focus()は既にfalseになっている。
                                    // よってlost_focus()とEscape押下を組み合わせて判定する
                                    // （egui標準のDragValueと同じパターン）。Escなら編集前の
                                    // 状態に戻してキャンセル、それ以外(Enter押下・他クリック)は確定。
                                    if resp.lost_focus() {
                                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                            cancel_edit = Some(t_idx);
                                        } else {
                                            finish_edit = Some(t_idx);
                                        }
                                    }
                                } else {
                                    match &element {
                                        Some(el) => {
                                            // ネームプレート: カテゴリ共通色を背景にして、
                                            // タグピッカー側でカテゴリを見分けやすくする。
                                            // クリックでインライン編集モードに入る。
                                            let text_color = contrasting_text_color(cat_color);
                                            let plate = egui::Frame::default()
                                                .fill(cat_color)
                                                .inner_margin(egui::Margin::symmetric(6, 2))
                                                .corner_radius(3.0)
                                                .show(ui, |ui| {
                                                    ui.colored_label(text_color, el);
                                                });
                                            if plate.response.interact(egui::Sense::click()).clicked() {
                                                start_edit = Some(t_idx);
                                            }
                                        }
                                        None => {
                                            ui.weak(i18n::t().tag_manager_empty_element());
                                        }
                                    }
                                }
                            });
                        });
                    ui.add_space(4.0);
                }
            });

        if let Some(t_idx) = start_edit {
            let current = self.tag_manager_categories[cat_idx].tiers[t_idx]
                .element
                .clone()
                .unwrap_or_default();
            self.tag_manager_editing_element = Some((cat_idx, t_idx));
            self.tag_manager_editing_buffer = current;
            self.tag_manager_editing_focus_pending = true;
        }
        if let Some(t_idx) = finish_edit {
            let text = self.tag_manager_editing_buffer.trim().to_string();
            self.tag_manager_categories[cat_idx].tiers[t_idx].element =
                if text.is_empty() { None } else { Some(text) };
            self.tag_manager_editing_element = None;
            self.tag_manager_editing_buffer.clear();
            self.ensure_tag_main_nonempty();
            self.save_tag_manager();
        }
        if cancel_edit.is_some() {
            // elementは編集中も一切書き換えていないので、編集状態を破棄するだけで
            // 「編集前の状態に戻る」ことになる。
            self.tag_manager_editing_element = None;
            self.tag_manager_editing_buffer.clear();
        }
        if let Some(t_idx) = remove_element_tier {
            self.tag_manager_categories[cat_idx].tiers[t_idx].element = None;
            if self.tag_manager_editing_element == Some((cat_idx, t_idx)) {
                self.tag_manager_editing_element = None;
                self.tag_manager_editing_buffer.clear();
            }
            self.ensure_tag_main_nonempty();
            self.save_tag_manager();
        }
        if let Some(t_idx) = delete_tier {
            // tierは常に連番(1,2,3,...)を保つ。negativeフラグは各tierが個別に
            // 持ったままなので、削除・再採番してもポジ/ネガの割り当ては変わらない。
            crate::tag_master::TagMaster::new(&mut self.tag_manager_categories, &mut self.tag_manager_next_tier_id)
                .remove_tier(cat_idx, t_idx);
            // tierのindex構成が変わるため、編集中状態はインデックスのズレを避けて破棄する。
            self.tag_manager_editing_element = None;
            self.tag_manager_editing_buffer.clear();
            self.ensure_tag_main_nonempty();
            self.save_tag_manager();
        }
        if let Some(pos) = add_tier_at {
            let new_tier_id = self.tag_manager_next_tier_id;
            self.tag_manager_next_tier_id += 1;
            let tiers = &mut self.tag_manager_categories[cat_idx].tiers;
            let pos = pos.min(tiers.len());
            // 挿入位置の直前(無ければ直後)のtierからnegativeフラグを引き継ぐ。
            // これで先頭挿入・中間挿入のどちらでも、既存のポジ/ネガ配置と自然に馴染む。
            let negative = if pos > 0 {
                tiers[pos - 1].negative
            } else {
                tiers.first().map(|t| t.negative).unwrap_or(false)
            };
            tiers.insert(pos, TagManagerTierUi { id: new_tier_id, tier_no: 0, negative, element: None });
            // 中間挿入なので、全tierのtier_noを1から振り直す（再序列）。
            for (i, t) in tiers.iter_mut().enumerate() {
                t.tier_no = i as i32 + 1;
            }
            // 挿入でtierのindex構成が変わるため、編集中状態はズレを避けて破棄する。
            self.tag_manager_editing_element = None;
            self.tag_manager_editing_buffer.clear();
            self.save_tag_manager();
        }
    }

    /// タグマネージャー: 複数選択カテゴリ（メインカテゴリを除く）向けの要素編集UI。
    /// tier行のような序列・negative区別は持たず、要素をフラットなバッジ一覧として
    /// 並べ、各バッジの×クリックで即削除する。上部の一括入力欄にカンマ区切りで
    /// 複数要素名を入力しEnter確定すると、既存要素を残したまま末尾に追加する。
    fn draw_tag_manager_flat_elements(&mut self, ui: &mut egui::Ui, cat_idx: usize) {
        let cat_color = self.tag_manager_categories[cat_idx].color;

        ui.horizontal(|ui| {
            ui.label(i18n::t().tag_manager_bulk_add_label());
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.tag_manager_bulk_input)
                    .desired_width(f32::INFINITY)
                    .hint_text(i18n::t().tag_manager_bulk_add_hint()),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let names = crate::tag_manager::parse_bulk_elements(&self.tag_manager_bulk_input);
                if !names.is_empty() {
                    // 手動入力は同名でも追加する（従来どおり）。
                    let mut master = crate::tag_master::TagMaster::new(
                        &mut self.tag_manager_categories,
                        &mut self.tag_manager_next_tier_id,
                    );
                    for name in names {
                        master.push_element(cat_idx, &name);
                    }
                    self.tag_manager_bulk_input.clear();
                    self.save_tag_manager();
                }
            }
        });
        ui.separator();

        let mut remove_tier: Option<usize> = None;
        let mut promote_alias_at: Option<(usize, usize)> = None;
        let area_height = ui.available_height() * 0.9;
        egui::ScrollArea::vertical()
            .id_salt("tag_manager_flat_scroll")
            .max_height(area_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let full_w = ui.available_width();
                ui.horizontal_wrapped(|ui| {
                    let elements: Vec<(usize, String)> = self.tag_manager_categories[cat_idx]
                        .tiers
                        .iter()
                        .enumerate()
                        .filter_map(|(t_idx, t)| t.element.clone().map(|name| (t_idx, name)))
                        .collect();
                    if elements.is_empty() {
                        ui.weak(i18n::t().tag_manager_no_elements_hint());
                    }
                    let text_color = contrasting_text_color(cat_color);
                    for (t_idx, name) in elements {
                        let (removed, promote) = tag_chip_removable(ui, &name, full_w, cat_color, text_color, t_idx);
                        if removed {
                            remove_tier = Some(t_idx);
                        }
                        if let Some(pos) = promote {
                            promote_alias_at = Some((t_idx, pos));
                        }
                    }
                });
            });

        if let Some((t_idx, pos)) = promote_alias_at {
            // 先頭見出しにする別名を入れ替える（要素名の並びだけが変わる。tier_id・付与済みのタグはそのまま）。
            let tier = &mut self.tag_manager_categories[cat_idx].tiers[t_idx];
            if let Some(name) = tier.element.as_deref() {
                tier.element = Some(crate::tag_master::promote_alias(name, pos));
                self.save_tag_manager();
            }
        }
        if let Some(t_idx) = remove_tier {
            crate::tag_master::TagMaster::new(&mut self.tag_manager_categories, &mut self.tag_manager_next_tier_id)
                .remove_tier(cat_idx, t_idx);
            self.ensure_tag_main_nonempty();
            self.save_tag_manager();
        }
    }

    /// タグ機能・レイアウト器: 選択中サムネイルの拡大プレビュー。
    /// `tag_preview_high_quality`がOFFなら既存のグリッド用サムネイルキャッシュ
    /// (`self.thumbnails`)をそのまま幅基準で引き伸ばして表示する。ONなら専用解像度
    /// （`TAG_PREVIEW_DECODE_EDGE`）で再生成したテクスチャを使い、無ければ生成を
    /// リクエストしつつ届くまでサムネへフォールバックする。
    /// 選択が無い／表示できる画像が無ければ何も描画しない。実際に描画した画像のrectを
    /// 返す（パレット表示中、その下部にメインタグ・属性タグ帯をオーバーラップさせるため）。
    fn draw_tag_panel_preview(&mut self, ui: &mut egui::Ui) -> Option<egui::Rect> {
        let idx = self.selected_archive_index?;
        let path = self.archives.get(idx).cloned()?;

        let tex: egui::TextureHandle = if self.tag_preview_high_quality {
            let matched = self
                .tag_preview_texture
                .as_ref()
                .filter(|(p, _)| *p == path)
                .map(|(_, t)| t.clone());
            match matched {
                Some(t) => t,
                None => {
                    if self.tag_preview_ready_to_request(ui.ctx(), &path) {
                        self.request_tag_preview(&path);
                    }
                    self.thumbnails.get(&path)?.clone()
                }
            }
        } else {
            self.thumbnails.get(&path)?.clone()
        };

        let tex_size = tex.size_vec2();
        if tex_size.x <= 0.0 || tex_size.y <= 0.0 {
            return None;
        }
        let avail_w = ui.available_width();
        let mut scale = avail_w / tex_size.x;
        // 縦長画像でタグ部内へ突き抜けないよう高さをキャップする。キャップにかかった
        // 場合は横幅がパネル幅より狭くなるが、拡大はせず中央寄せのまま留める。
        if tex_size.y * scale > TAG_PANEL_PREVIEW_MAX_HEIGHT {
            scale = TAG_PANEL_PREVIEW_MAX_HEIGHT / tex_size.y;
        }
        let target_size = tex_size * scale;
        let tex_id = tex.id();
        let mut drawn_rect = None;
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(target_size, egui::Sense::hover());
            ui.painter().image(
                tex_id,
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
            drawn_rect = Some(rect);
        });
        drawn_rect
    }

    /// 高画質プレビューの生成を、今リクエストしてよいか。選択が一定時間（`TAG_PREVIEW_DEBOUNCE`）続き、
    /// アーカイブを開く処理中でなく、ページ読み等のディスク読みが静かなときだけ true。
    /// 満たさないときは、満たす頃に再描画を予約する（待つ間はグリッド用サムネで代用される）。
    fn tag_preview_ready_to_request(&mut self, ctx: &egui::Context, path: &std::path::Path) -> bool {
        if self.tag_preview_pending.as_deref() == Some(path) {
            return false;
        }
        let since = match &self.tag_preview_want {
            Some((p, t)) if p.as_path() == path => *t,
            _ => {
                let now = std::time::Instant::now();
                self.tag_preview_want = Some((path.to_path_buf(), now));
                now
            }
        };
        let waited = since.elapsed();
        if waited < TAG_PREVIEW_DEBOUNCE {
            ctx.request_repaint_after(TAG_PREVIEW_DEBOUNCE - waited);
            return false;
        }
        if self.pending_open.is_some() || !crate::cache::foreground_io_quiet_for(TAG_PREVIEW_FG_QUIET) {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
            return false;
        }
        true
    }

    /// タグパネル高画質プレビュー: 専用解像度（`TAG_PREVIEW_DECODE_EDGE`）で1件だけ
    /// 生成をリクエストする。`db: None`でDB永続化はしない（グリッド用キャッシュを
    /// 汚さない）。既に同じパスでpending中／生成済みなら何もしない。
    fn request_tag_preview(&mut self, path: &std::path::Path) {
        if self.tag_preview_pending.as_deref() == Some(path) {
            return;
        }
        let selection = path.parent().and_then(|dir| {
            let filename = path.file_name()?.to_str()?;
            self.spread_db.as_ref().and_then(|db| {
                crate::spread_state::read_thumbnail_selection(db, dir, filename)
            })
        });
        if self.thumb_req_tx.try_send(ThumbRequest {
            archive_path: path.to_path_buf(),
            db: None,
            is_raw_file: self.raw_image_files.contains(path),
            thumbnail_selection: selection,
            requested_edge: TAG_PREVIEW_DECODE_EDGE,
            requested_filter: self.config.thumb_filter,
            generation_token: None,
            session_id: self.thumb_session.load(std::sync::atomic::Ordering::Acquire),
            is_tag_preview: true,
        }).is_ok() {
            self.tag_preview_pending = Some(path.to_path_buf());
        }
    }

    fn draw_folder_panel(&mut self, ui: &mut egui::Ui) {
        // タブボタンのカーソルリングは FocusPane::FolderTabBar にいる間だけ表示する
        // （タブそのものが独立したフォーカス位置。左右キーでの切替は
        // handle_folder_tab_bar_keys が担う）。
        let tab_bar_focused = self.focused_pane == FocusPane::FolderTabBar;
        let help_on = self.help_enabled;
        ui.horizontal(|ui| {
            let fav_resp = ui.selectable_label(self.folder_pane_tab == FolderPaneTab::Favorites, i18n::t().folder_tab_favorites());
            if tab_bar_focused && self.folder_pane_tab == FolderPaneTab::Favorites { draw_cursor_ring(ui, fav_resp.rect); }
            help_tip(&fav_resp, help_on, &i18n::t().help_tab_favorites());
            if fav_resp.clicked() {
                self.switch_folder_tab(FolderPaneTab::Favorites);
                self.focused_pane = FocusPane::FavoriteTab;
            }
            let real_resp = ui.selectable_label(self.folder_pane_tab == FolderPaneTab::RealTree, i18n::t().folder_tab_real());
            if tab_bar_focused && self.folder_pane_tab == FolderPaneTab::RealTree { draw_cursor_ring(ui, real_resp.rect); }
            help_tip(&real_resp, help_on, &i18n::t().help_tab_real());
            if real_resp.clicked() {
                self.switch_folder_tab(FolderPaneTab::RealTree);
                self.focused_pane = FocusPane::TreeTab;
            }
            let search_resp = ui.selectable_label(self.folder_pane_tab == FolderPaneTab::Search, i18n::t().folder_tab_search());
            if tab_bar_focused && self.folder_pane_tab == FolderPaneTab::Search { draw_cursor_ring(ui, search_resp.rect); }
            help_tip(&search_resp, help_on, &i18n::t().help_tab_search());
            if search_resp.clicked() {
                self.switch_folder_tab(FolderPaneTab::Search);
                self.focused_pane = FocusPane::SearchForm;
                self.search_form_focus = self.search_form.mode.first_field();
                self.search_form_focus_request = true;
            }
        });
        // 2行目（固定）: 仮想フォルダタブ
        ui.horizontal(|ui| {
            let virt_resp = ui.selectable_label(self.folder_pane_tab == FolderPaneTab::VirtualFolders, i18n::t().folder_tab_virtual());
            if tab_bar_focused && self.folder_pane_tab == FolderPaneTab::VirtualFolders { draw_cursor_ring(ui, virt_resp.rect); }
            help_tip(&virt_resp, help_on, &i18n::t().help_tab_virtual());
            if virt_resp.clicked() {
                self.switch_folder_tab(FolderPaneTab::VirtualFolders);
                self.focused_pane = FocusPane::FolderTabBar;
            }
            let tag_search_resp = ui.selectable_label(self.folder_pane_tab == FolderPaneTab::TagSearch, i18n::t().folder_tab_tag_search());
            if tab_bar_focused && self.folder_pane_tab == FolderPaneTab::TagSearch { draw_cursor_ring(ui, tag_search_resp.rect); }
            help_tip(&tag_search_resp, help_on, &i18n::t().help_tab_tag_search());
            if tag_search_resp.clicked() {
                self.switch_folder_tab(FolderPaneTab::TagSearch);
                self.focused_pane = FocusPane::FolderTabBar;
            }
        });
        ui.separator();

        match self.folder_pane_tab {
            FolderPaneTab::RealTree => self.draw_real_tree_panel(ui),
            FolderPaneTab::Favorites => self.draw_favorites_pane(ui),
            FolderPaneTab::Search => self.draw_search_left_pane(ui),
            FolderPaneTab::VirtualFolders => {
                let pane_rect = ui.available_rect_before_wrap();
                self.draw_virtual_folder_pane(ui);
                self.paint_pane_border(ui, pane_rect, false);
            }
            FolderPaneTab::TagSearch => self.draw_tag_search_left_pane(ui),
        }
    }

    fn draw_real_tree_panel(&mut self, ui: &mut egui::Ui) {
        // 下部に確保する高さ（ドライブ数に応じて可変）
        let drive_rows = self.drives.len() as f32;
        let bottom_h = (drive_rows * 24.0 + 44.0).min(200.0); // heading+sep+rows
        let top_h = (ui.available_height() - bottom_h - 8.0).max(40.0);

        // ── 上部: ディレクトリツリー ──
        let mut tree_action = TreeAction::None;
        // 自動追従が現在地までの展開を完了した直後の1フレームだけ、対象ノードへスクロールする。
        // 消費できたら親側のフラグも下ろす（ノードがフィルタ等でまだ描画されなければ次フレームに持ち越す）。
        let mut scroll_pending = self.tree_autofocus_scroll_pending;
        // ツリー領域の全面を先に右クリック対象にしておく。行はこの上に描かれるので行が優先され、
        // 行のない余白への右クリックだけがここに届く（余白では「ソート条件設定」だけが有効）。
        let tree_bg = ui.interact(
            egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), top_h)),
            ui.id().with("real_tree_bg"),
            egui::Sense::click(),
        );
        // 赤マーカーの基準: 検索タブのツリーは検索の基点を選ぶ道具なので、PWDではなく基点に付ける
        // （PWD=viewing_dir自体は書き換えない）。
        let marker_dir = if self.folder_pane_tab == FolderPaneTab::Search {
            self.search_form.base_dir.clone()
        } else {
            self.viewing_dir.clone()
        };
        egui::ScrollArea::both()
            .id_salt("folder_scroll")
            .max_height(top_h)
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
                show_tree_node(
                    ui,
                    &self.tree_root.clone(),
                    0,
                    &marker_dir,
                    &self.tree_cursor,
                    self.focused_pane == FocusPane::TreeTab,
                    &self.tree_expanded,
                    &self.tree_children,
                    self.show_hidden,
                    self.real_tree_menu(),
                    &mut tree_action,
                    &mut scroll_pending,
                );
            });
        if !scroll_pending {
            self.tree_autofocus_scroll_pending = false;
        }
        let real_menu = self.real_tree_menu();
        if real_menu.any() {
            tree_bg.context_menu(|ui| real_tree_context_menu(ui, None, real_menu, &mut tree_action));
        }

        match tree_action {
            TreeAction::None => {}
            TreeAction::ToggleExpand(path) => {
                if self.tree_expanded.contains(&path) {
                    self.tree_expanded.remove(&path);
                } else {
                    self.tree_expanded.insert(path.clone());
                    if !self.tree_children.contains_key(&path) {
                        // バックグラウンドでサブディレクトリを取得
                        self.tree_scan_pending = Some(TreeScanPending {
                            path: path.clone(),
                            rx: dir::spawn_scan_subdirs(path, {
                                let c = self.egui_ctx.clone();
                                move || c.request_repaint()
                            }),
                        });
                    }
                }
            }
            TreeAction::AddToVirtual(path) => self.open_virtual_dest_picker(path),
            TreeAction::SortSetting => self.open_tree_sort_dialog(super::tree_sort_ui::TreeSortTarget::Real),
            TreeAction::Navigate(path) | TreeAction::DoubleClick(path) => {
                self.focused_pane = FocusPane::TreeTab;
                self.tree_cursor = Some(path.clone());
                // 検索タブ内のツリーは検索条件の基点ディレクトリ選択ツールであり、
                // 実ナビゲーション（current_dir変更・実スキャン）は行わない。
                if self.folder_pane_tab == FolderPaneTab::Search {
                    self.set_search_base_dir(path);
                } else {
                    self.navigate_to(path, DirectoryNavigationSource::Tree);
                }
            }
        }

        ui.separator();

        // ── 下部: ドライブ選択 ──
        let drives_focused = self.focused_pane == FocusPane::Drives;
        ui.scope(|ui| {
            if drives_focused {
                ui.visuals_mut().override_text_color = Some(ui.visuals().selection.bg_fill);
            }
            ui.small(i18n::t().drives());
        });
        egui::ScrollArea::vertical()
            .id_salt("drive_scroll")
            .auto_shrink([false, true])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
                let drives: Vec<_> = self.drives
                    .iter()
                    .map(|d| (d.label.clone(), d.path.clone()))
                    .collect();
                for (label, path) in drives {
                    let selected = self.tree_root == path;
                    let is_cursor = drives_focused && self.drive_cursor.as_ref() == Some(&path);
                    let resp = ui.selectable_label(selected, &label);
                    if is_cursor { draw_cursor_ring(ui, resp.rect); }
                    if resp.clicked() {
                        self.focused_pane = FocusPane::Drives;
                        self.drive_cursor = Some(path.clone());
                        if self.folder_pane_tab == FolderPaneTab::Search {
                            self.set_search_base_drive(path);
                        } else {
                            self.navigate_to_drive(path);
                        }
                    }
                }
            });
    }

    fn draw_central_panel(&mut self, ui: &mut egui::Ui) {
        // タグ検索タブ: 有効タグが無い間はガイドだけ出す。1つ以上あれば通常の一覧表示。
        if self.folder_pane_tab == FolderPaneTab::TagSearch && self.tag_search_enabled.is_empty() {
            self.draw_tag_search_central(ui);
            return;
        }
        // 検索タブ選択中のみアイテムペインを縦割りにする（左: ツリー+ドライブ固定幅、右: 従来の中身）。
        // [Phase A] レイアウトのモック確認用: ツリー/ドライブは実ツリーと表示・状態を共有しており、
        // クリック時の動作もまだ実ナビゲーションのまま（検索基点への分離はPhase Bで対応）。
        // 新モードでは基点フォルダを使わないので、ツリー/ドライブは出さず、全幅を一覧に使う。
        if self.folder_pane_tab == FolderPaneTab::Search && !self.search_tree_hidden() {
            const TREE_PANE_WIDTH: f32 = 200.0;
            // ui.horizontal + ui.vertical のネストだと子の available_height() が
            // 正しく伝播しない（egui挙動）ため、両ペインとも allocate_ui_with_layout で
            // 明示的にサイズを渡す（draw_real_tree_panel と同じ方式）。
            let avail_h = ui.available_height();
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(TREE_PANE_WIDTH, avail_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| self.draw_real_tree_panel(ui),
                );
                ui.separator();
                let remain_w = ui.available_width();
                ui.allocate_ui_with_layout(
                    egui::vec2(remain_w, avail_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| self.draw_central_panel_content(ui),
                );
            });
            return;
        }
        // 仮想フォルダタブ: 左端に伸縮グリップ。展張すると実ツリー（タイトル付き）を差し込む。
        if self.folder_pane_tab == FolderPaneTab::VirtualFolders {
            const GRIP_PANE_WIDTH: f32 = 14.0;
            const REAL_PANE_WIDTH: f32 = 200.0;
            let avail_h = ui.available_height();
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(GRIP_PANE_WIDTH, avail_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| self.draw_virtual_grip(ui, avail_h),
                );
                if self.virtual_real_pane_open() {
                    ui.allocate_ui_with_layout(
                        egui::vec2(REAL_PANE_WIDTH, avail_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            let pane_rect = ui.available_rect_before_wrap();
                            ui.label(egui::RichText::new(i18n::t().virtual_real_tree_title()).strong());
                            ui.separator();
                            self.draw_real_tree_panel(ui);
                            self.paint_pane_border(ui, pane_rect, true);
                        },
                    );
                    ui.separator();
                }
                let remain_w = ui.available_width();
                ui.allocate_ui_with_layout(
                    egui::vec2(remain_w, avail_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| self.draw_central_panel_content(ui),
                );
            });
            return;
        }
        self.draw_central_panel_content(ui);
    }

    /// パス行左端の表示モード切替: `[カード] [▼リストS] [x]ホバー時サムネ表示`。選択中のモードはハイライト。
    /// リストボタンだけ押すたびにサイズが循環する（S→M→L→サムネ無し）。
    /// 描画は `draw_archive_grid`（カード）と `list_view.rs`（リスト・一覧）。モードは全タブ共通で保存される。
    fn draw_view_mode_buttons(&mut self, ui: &mut egui::Ui) {
        use super::view_mode::{ListSize, ViewMode};
        let t = i18n::t();
        // サムネ無しはサイズ表記なしの「▼リスト」。
        let size_label = |size: ListSize| match size {
            ListSize::S => "S",
            ListSize::M => "M",
            ListSize::L => "L",
            ListSize::NoThumb => "",
        };
        let list_label = t.view_mode_list_label(size_label(self.view_mode.list_size));
        // リストボタンの幅は全ラベルの最長に合わせて固定し、サイズ循環でパスがずれないようにする。
        let list_w = {
            let font = egui::TextStyle::Button.resolve(ui.style());
            let color = ui.visuals().text_color();
            let widest = [ListSize::S, ListSize::M, ListSize::L, ListSize::NoThumb]
                .into_iter()
                .map(|size| ui.painter().layout_no_wrap(t.view_mode_list_label(size_label(size)), font.clone(), color).size().x)
                .fold(0.0_f32, f32::max);
            widest + ui.spacing().button_padding.x * 2.0
        };
        let mode = self.view_mode.mode;
        // 「消した組」ウィンドウはリスト表示の設定（S/M/L/サムネ無し・ホバー）に従うので、開いている間はカードを選べない。
        let card_btn = egui::Button::new(t.view_mode_card_label()).selected(mode == ViewMode::Card);
        if ui.add_enabled(self.dismissed_window.is_none(), card_btn).clicked() {
            self.view_mode.select_card();
        }
        // add_sized は高さ0指定で独自に縦位置を決めて他のボタンとずれるため、min_size で幅だけ確保する。
        let list_btn = egui::Button::new(list_label).min_size(egui::vec2(list_w, 0.0)).selected(mode == ViewMode::List);
        if ui.add(list_btn).clicked() {
            self.view_mode.press_list();
        }
        let detail_btn = egui::Button::new(t.view_mode_detail_label()).selected(mode == ViewMode::Detail);
        if ui.add_enabled(self.dismissed_window.is_none(), detail_btn).clicked() {
            self.view_mode.select_detail();
            self.persist_state();
        }
        // ホバー時サムネ表示。ポップアップはリストだけなので、カード・詳細中は押せない表示にする（値は保持）。
        ui.add_enabled(
            mode == ViewMode::List,
            egui::Checkbox::new(&mut self.view_mode.hover_popup, t.view_mode_hover_popup_label()),
        );
        // 【モック】似ている画像の類似度しきい値。「？」を出す下限(%)。
        let before = self.sim_threshold_pct;
        ui.label(t.sim_threshold_label()).on_hover_text(t.sim_threshold_hint());
        let r_sim = egui::ComboBox::from_id_salt("sim_threshold_pct")
            .width(52.0)
            .selected_text(format!("{}%", self.sim_threshold_pct))
            .show_ui(ui, |ui| {
                for pct in super::dup_marker_ui::SIM_PCT_CHOICES {
                    ui.selectable_value(&mut self.sim_threshold_pct, pct, format!("{pct}%"));
                }
            });
        r_sim.response.on_hover_text(t.sim_threshold_hint());
        if self.sim_threshold_pct != before {
            self.rebuild_look_alike();
            // 「重複」見出しの並びは類似も含むので、しきい値が変わったら並べ直す（絞り込みも作り直される）。
            if self.dup_sort {
                self.resort_keeping_selection_always();
            } else {
                self.recompute_filter();
            }
            self.persist_state();
        }
        // ★/訪問回数の編集ロック。表示が変わったら自動でロックに戻す（解除中だけ背景をオレンジにして目立たせる）。
        self.sync_list_edit_lock();
        let unlocked = self.list_edit_lock.is_unlocked();
        let mut lock_btn = egui::Button::new(t.list_edit_lock_label(unlocked));
        if unlocked {
            lock_btn = lock_btn.fill(egui::Color32::from_rgb(235, 140, 40));
        }
        let lock_resp = ui
            .add_enabled(mode == ViewMode::List, lock_btn)
            .on_hover_text(t.list_edit_lock_hint());
        if lock_resp.clicked() && self.list_edit_lock.toggle() {
            self.finish_list_edit();
        }
        ui.separator();
    }

    fn draw_central_panel_content(&mut self, ui: &mut egui::Ui) {
        // お気に入り/検索タブ中は実ディレクトリ由来の表示（パス・サマリー）を出さない。
        // cd_summary はワーカーが非同期で書き込むため、状態クリアではなく描画側でゲートする。
        let in_favorites_ui = self.folder_pane_tab == FolderPaneTab::Favorites
            || self.viewing_favorites.is_some();
        let in_search_ui = self.folder_pane_tab == FolderPaneTab::Search
            || self.viewing_search.is_some();

        let covered_w = if self.tag_panel_open { self.tag_panel_width } else { PANEL_TAB_WIDTH };
        self.draw_similar_banner(ui, covered_w);

        // パス行: 左端に表示モード切替、その右にパス（モード切替の分だけ右へ寄る）。
        ui.horizontal(|ui| {
        self.draw_view_mode_buttons(ui);
        if let Some(idx) = self.viewing_search {
            let label = self.search_history.get(idx).map(|e| e.label.clone()).unwrap_or_default();
            ui.label(label);
        } else if self.viewing_similar.is_some() {
            self.draw_similar_header(ui);
        } else if self.folder_pane_tab == FolderPaneTab::TagSearch {
            ui.label(self.tag_search_header());
        } else {
            match self.viewing_favorites {
                Some(FavoriteSelection::Unsorted) => {
                    ui.label(i18n::t().favorite_view_header_unsorted());
                }
                Some(FavoriteSelection::Folder(id)) => {
                    let name = self
                        .favorite_folders
                        .iter()
                        .find(|f| f.id == id)
                        .map(|f| f.name.clone())
                        .unwrap_or_default();
                    ui.label(i18n::t().favorite_view_header_folder(&name));
                }
                _ if in_favorites_ui || in_search_ui => {
                    ui.label("");
                }
                _ => {
                    if let Some(text) = self.virtual_header_text() {
                        ui.label(text);
                    } else {
                        ui.label(self.current_dir.display().to_string());
                    }
                }
            }
        }
        });

        // 選択ファイルの詳細行（更新日時・サイズ・名前）。リスト・一覧は行自体が同じ情報を持つので出さない。
        if self.view_mode.mode == super::view_mode::ViewMode::Card
            && let Some((mtime, size_bytes)) = &self.selected_archive_meta
        {
            let filename = self.selected_archive_index
                .and_then(|idx| self.archives.get(idx))
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("");
            ui.separator();
            let mb = *size_bytes as f64 / (1024.0 * 1024.0);
            let date_str = format_mtime(*mtime, &self.card_date_format, i18n::t());
            ui.label(i18n::t().file_info(&date_str, mb, filename));
        }

        ui.separator();

        {
            // ローディング中は 0.5秒経過後に表示（短いアクセスのチラツキ防止）。実ディレクトリの結果を
            // 受け取らない表示（検索タブなど）では出さない（保留中のスキャンが「読み込み中」に見えるため）。
            let is_loading = self.scan_loading_visible();

            const FILTER_BAR_H: f32 = 28.0;
            let content_h = (ui.available_height() - FILTER_BAR_H).max(0.0);
            // 表示元の目印: 実ツリー選択=青 / 仮想フォルダ選択=緑（2px外枠）
            const BORDER_W: f32 = 2.0;
            let border_color = self.card_border_color();
            // 外枠がある時は中身を枠幅+1px内側へ寄せ、右端のスクロールバーが枠に潰されないようにする
            let inset = if border_color.is_some() { BORDER_W as i8 + 1 } else { 0 };
            let grid_out = ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), content_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::Frame::NONE.inner_margin(egui::Margin::same(inset)).show(ui, |ui| {
                        if is_loading {
                            ui.centered_and_justified(|ui| {
                                ui.label(i18n::t().loading());
                            });
                        } else {
                            self.draw_archive_grid(ui);
                        }
                    });
                },
            );
            if let Some(color) = border_color {
                ui.painter().rect_stroke(
                    grid_out.response.rect,
                    0.0,
                    egui::Stroke::new(BORDER_W, color),
                    egui::StrokeKind::Inside,
                );
            }
            self.draw_filter_bar(ui);
        }
    }

    /// サムネグリッド最下部のフィルタ行:
    /// `filter: [☑][文字列........] │ score filter [☑][==▾][★4.0▾]` ＋ 右端に少し空白。
    /// 文字列フィルタと評価フィルタはそれぞれチェックボックスで一括ON/OFFし、AND結合する。
    fn draw_filter_bar(&mut self, ui: &mut egui::Ui) {
        // 評価フィルタ群（縦線・チェック・比較・★）と右端の空白ぶん。文字列欄はこの残りを使う。
        const RATING_GROUP_W: f32 = 290.0;
        // 重複フィルタ群（縦線・「重複」・「サムネ類似」・「消去済」・「↩」）のぶん。
        const DUP_GROUP_W: f32 = 270.0;
        const RIGHT_GAP: f32 = 5.0;
        let help_on = self.help_enabled;
        let help_text = i18n::t().help_filter_text();
        let help_score = i18n::t().help_filter_score();
        // タグパネルは最下段まで覆うフローティングなので、右端のスコアフィルタが
        // 真下に潜らないよう、この行の右端をパネル幅ぶん左へ寄せる（グリッド側の
        // 列数計算と同じ除外幅）。削った分は文字列欄の desired_width で吸収する
        // （Uiの最大幅を縮める方式は効かなかったため、幅を直接計算で差し引く）。
        let tag_panel_w = if self.tag_panel_open { self.tag_panel_width } else { PANEL_TAB_WIDTH };
        ui.separator();
        ui.horizontal(|ui| {
            let r_label = ui.label(i18n::t().explorer_filter_label());
            help_tip(&r_label, help_on, &help_text);
            let r_check = ui.checkbox(&mut self.filter_enabled, "");
            help_tip(&r_check, help_on, &help_text);
            let mut changed = r_check.changed();
            let filter_focused = self.focused_pane == FocusPane::Filter;
            let resp = ui.add_enabled(
                self.filter_enabled,
                egui::TextEdit::singleline(&mut self.filter_text)
                    .hint_text(i18n::t().explorer_filter_hint())
                    .desired_width((ui.available_width() - tag_panel_w - RATING_GROUP_W - DUP_GROUP_W).max(60.0)),
            );
            help_tip(&resp, help_on, &help_text);
            if resp.clicked() {
                self.focused_pane = FocusPane::Filter;
            }
            if filter_focused {
                if !resp.has_focus() {
                    resp.request_focus();
                }
                draw_cursor_ring(ui, resp.rect);
            }
            if resp.changed() {
                changed = true;
            }

            // ── 評価フィルタ（縦線で文字列フィルタと区切る）──
            ui.separator();
            let r_score_label = ui.label("score filter");
            help_tip(&r_score_label, help_on, &help_score);
            let r_score_check = ui.checkbox(&mut self.rating_filter.enabled, "");
            help_tip(&r_score_check, help_on, &help_score);
            if r_score_check.changed() {
                changed = true;
            }
            ui.add_enabled_ui(self.rating_filter.enabled, |ui| {
                let r_cmp = egui::ComboBox::from_id_salt("rating_filter_cmp")
                    .width(56.0)
                    .selected_text(self.rating_filter.cmp.label())
                    .show_ui(ui, |ui| {
                        for cmp in crate::rating_filter::RatingCmp::ALL {
                            if ui
                                .selectable_value(&mut self.rating_filter.cmp, cmp, cmp.label())
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
                help_tip(&r_cmp.response, help_on, &help_score);
                let r_threshold = egui::ComboBox::from_id_salt("rating_filter_threshold")
                    .width(72.0)
                    .selected_text(crate::rating_filter::star_label(self.rating_filter.threshold_half))
                    .show_ui(ui, |ui| {
                        for half in crate::rating_filter::THRESHOLD_CHOICES {
                            if ui
                                .selectable_value(
                                    &mut self.rating_filter.threshold_half,
                                    half,
                                    crate::rating_filter::star_label(half),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
                help_tip(&r_threshold.response, help_on, &help_score);
            });

            // ── 重複フィルタ（通常のフォルダ表示でだけ働く。お気に入り・検索の横断一覧では絞り込まない）──
            ui.separator();
            let t = i18n::t();
            // 並びは「重複」「サムネ類似」「消去済」「↩（消した組の一覧）」。入口を右端に置く。
            let r_dup = ui.checkbox(&mut self.dup_filter, t.dup_filter_label()).on_hover_text(t.dup_filter_hint());
            let r_sim_filter =
                ui.checkbox(&mut self.sim_filter, t.sim_filter_label()).on_hover_text(t.sim_filter_hint());
            let r_dismissed = ui
                .checkbox(&mut self.dup_show_dismissed, t.dup_show_dismissed_label())
                .on_hover_text(t.dup_show_dismissed_hint());
            if r_dismissed.changed() {
                // 似ている画像ビューを開いている間は、消した組の行の出し入れも反映する。
                self.rebuild_look_alike();
            }
            if r_dup.changed() || r_dismissed.changed() {
                // 消去済みの表示は並びにも効くので、並びごと作り直す。
                if self.dup_sort && r_dismissed.changed() {
                    self.finish_sort_change();
                } else {
                    changed = true;
                }
            }
            if r_sim_filter.changed() {
                changed = true;
            }
            // 消した組の一覧ウィンドウを開閉する入口。
            let (entry_rect, entry_resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
            let entry_hovered = entry_resp.hovered() || self.dismissed_window.is_some();
            super::dup_marker_ui::paint_restore_icon(
                ui.painter(),
                egui::Rect::from_center_size(entry_rect.center(), egui::vec2(16.0, 16.0)),
                entry_hovered,
            );
            if entry_resp.on_hover_text(t.dismissed_window_entry_tip()).clicked() {
                self.toggle_dismissed_window();
            }
            ui.add_space(RIGHT_GAP);

            if changed {
                self.return_anchor = None;
                self.recompute_filter();
                // 絞り込み・解除で並びの位置がずれるので、セレクターが見える位置へ追従させる。
                if let Some(idx) = self.selected_archive_index
                    && self.reveal_archive(idx)
                {
                    ui.ctx().request_repaint();
                }
            }
        });
    }

    /// 評価帯用の評価・訪問記録を返す。キャッシュに無ければDBから遅延取得して覚える
    /// （お気に入り・検索結果などの横断一覧のカード用。None = レコード不在）。
    pub(super) fn archive_rating_of(&mut self, path: &std::path::Path) -> Option<crate::spread_state::ArchiveRating> {
        if let Some(cached) = self.archive_rating_cache.get(path) {
            return *cached;
        }
        let loaded = self.spread_db.as_ref().and_then(|db| {
            let dir = path.parent()?;
            let name = path.file_name()?.to_str()?;
            crate::spread_state::read_archive_rating(db, dir, name)
        });
        self.archive_rating_cache.insert(path.to_path_buf(), loaded);
        loaded
    }

    /// グリッドの統一カーソルを指定エントリへ移動し、アーカイブ選択状態（選択枠・
    /// ファイル情報）を追従させる。Tab着地時の初期カーソル設定などで使う。
    pub(super) fn set_grid_cursor(&mut self, entry: GridEntry) {
        match &entry {
            GridEntry::Archive(idx) => {
                self.selected_archive_index = Some(*idx);
                self.selected_archive_meta = self.archives.get(*idx)
                    .and_then(|p| std::fs::metadata(p).ok())
                    .map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len()));
            }
            GridEntry::Up(_) | GridEntry::Subdir(_)
            | GridEntry::VirtualUp(_) | GridEntry::VirtualSubdir(_) => {
                self.selected_archive_index = None;
                self.selected_archive_meta = None;
            }
        }
        self.grid_cursor = Some(entry);
    }

    /// グリッド先頭の「↑」とサブフォルダカードの並び（↑ → 名前順のサブフォルダ）。
    /// キーボード移動用の grid_entries() と描画の draw_archive_grid の共通の情報源で、
    /// 並び替え・絞り込み条件はここだけで持つ。
    /// お気に入り/検索結果の横断一覧は実フォルダのナビゲーション概念が無い平坦な一覧
    /// （階層概念を持ち込まない契約）のため、「↑」・サブフォルダは一切出さない。
    fn folder_grid_entries(&self) -> Vec<GridEntry> {
        let mut out = Vec::new();
        if self.viewing_favorites.is_some()
            || self.viewing_search.is_some()
            || self.viewing_similar.is_some()
            || self.folder_pane_tab == FolderPaneTab::TagSearch
        {
            return out;
        }
        // 仮想ノード経由の表示: フォルダカードと「↑」は仮想ツリーが正（実サブフォルダは出さない）
        if let Some(id) = self.viewing_virtual_node {
            return self.virtual_folder_grid_entries(id);
        }
        // ツリー側のルート（ドライブ/ホーム/ネットワーク共有の選択に連動）を天井にする。
        // mount::up_target 単体だと「ホーム」ドライブのような疑似ルートを知らず、
        // ホーム配下を素通りしてツリーが表示しない領域まで昇れてしまうため。
        let up_target = if self.current_dir == self.tree_root {
            None
        } else {
            crate::fs::mount::up_target(&self.current_dir)
        };
        if let Some(parent) = up_target {
            out.push(GridEntry::Up(parent));
        }

        let show_hidden = self.show_hidden;
        let visible_subdirs: Vec<PathBuf> = self.subdirs.iter()
            .filter(|p| {
                show_hidden || !p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with('.'))
            })
            .cloned()
            .collect();
        // ファイルカードと同じソートキー・昇降に従う（サイズは名前順、日付は更新日時）
        let sorted_subdirs = super::folder_sort::sort_folders(visible_subdirs, self.sort_key, self.sort_ascending, |p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            (name, self.subdir_mtimes.get(p).copied())
        });
        out.extend(sorted_subdirs.into_iter().map(GridEntry::Subdir));
        out
    }

    /// サムネグリッドで実際に描画される「↑・サブフォルダ・アーカイブ」の並び順。
    /// キーボードカーソルの移動対象になる。↑・サブフォルダ部分は draw_archive_grid と
    /// folder_grid_entries() を共有している。
    pub(super) fn grid_entries(&self) -> Vec<GridEntry> {
        // 検索タブを開いた直後、まだ検索結果を選択していない間はアイテムペインを全クリアする
        // （draw_archive_grid側の早期リターンと対にする）。
        if self.folder_pane_tab == FolderPaneTab::Search && self.viewing_search.is_none() {
            return Vec::new();
        }
        let mut out = self.folder_grid_entries();
        out.extend(self.filtered_indices.iter().map(|&idx| GridEntry::Archive(idx)));
        out
    }

    /// フォルダカードの中身（背景・フォルダアイコン・後方カットのラベル・1秒ホバーのツールチップ）。
    /// 実サブフォルダ（Subdir）と仮想フォルダ（VirtualSubdir）で共通。`tooltip` は1秒ホバーで出す全文
    /// （実サブフォルダは名前、仮想フォルダは名前＋実パス）。`hover_key` はホバー計時の識別用。
    pub(super) fn draw_folder_card_face(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        response: &egui::Response,
        cell_w: f32,
        cell_h: f32,
        full_name: &str,
        tooltip: &str,
        hover_key: &PathBuf,
    ) {
        let label_h = (cell_h * 0.16).clamp(12.0, 28.0);
        let icon_rect = egui::Rect::from_min_size(
            rect.min,
            egui::vec2(cell_w, cell_h - label_h),
        );
        ui.painter().rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
        nav_icons::draw_folder_icon(ui.painter(), icon_rect, nav_icons::NAV_ICON_COLOR);

        let font_id = egui::FontId::proportional((cell_h * 0.075).clamp(9.0, 18.0));
        let label = nav_icons::truncate_to_width(ui, full_name, font_id.clone(), cell_w * 0.92);
        ui.painter().text(
            egui::pos2(rect.center().x, rect.max.y - label_h / 2.0),
            egui::Align2::CENTER_CENTER,
            &label,
            font_id,
            ui.visuals().text_color(),
        );

        // 1秒ホバー救済: 後方カットで読めなくなった分をツールチップで全表示
        if response.hovered() {
            let now = std::time::Instant::now();
            let past_delay = match &self.folder_label_hover {
                Some((p, since)) if p == hover_key => {
                    now.duration_since(*since).as_secs_f32() >= 1.0
                }
                _ => {
                    self.folder_label_hover = Some((hover_key.clone(), now));
                    false
                }
            };
            if past_delay {
                response.show_tooltip_text(tooltip);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            }
        } else if matches!(&self.folder_label_hover, Some((p, _)) if p == hover_key) {
            self.folder_label_hover = None;
        }
    }

    /// アーカイブ1件のサムネを `rect` へ描く（生成済みならレターボックス付きで画像、未生成なら灰色の
    /// プレースホルダ）。表示要求の登録・優先度付け・未生成時の生成要求もここで行う。
    /// カード・リスト・一覧のサムネ表示で共通に使う。呼び出し側は `ui.is_rect_visible(rect)` を確認済みであること。
    pub(super) fn paint_archive_thumbnail(&mut self, ui: &mut egui::Ui, rect: egui::Rect, path: &PathBuf) {
        self.thumb_display_requested.insert(path.clone());
        if path.parent().is_some_and(|parent| parent == self.current_dir)
            && self.folder_pane_tab.shows_real_dir()
        {
            self.prioritize_thumbnail_path(path);
        }
        if let Some(tex) = self.thumbnails.get(path) {
            let letterbox_color = if ui.visuals().dark_mode {
                egui::Color32::BLACK
            } else {
                egui::Color32::WHITE
            };
            ui.painter().rect_filled(rect, 4.0, letterbox_color);
            let img_rect = fit_rect_contain(rect, tex.size_vec2());
            ui.painter().image(
                tex.id(),
                img_rect,
                egui::Rect::from_min_max(
                    egui::pos2(0.0, 0.0),
                    egui::pos2(1.0, 1.0),
                ),
                egui::Color32::WHITE,
            );
        } else {
            ui.painter().rect_filled(
                rect,
                4.0,
                egui::Color32::from_gray(60),
            );
            self.request_visible_thumbnail(path);
        }
        // 設定変更で旧形式になったテクスチャは、旧サムネを見せたまま、新形式を作り直して差し替える。
        if self.thumb_stale_textures.contains(path) {
            self.request_visible_thumbnail(path);
        }
    }

    /// 一覧に並んだアーカイブ1件の操作（クリック選択・Ctrl/Shiftの複数選択・ダブルクリックで開く・
    /// 右クリックメニュー）。`real_idx` が対象（`archives` のインデックス）、`i` はその `filtered_indices` 上の位置、
    /// `response` はそのセルの応答。Shiftの範囲選択は表示順（`filtered_indices`）で決める。
    /// 全件のパスを持たずに呼べるので、リストの仮想スクロール（見えている行だけ呼ぶ）でも使える。
    /// カード・リスト・一覧で共通に使う。
    pub(super) fn handle_archive_interaction(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        real_idx: usize,
        i: usize,
    ) {
        // リストの「ファイラー」ボタンを押したときは、選択や起動ではなくファイラーで開く。
        if self.try_click_reveal(ui, response, real_idx) {
            return;
        }
        // リストの「実フォルダ」アイコンを押したときは、選択や起動ではなく、そのファイルの場所をフォルダタブで開く。
        if self.try_click_goto(ui, response, real_idx) {
            return;
        }
        // リストの「詳細」アイコンを押したときは、選択や起動ではなく詳細ウィンドウを開く。
        if self.try_click_detail(ui, response, real_idx) {
            return;
        }
        // 編集の解除中に＋－を押したときは、選択や起動ではなく値を動かす。
        if self.try_click_edit(ui, response, real_idx) {
            return;
        }
        // 重複マーカーのアイコンを押したときは、選択や起動ではなくポップアップを開く。
        if self.try_open_marker_popup(ui, response, real_idx) {
            return;
        }
        let path_owned = self.archives[real_idx].clone();
        let path = &path_owned;
        let is_raw = self.raw_image_files.contains(path);
        if response.clicked() {
            // 選択枠は描画後に状態が変わるので、次の入力を待たず即座に描き直す。
            ui.ctx().request_repaint();
            // カーソルを動かす前に、いまフォルダ（「↑」・サブフォルダ）に乗っているかを控える（Shiftの始点用）。
            let cursor_on_folder = matches!(
                self.grid_cursor,
                Some(GridEntry::Up(_) | GridEntry::Subdir(_) | GridEntry::VirtualUp(_) | GridEntry::VirtualSubdir(_))
            );
            self.focused_pane = FocusPane::Grid;
            self.grid_cursor = Some(GridEntry::Archive(real_idx));
            let modifiers = ui.input(|i| i.modifiers);
            if modifiers.command {
                // Ctrl(Cmd)+クリック: トグル追加/除外（規則は selection.rs）
                super::selection::toggle(&mut self.multi_selected, &mut self.selected_archive_index, real_idx);
                self.select_anchor = Some(real_idx);
                self.selected_archive_meta = None;
            } else if modifiers.shift {
                // Shift+クリック: 起点からの範囲選択（規則は selection.rs）。カーソルがフォルダにあるときは、
                // 始点を最も近い有効な行（先頭のファイル）に置き換え、以後の範囲もそこを起点にする。
                let start = super::selection::shift_start(
                    self.select_anchor,
                    cursor_on_folder,
                    self.filtered_indices.first().copied(),
                );
                self.multi_selected = super::selection::shift_range(&self.filtered_indices, start, i);
                if cursor_on_folder {
                    self.select_anchor = start;
                }
                self.selected_archive_index = Some(real_idx);
                self.selected_archive_meta = None;
            } else if is_raw && self.selected_archive_index == Some(real_idx) && self.multi_selected.is_empty() {
                // 生ファイル: 選択済み状態のシングルクリックで開く
                if self.network_gate(path) {
                    self.open_viewer(ViewerState::new_raw(path.clone(), self.viewer_slots, self.config.default_slot));
                }
            } else {
                self.multi_selected.clear();
                self.select_anchor = Some(real_idx);
                self.selected_archive_index = Some(real_idx);
                self.selected_archive_meta = std::fs::metadata(path)
                    .ok()
                    .map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len()));
            }
        }
        if response.double_clicked() && !is_raw {
            if self.invalid_archives.contains(path) {
                let name = truncate_filename(path);
                self.set_toast(i18n::t().invalid_zip(&name));
            } else if !self.network_gate(path) {
                // トースト表示・再チェックは network_gate 内で処理済み。
            } else {
                // メモリ見積もりゲート・ViewerState構築は非同期化済み
                // （進捗オーバーレイ経由。完了後の後始末は poll_pending_open が行う）。
                self.start_archive_open(path.clone());
            }
        }

        // 右クリックメニュー: 複数選択中はホバー位置を無視し選択集合全体を対象にする。
        // 未選択（単一）時はこのセルのファイル1件のみを対象にする。
        // ソート条件/しおり保存/見開き設定の3項目は、右クリックの瞬間に対象外
        // （ディレクトリ・単品生画像ファイル・無効アーカイブ）を除外した後の件数が
        // 0ならトーストのみ表示してメニューにその3項目を出さない（お気に入り詳細設定・
        // フォルダを開くは対象外の概念が無いため無条件に出す）。
        if response.secondary_clicked() {
            self.cache_key_menu(path);
            let raw_targets: Vec<PathBuf> = if !self.multi_selected.is_empty() {
                self.multi_selected.iter().filter_map(|&idx| self.archives.get(idx).cloned()).collect()
            } else {
                vec![path.clone()]
            };
            if self.filter_bulk_setting_targets(raw_targets).is_empty() {
                self.set_toast(i18n::t().bulk_setting_no_target_toast());
            }
        }
        response.context_menu(|ui| {
            let raw_targets: Vec<PathBuf> = if !self.multi_selected.is_empty() {
                self.multi_selected.iter().filter_map(|&idx| self.archives.get(idx).cloned()).collect()
            } else {
                vec![path.clone()]
            };
            let filtered_targets = self.filter_bulk_setting_targets(raw_targets.clone());

            // テーマ見出し（太字・クリック不可）で項目を分ける。テーマ間は区切り線。
            crate::ui_widgets::menu_theme_heading(ui, i18n::t().menu_theme_file_settings());
            crate::ui_widgets::menu_theme_items(ui, |ui| {
                if !self.multi_selected.is_empty() {
                    let count = self.multi_selected.len();
                    let r_item = ui.button(i18n::t().favorite_detail_menu_bulk(count));
                    help_tip_auto(&r_item, &i18n::t().help_card_favorite());
                    if r_item.clicked() {
                        self.open_favorite_detail_dialog_for_paths(raw_targets.clone());
                        ui.close();
                    }
                    if !filtered_targets.is_empty() {
                        let fcount = filtered_targets.len();
                        let r_item = ui.button(i18n::t().sort_condition_menu_bulk(fcount));
                        help_tip_auto(&r_item, &i18n::t().help_card_sort());
                        if r_item.clicked() {
                            self.open_sort_condition_dialog_for_paths(filtered_targets.clone());
                            ui.close();
                        }
                        let r_item = ui.button(i18n::t().bookmark_setting_menu_bulk(fcount));
                        help_tip_auto(&r_item, &i18n::t().help_card_bookmark());
                        if r_item.clicked() {
                            self.open_bookmark_setting_dialog_for_paths(filtered_targets.clone());
                            ui.close();
                        }
                        let r_item = ui.button(i18n::t().spread_setting_menu_bulk(fcount));
                        help_tip_auto(&r_item, &i18n::t().help_card_spread());
                        if r_item.clicked() {
                            self.open_spread_setting_dialog_for_paths(filtered_targets.clone());
                            ui.close();
                        }
                        let r_item = ui.button(i18n::t().rating_setting_menu_bulk(fcount));
                        help_tip_auto(&r_item, &i18n::t().help_card_rating());
                        if r_item.clicked() {
                            self.open_rating_setting_dialog_for_paths(filtered_targets.clone());
                            ui.close();
                        }
                    }
                } else {
                    let r_item = ui.button(i18n::t().favorite_detail_menu());
                    help_tip_auto(&r_item, &i18n::t().help_card_favorite());
                    if r_item.clicked() {
                        self.open_favorite_detail_dialog_for_paths(raw_targets.clone());
                        ui.close();
                    }
                    if !filtered_targets.is_empty() {
                        let r_item = ui.button(i18n::t().sort_condition_menu());
                        help_tip_auto(&r_item, &i18n::t().help_card_sort());
                        if r_item.clicked() {
                            self.open_sort_condition_dialog_for_paths(filtered_targets.clone());
                            ui.close();
                        }
                        let r_item = ui.button(i18n::t().bookmark_setting_menu());
                        help_tip_auto(&r_item, &i18n::t().help_card_bookmark());
                        if r_item.clicked() {
                            self.open_bookmark_setting_dialog_for_paths(filtered_targets.clone());
                            ui.close();
                        }
                        let r_item = ui.button(i18n::t().spread_setting_menu());
                        help_tip_auto(&r_item, &i18n::t().help_card_spread());
                        if r_item.clicked() {
                            self.open_spread_setting_dialog_for_paths(filtered_targets.clone());
                            ui.close();
                        }
                        let r_item = ui.button(i18n::t().rating_setting_menu());
                        help_tip_auto(&r_item, &i18n::t().help_card_rating());
                        if r_item.clicked() {
                            self.open_rating_setting_dialog_for_paths(filtered_targets.clone());
                            ui.close();
                        }
                    }
                }
            });

            ui.separator();
            crate::ui_widgets::menu_theme_heading(ui, i18n::t().menu_theme_search());
            crate::ui_widgets::menu_theme_items(ui, |ui| {
                self.draw_key_search_menu(ui, path);
            });
            ui.separator();
            crate::ui_widgets::menu_theme_heading(ui, i18n::t().menu_theme_os_file_manager());
            crate::ui_widgets::menu_theme_items(ui, |ui| {
                self.draw_reveal_menu_item(ui, path);
                if self.folder_pane_tab.shows_real_dir() {
                    let r_item = ui.button(i18n::t().explorer_open_folder_menu());
                    help_tip_auto(&r_item, &i18n::t().help_card_open_folder());
                    if r_item.clicked() {
                        if let Some(dir) = &self.viewing_dir {
                            crate::translate::open_in_file_manager(dir);
                        }
                        ui.close();
                    }
                } else {
                    // お気に入り/検索の横断一覧は「現在のフォルダ」を持たないので、カードごとの親フォルダを開く。
                    // 複数選択中・ネットワークパス・親が存在しない場合はグレー（存在確認はメニューを開いている間だけ）。
                    let parent = path.parent().filter(|d| {
                        self.multi_selected.is_empty()
                            && crate::fs::mount::network_mount_root(d).is_none()
                            && d.is_dir()
                    });
                    let r_item = ui.add_enabled(
                        parent.is_some(),
                        egui::Button::new(i18n::t().explorer_open_parent_folder_menu()),
                    );
                    help_tip_auto(&r_item, &i18n::t().help_open_parent_folder());
                    if r_item.clicked() {
                        if let Some(dir) = parent {
                            crate::translate::open_in_file_manager(dir);
                        }
                        ui.close();
                    }
                }
            });

            ui.separator();
            crate::ui_widgets::menu_theme_heading(ui, i18n::t().menu_theme_tag_learning());
            crate::ui_widgets::menu_theme_items(ui, |ui| {
                self.draw_tag_learn_menu_item(ui, path);
            });

            // お気に入りタブ: 開けなくなったお気に入りの再紐付け・整理（relink_ui.rs）
            if self.folder_pane_tab == FolderPaneTab::Favorites {
                ui.separator();
                crate::ui_widgets::menu_theme_heading(ui, i18n::t().menu_theme_favorite_manage());
                crate::ui_widgets::menu_theme_items(ui, |ui| {
                    let ghosts = self.relink_ghost_ids(&raw_targets);
                    let r_item = ui.add_enabled(
                        !ghosts.is_empty(),
                        egui::Button::new(i18n::t().relink_menu()),
                    );
                    help_tip_auto(&r_item, &i18n::t().help_relink());
                    if r_item.clicked() {
                        self.open_relink_picker(ghosts);
                        ui.close();
                    }
                    let r_item = ui.button(i18n::t().favorite_unset_menu());
                    help_tip_auto(&r_item, &i18n::t().help_favorite_unset());
                    if r_item.clicked() {
                        self.request_unset_favorites(raw_targets.clone());
                        ui.close();
                    }
                });
            }

            // 計測フィクスチャー（設定→デバッグのゲートがONの間だけ。perf_fixture_ui.rs）
            self.draw_perf_fixture_menu(ui);
        });
    }

    /// フォルダのクリック後の、範囲選択まわりの更新（規則は selection.rs）。実フォルダ・仮想フォルダで共通。
    /// フォルダは複数選択の対象外。Shift+クリックなら、最も近い有効な行（先頭のファイル）をクリックしたものとして
    /// 範囲選択する。それ以外のクリックで選択が空になったときは、古い起点を捨てる
    /// （見えない起点から次の範囲が引かれないように）。
    /// `prev_selected` は、フォルダ用に単一選択を消す前の `selected_archive_index`。
    pub(super) fn after_folder_click(&mut self, ui: &egui::Ui, prev_selected: Option<usize>) {
        if ui.input(|i| i.modifiers.shift) {
            let live = super::selection::live_anchor(self.select_anchor, &self.multi_selected, prev_selected);
            if let Some((multi, anchor)) = super::selection::shift_click_folder(&self.filtered_indices, live) {
                self.multi_selected = multi;
                self.select_anchor = Some(anchor);
            }
        } else if self.multi_selected.is_empty() {
            self.select_anchor = None;
        }
    }

    /// 実フォルダ（「↑」・サブフォルダ）のセル/行の共通の後処理（カーソルリング・クリック選択・
    /// 右クリックメニュー）。ダブルクリックされたら true（開く処理は呼び出し側）。カードとリストで共通。
    pub(super) fn finish_real_folder_cell(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        response: &egui::Response,
        entry: GridEntry,
        dir: &PathBuf,
        grid_focused: bool,
    ) -> bool {
        if grid_focused && self.grid_cursor.as_ref() == Some(&entry) {
            draw_cursor_ring(ui, rect);
        }
        if response.clicked() {
            let prev_selected = self.selected_archive_index;
            self.focused_pane = FocusPane::Grid;
            self.grid_cursor = Some(entry);
            self.selected_archive_index = None;
            self.selected_archive_meta = None;
            self.after_folder_click(ui, prev_selected);
        }
        response.context_menu(|ui| {
            crate::ui_widgets::menu_theme_heading(ui, i18n::t().menu_theme_os_file_manager());
            crate::ui_widgets::menu_theme_items(ui, |ui| {
                let r_item = ui.button(i18n::t().explorer_open_folder_menu());
                help_tip_auto(&r_item, &i18n::t().help_card_open_folder());
                if r_item.clicked() {
                    if let Some(dir) = &self.viewing_dir {
                        crate::translate::open_in_file_manager(dir);
                    }
                    ui.close();
                }
                // このセル自身のフォルダ（「↑」は親フォルダ）が対象の項目
                this_folder_menu_items(ui, dir);
            });
        });
        response.double_clicked()
    }

    fn draw_archive_grid(&mut self, ui: &mut egui::Ui) {
        // 検索タブを開いた瞬間、まだどの検索結果も選択していない間は実ディレクトリの中身が
        // 一瞬見えてしまう（archivesは前の表示のまま残っている）。理想は切替と同時に
        // アイテムペインが全クリアされることなので、ここで早期リターンする。
        if self.folder_pane_tab == FolderPaneTab::Search && self.viewing_search.is_none() {
            let grid_focused = self.focused_pane == FocusPane::Grid;
            ui.centered_and_justified(|ui| {
                let resp = ui.weak(i18n::t().search_select_result_hint());
                // Gridにフォーカスがある間は視覚的な手がかりが他に何もないため、
                // ヒントテキスト自体にカーソルリングを出す（往復に見えるちらつき対策）。
                if grid_focused {
                    draw_cursor_ring(ui, resp.rect);
                }
            });
            return;
        }

        // 詳細モードは専用の描画（カード1行の帯＋3ペイン。detail_mode.rs）。下のグリッドの計算は通らない。
        if self.view_mode.mode == super::view_mode::ViewMode::Detail {
            self.draw_detail_mode(ui);
            return;
        }
        self.leave_detail_mode_if_needed();

        let folder_entries = self.folder_grid_entries();
        let cell_h = self.config.thumb_size as f32;
        let cell_w = (cell_h / std::f32::consts::SQRT_2).round();
        const GAP: f32 = 8.0;
        // CentralPanelは常にフル幅を使う（タグパネルはその上に浮くフローティング
        // オーバーレイなので、egui側のレイアウト幅には反映されない）。列数計算だけ
        // タグパネル分の幅を自前で差し引き、パネル下に列が隠れないようにする。
        let tag_panel_w = if self.tag_panel_open { self.tag_panel_width } else { PANEL_TAB_WIDTH };
        let avail_w = (ui.available_width() - tag_panel_w).max(1.0);
        // タグパネル分の余白は「はみ出しても実害のないウィンドウ端の余白」ではなく
        // 越えてはいけない境界なので、半端な余白を切り上げて1列多く詰め込む丸め処理は
        // 行わない（切り上げるとタグパネル領域にカードがはみ出し、クリックが
        // 効かなくなる不具合があった）。常に切り捨て。
        // リスト・一覧は1列（キーボードの上下移動はこの列数で動く）。
        let list_mode = self.view_mode.mode != super::view_mode::ViewMode::Card;
        let cols = if list_mode { 1 } else { (((avail_w + GAP) / (cell_w + GAP)).floor() as usize).max(1) };
        self.explorer_cols = cols;
        self.apply_pending_reveal();

        // 列数が変わったフレームでは、見ていた位置（選択カード、無ければ上端の行）を保つように
        // オフセットを決め直す。ScrollAreaへ渡す前に適用する。
        let grid_total = folder_entries.len() + self.filtered_indices.len();
        // 表示の形（カード↔リスト・リストのサイズ・サムネ設定）が変わったフレームでは、見ていた位置を保つ
        // ようにオフセットを決め直す（layout_anchor.rs）。列数だけが変わる補正は下の grid_anchor が担う。
        let geometry = if list_mode {
            let row_h = self.list_metrics().row_h;
            super::layout_anchor::Geometry { cols: 1, item_h: row_h, pitch: row_h + super::list_view::ROW_GAP, is_list: true }
        } else {
            super::layout_anchor::Geometry { cols, item_h: cell_h, pitch: cell_h + GAP, is_list: false }
        };
        let layout_changed = match &self.layout_snapshot {
            Some(prev) => {
                if let Some(offset) = super::layout_anchor::compensated_offset(prev, &geometry, grid_total) {
                    self.explorer_scroll_offset = offset;
                }
                super::layout_anchor::needs_compensation(&prev.geometry, &geometry)
            }
            None => false,
        };
        // リストは grid_anchor の対象外。形が変わったフレームのカードも、上で補正済みなので二重にしない。
        if !list_mode
            && !layout_changed
            && let Some(offset) = self.grid_anchor.begin_frame(cols, self.explorer_scroll_offset, cell_h, grid_total)
        {
            self.explorer_scroll_offset = offset;
        }

        // リストの列見出しは、縦スクロールの外（本体の上）に固定で置く。
        if list_mode {
            self.draw_list_header(ui, avail_w);
        }

        // ScrollAreaをタグパネル分だけ右を削った矩形に閉じ込める。フル幅のままだと縦スクロール
        // バー（ScrollAreaの右端）がFloatingのタグパネルの真下に潜って見えなくなる。
        let scroll_rect = egui::Rect::from_min_size(
            ui.cursor().min,
            egui::vec2(avail_w, ui.available_height()),
        );
        let output = ui.scope_builder(egui::UiBuilder::new().max_rect(scroll_rect), |ui| {
        // リスト・一覧は列が多く横にあふれうるので縦横スクロール。カードは従来どおり縦のみ。
        (if list_mode { egui::ScrollArea::both() } else { egui::ScrollArea::vertical() })
                // アイテム上または空白を左ドラッグして一覧をスクロールできるようにする。
                // セル側はSense::click()のままなので、短いクリックの選択/開く操作は維持される。
                .scroll_source(egui::scroll_area::ScrollSource::ALL)
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .vertical_scroll_offset(self.explorer_scroll_offset)
                .show(ui, |ui| {
            // 一覧領域の全面（カードの隙間・行末・グリッド下）を先に右クリック対象にしておく。
            // カードはこの上に描かれるのでカード上の右クリックはカード側が優先され、
            // カードの無い余白への右クリックだけがここに届く。
            // 縦スクロールのclip_rectは横方向が親UIのままで、検索/仮想タブでは左のツリーペインまで
            // 含んでしまいクリックを奪うため、グリッド自身の領域（scroll_rect）で切る。
            let grid_bg = ui.interact(
                ui.clip_rect().intersect(scroll_rect),
                ui.id().with("archive_grid_bg"),
                egui::Sense::click(),
            );
            // リスト・一覧は専用の描画で行を並べる。下のグリッドは空のまま通す（背景メニューやスクロールの後処理を共有するため）。
            let list_nav = if list_mode { self.draw_archive_list(ui, &folder_entries, scroll_rect) } else { None };
            let grid_response = egui::Grid::new("archive_grid")
                .num_columns(cols)
                .spacing([GAP, GAP])
                .show(ui, |ui| {
                    if list_mode {
                        return None;
                    }
                    let mut cell_index: usize = 0;
                    let mut pending_navigate: Option<GridNav> = None;
                    let grid_focused = self.focused_pane == FocusPane::Grid;

                    // 並び順: ↑（先頭・非ソート・ルートで非表示）→ フォルダ群 → 通常のarchivesグリッド。
                    // ↑・フォルダ群の中身と順序は folder_grid_entries()（キーボード移動と共通）が決める。
                    for entry in &folder_entries {
                        if let GridEntry::Up(parent) = entry {
                            let (rect, response) = ui.allocate_exact_size(
                                egui::vec2(cell_w, cell_h),
                                egui::Sense::click(),
                            );
                            if ui.is_rect_visible(rect) {
                                ui.painter().rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
                                nav_icons::draw_up_icon(ui.painter(), rect, nav_icons::NAV_ICON_COLOR);
                            }
                            if self.finish_real_folder_cell(ui, rect, &response, GridEntry::Up(parent.clone()), parent, grid_focused) {
                                pending_navigate = Some(GridNav::Real(parent.clone()));
                            }
                            cell_index += 1;
                            if cell_index % cols == 0 {
                                ui.end_row();
                            }
                        }

                        if let GridEntry::Subdir(dir_path) = entry {
                            let (rect, response) = ui.allocate_exact_size(
                                egui::vec2(cell_w, cell_h),
                                egui::Sense::click(),
                            );
                            if ui.is_rect_visible(rect) {
                                let full_name = dir_path.file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("")
                                    .to_string();
                                self.draw_folder_card_face(ui, rect, &response, cell_w, cell_h, &full_name, &full_name, dir_path);
                            }
                            if self.finish_real_folder_cell(ui, rect, &response, GridEntry::Subdir(dir_path.clone()), dir_path, grid_focused) {
                                pending_navigate = Some(GridNav::Real(dir_path.clone()));
                            }
                            cell_index += 1;
                            if cell_index % cols == 0 {
                                ui.end_row();
                            }
                        }

                        // 仮想ノード経由の表示: 「↑」・フォルダカードは仮想ノードのid で識別する
                        if let GridEntry::VirtualUp(target) = entry {
                            if self.draw_virtual_up_card(ui, cell_w, cell_h, *target, grid_focused) {
                                pending_navigate = Some(GridNav::Virtual(*target));
                            }
                            cell_index += 1;
                            if cell_index % cols == 0 {
                                ui.end_row();
                            }
                        }
                        if let GridEntry::VirtualSubdir(node_id) = entry {
                            if self.draw_virtual_folder_card(ui, cell_w, cell_h, *node_id, grid_focused) {
                                pending_navigate = Some(GridNav::Virtual(*node_id));
                            }
                            cell_index += 1;
                            if cell_index % cols == 0 {
                                ui.end_row();
                            }
                        }
                    }

                    // フィルタ適用中は filtered_indices（archives へのインデックス）のみ描画対象にする
                    let visible: Vec<(usize, PathBuf)> = self.filtered_indices.iter()
                        .map(|&idx| (idx, self.archives[idx].clone()))
                        .collect();
                    // バックグラウンド先読み（[[update_thumbnail_lookahead]]）に渡す可視範囲
                    let mut visible_order_range: Option<(usize, usize)> = None;
                    for (i, (real_idx, path)) in visible.iter().enumerate() {
                        let real_idx = *real_idx;
                        let is_selected = super::selection::is_selected(
                            &self.multi_selected,
                            self.selected_archive_index,
                            real_idx,
                        );
                        let (rect, response) = ui.allocate_exact_size(
                            egui::vec2(cell_w, cell_h),
                            egui::Sense::click(),
                        );

                        if ui.is_rect_visible(rect) {
                            visible_order_range = Some(match visible_order_range {
                                Some((lo, hi)) => (lo.min(i), hi.max(i)),
                                None => (i, i),
                            });
                            self.paint_archive_thumbnail(ui, rect, path);

                            // ファイルID解決待ち（新規・移動直後）は、サムネ中央に「ファイル検証中」を重ねる。
                            // 解決が済むと外れ、移動していれば評価等が引き継がれた表示に差し替わる。
                            if self.identity_verifying.contains(path) {
                                let painter = ui.painter();
                                painter.rect_filled(rect, 4.0, egui::Color32::from_black_alpha(90));
                                let galley = painter.layout_no_wrap(
                                    i18n::t().card_verifying().to_owned(),
                                    egui::FontId::proportional(13.0),
                                    egui::Color32::WHITE,
                                );
                                let pill = egui::Rect::from_center_size(
                                    rect.center(),
                                    galley.size() + egui::vec2(16.0, 8.0),
                                );
                                painter.rect_filled(pill, 6.0, egui::Color32::from_black_alpha(170));
                                painter.galley(
                                    pill.center() - galley.size() / 2.0,
                                    galley,
                                    egui::Color32::WHITE,
                                );
                            }

                            // ── カード下部の情報オーバーレイ帯（ファイル名 / 更新日時 / サイズ）──
                            // 画像の上に半透明帯を重ねる。マーカー描画より前に置くことで、
                            // マーカー（赤×・お気に入り等）は帯の上に出る（重なりは許容）。
                            // 帯は「情報行（0..=3）＋評価行（0..=2, info2）」を上から順に積む。
                            // カスタム書式が有効なら、従来方式の帯は出さず、カスタム帯だけを描く
                            // （従来方式の描画コードは無変更。n_lines を0にして素通りさせる）。
                            let custom_band: Option<Vec<crate::card_band::Item>> = self.card_band.render_items().map(|i| i.to_vec());
                            if let Some(items) = &custom_band {
                                self.paint_custom_card_band(ui, &response, rect, path, cell_h, items);
                            }
                            let info_lines = self.card_info_mode.line_count();
                            let rating_lines = self.card_rating_mode.line_count();
                            let n_lines = if custom_band.is_some() { 0 } else { info_lines + rating_lines };
                            if n_lines > 0 {
                                // 可視カードぶんだけメタデータを遅延取得（失敗時は次フレーム再試行）
                                if info_lines > 0
                                    && !self.archive_meta_cache.contains_key(path)
                                    && let Ok(md) = std::fs::metadata(path)
                                {
                                    let mt = md.modified().unwrap_or(std::time::UNIX_EPOCH);
                                    self.archive_meta_cache.insert(path.clone(), (mt, md.len()));
                                }

                                let style = self.card_info_style;
                                let line_px = (cell_h * (style.text_size / 200.0))
                                    .clamp(9.0, style.text_size);
                                let row_h = line_px * 1.35;
                                let info_h = n_lines as f32 * row_h + 4.0;
                                let info_rect = egui::Rect::from_min_max(
                                    egui::pos2(rect.min.x, rect.max.y - info_h),
                                    rect.max,
                                );
                                ui.painter().rect_filled(info_rect, 0.0, style.band_color);

                                let meta = self.archive_meta_cache.get(path).copied();
                                let mut lines: Vec<String> = Vec::with_capacity(info_lines);
                                if info_lines >= 1 {
                                    lines.push(
                                        path.file_name()
                                            .and_then(|s| s.to_str())
                                            .unwrap_or("")
                                            .to_string(),
                                    );
                                }
                                if info_lines >= 2 {
                                    lines.push(
                                        meta.map(|(mt, _)| format_mtime(mt, &self.card_date_format, i18n::t()))
                                            .unwrap_or_default(),
                                    );
                                }
                                if info_lines >= 3 {
                                    lines.push(meta.map(|(_, sz)| humanize_size(sz)).unwrap_or_default());
                                }

                                // ホバー横スクロール状態の更新（帯幅を超えた行だけ後でスクロールさせる）
                                let hovered = response.hovered();
                                if hovered {
                                    let fresh = !matches!(
                                        &self.card_info_hover,
                                        Some((p, _)) if p == path
                                    );
                                    if fresh {
                                        self.card_info_hover =
                                            Some((path.clone(), std::time::Instant::now()));
                                    }
                                } else if matches!(&self.card_info_hover, Some((p, _)) if p == path) {
                                    self.card_info_hover = None;
                                }
                                let scroll_t = if hovered {
                                    self.card_info_hover
                                        .as_ref()
                                        .filter(|(p, _)| p == path)
                                        .map(|(_, t)| t.elapsed().as_secs_f32())
                                } else {
                                    None
                                };

                                let font = egui::FontId::proportional(line_px);
                                const PAD: f32 = 4.0;
                                let avail_w = (info_rect.width() - PAD * 2.0).max(1.0);
                                let band_painter = ui.painter_at(info_rect);
                                let mut any_overflow = false;
                                for (i, text) in lines.iter().enumerate() {
                                    if text.is_empty() {
                                        continue;
                                    }
                                    let galley = band_painter.layout_no_wrap(
                                        text.clone(),
                                        font.clone(),
                                        style.text_color,
                                    );
                                    let over = galley.size().x - avail_w;
                                    let y = info_rect.min.y + 2.0 + i as f32 * row_h;
                                    let x_off = if over > 0.0 {
                                        any_overflow = true;
                                        match scroll_t {
                                            Some(t) => {
                                                // 両端に0.6秒ずつ静止し、その間を一定速で往復
                                                let speed = 42.0_f32; // px/sec
                                                let travel = (over / speed).max(0.05);
                                                let hold = 0.6_f32;
                                                let period = (travel + hold) * 2.0;
                                                let ph = t % period;
                                                let d = if ph < hold {
                                                    0.0
                                                } else if ph < hold + travel {
                                                    (ph - hold) / travel
                                                } else if ph < hold + travel + hold {
                                                    1.0
                                                } else {
                                                    1.0 - (ph - hold - travel - hold) / travel
                                                };
                                                -over * d
                                            }
                                            None => 0.0,
                                        }
                                    } else {
                                        0.0
                                    };
                                    band_painter.galley(
                                        egui::pos2(info_rect.min.x + PAD + x_off, y),
                                        galley,
                                        style.text_color,
                                    );
                                }

                                // ── 評価行（info2）: 情報行の下に、各行を中央寄せで積む ──
                                if rating_lines > 0 {
                                    let is_raw = self.raw_image_files.contains(path);
                                    let rating = self.archive_rating_of(path);
                                    let center_x = info_rect.center().x;
                                    let mut row = info_lines;
                                    let row_center_y = |row: usize| {
                                        info_rect.min.y + 2.0 + row as f32 * row_h + row_h / 2.0
                                    };
                                    let center_text = |row: usize, text: &str| {
                                        band_painter.text(
                                            egui::pos2(center_x, row_center_y(row)),
                                            egui::Align2::CENTER_CENTER,
                                            text,
                                            font.clone(),
                                            style.text_color,
                                        );
                                    };
                                    if self.card_rating_mode.shows_stars() {
                                        let half = rating.map_or(0, |r| r.rating_half);
                                        if is_raw {
                                            // 生画像は評価の対象外（レイアウトは揃えて「-」で無効を示す）
                                            center_text(row, "-");
                                        } else if half == 0 {
                                            center_text(row, i18n::t().rating_unrated());
                                        } else {
                                            let radius = crate::rating_overlay::fit_compact_radius(
                                                row_h * 0.45,
                                                avail_w,
                                            );
                                            crate::rating_overlay::paint_compact_stars(
                                                &band_painter,
                                                half,
                                                egui::pos2(center_x, row_center_y(row)),
                                                radius,
                                            );
                                        }
                                        row += 1;
                                    }
                                    if self.card_rating_mode.shows_visits() {
                                        let visits = rating.map_or(0, |r| r.visit_count);
                                        center_text(row, &i18n::t().visit_count_line(visits));
                                    }
                                }

                                if hovered && any_overflow {
                                    // フル再描画になるため vsync 任せにせず約30fpsへ間引く
                                    ui.ctx().request_repaint_after(
                                        std::time::Duration::from_millis(MARQUEE_FRAME_MS),
                                    );
                                }
                            }

                            // 重複マーカー: 上辺の左右中央。見えているカードの移動マーカーは「見た」印を控える。
                            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                                let icon_rect = super::dup_marker_ui::card_icon_rect(rect);
                                if self.viewing_similar.is_some() {
                                    self.paint_similar_base_mark(ui, &response, icon_rect, real_idx, path);
                                } else {
                                    self.paint_marker_icon(ui, &response, icon_rect, real_idx, name);
                                    let sim_rect = super::dup_marker_ui::card_similar_rect(rect);
                                    self.paint_similar_mock(ui, &response, sim_rect, real_idx, name);
                                }
                            }

                            // 無効ZIP・サムネデコード失敗は左上に赤Xを描画
                            let thumb_failed = self.thumb_failed.contains(path);
                            let has_error_marker =
                                self.invalid_archives.contains(path) || thumb_failed;
                            if has_error_marker {
                                let x_size = 16.0;
                                let origin = rect.min + egui::vec2(4.0, 4.0);
                                let end = origin + egui::vec2(x_size, x_size);
                                let stroke = egui::Stroke::new(2.5, egui::Color32::from_rgb(220, 50, 50));
                                ui.painter().line_segment([origin, end], stroke);
                                ui.painter().line_segment(
                                    [egui::pos2(end.x, origin.y), egui::pos2(origin.x, end.y)],
                                    stroke,
                                );
                            }
                            if thumb_failed {
                                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("?");
                                response.clone().on_hover_text(format!("{ext}デコード失敗"));
                            }

                            // お気に入りマーカー: 左上から左下に列挙（表示できる分だけ）
                            // 横断一覧表示中はフルパスキー、通常のディレクトリ表示中はファイル名キーで引く。
                            let marker_ids = self.favorite_marker_ids(path);
                            if let Some(folder_ids) = marker_ids {
                                // 赤Xが左上を使用中なら、先頭マーカーを1段下げて重なりを避ける。
                                let (marker_top, max_lines) =
                                    favorite_marker_layout(cell_h, has_error_marker);
                                let marker_font = egui::FontId::proportional(19.0);
                                // 同グリフを右下1.5pxオフセットの半透明黒で先描きして
                                // 小さめのドロップシャドウにする（サムネ地の明暗によらず視認確保）
                                let paint_marker = |pos: egui::Pos2, text: &str, color: egui::Color32| {
                                    ui.painter().text(
                                        pos + egui::vec2(1.5, 1.5),
                                        egui::Align2::LEFT_TOP,
                                        text,
                                        marker_font.clone(),
                                        egui::Color32::from_black_alpha(140),
                                    );
                                    ui.painter().text(
                                        pos,
                                        egui::Align2::LEFT_TOP,
                                        text,
                                        marker_font.clone(),
                                        color,
                                    );
                                };
                                if folder_ids.is_empty() {
                                    if max_lines > 0 {
                                        paint_marker(
                                            rect.min + egui::vec2(4.0, marker_top),
                                            "★",
                                            default_favorite_color(),
                                        );
                                    }
                                } else {
                                    for (i, id) in folder_ids.iter().take(max_lines).enumerate() {
                                        let Some(folder) = self.favorite_folders.iter().find(|f| f.id == *id) else {
                                            continue;
                                        };
                                        paint_marker(
                                            rect.min
                                                + egui::vec2(
                                                    4.0,
                                                    marker_top
                                                        + i as f32 * THUMB_MARKER_LINE_H,
                                                ),
                                            &folder.marker,
                                            rgba_u32_to_color32(folder.color_rgba),
                                        );
                                    }
                                }
                            }

                            // 保存設定マーカー: 右上から L/R・S・T の固定スロットへ配置する。
                            // 無効なスロットは詰めず、位置だけで設定種別を判別できるようにする。
                            if let Some(settings) = self.saved_archive_settings.get(path) {
                                for (slot, label) in saved_setting_marker_labels(*settings)
                                    .into_iter()
                                    .enumerate()
                                {
                                    if let Some(label) = label {
                                        paint_saved_setting_marker(ui, rect, slot, label);
                                    }
                                }
                            }

                            // ネットワークリンク切れマーカー: 右下（大元マウント単位で判定済みのもののみ）
                            if let Some(root) = self.network_mount_root_cached(path)
                                && self.network_unreachable_mounts.contains(&root)
                            {
                                let mark_size = 16.0;
                                let origin = egui::pos2(
                                    rect.max.x - mark_size - 4.0,
                                    rect.max.y - mark_size - 4.0,
                                );
                                ui.painter().text(
                                    origin,
                                    egui::Align2::LEFT_TOP,
                                    "⚠",
                                    egui::FontId::proportional(14.0),
                                    egui::Color32::from_rgb(220, 160, 40),
                                );
                            }

                            // 類似ファイル一覧の入口のファイルは、色を重ねて枠も付ける（他と見分けるため）
                            if self.is_similar_entry(path) {
                                let color = super::list_view::similar_entry_color();
                                ui.painter().rect_filled(rect, 0.0, color.gamma_multiply(0.22));
                                ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(3.0, color), egui::StrokeKind::Inside);
                            }

                            // 類似ファイル一覧: 完全比較の結果バッジを、カード上辺の中央に置く
                            // （この一覧では重複マーカーのアイコンを出さないので、同じ場所が空く）
                            if let Some((text, color)) = self.compare_badge(path) {
                                let font = egui::FontId::proportional(12.0);
                                let galley = ui.painter().layout_no_wrap(text, font, egui::Color32::WHITE);
                                let pill = egui::Rect::from_center_size(
                                    egui::pos2(rect.center().x, rect.min.y + 4.0 + 16.0 + 4.0 + 9.0),
                                    galley.size() + egui::vec2(12.0, 4.0),
                                );
                                ui.painter().rect_filled(pill, 8.0, color);
                                ui.painter().galley(pill.center() - galley.size() / 2.0, galley, egui::Color32::WHITE);
                            }

                            // 確認の結果もう無いファイル（類似ファイル一覧）は薄くする
                            if self.is_similar_gone(path) {
                                ui.painter().rect_filled(rect, 0.0, ui.visuals().panel_fill.gamma_multiply(0.6));
                            }

                            // 選択中アイテムを枠で囲む（生ファイルは赤、ZIPは青）
                            if is_selected {
                                let is_raw = self.raw_image_files.contains(path);
                                let stroke_color = if is_raw {
                                    egui::Color32::from_rgb(220, 60, 60)
                                } else {
                                    egui::Color32::from_rgb(50, 120, 230)
                                };
                                ui.painter().rect_stroke(
                                    rect,
                                    0.0,
                                    egui::Stroke::new(2.0, stroke_color),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            if grid_focused && self.grid_cursor.as_ref() == Some(&GridEntry::Archive(real_idx)) {
                                draw_cursor_ring(ui, rect);
                            }
                        }

                        self.handle_archive_interaction(ui, &response, real_idx, i);

                        cell_index += 1;
                        if cell_index % cols == 0 {
                            ui.end_row();
                        }
                    }
                    if let Some((lo, hi)) = visible_order_range {
                        self.update_thumbnail_lookahead(lo, hi);
                    }
                    if cell_index % cols != 0 {
                        ui.end_row();
                    }
                    pending_navigate
                });
            // 余白（カードの無い領域）への右クリック: お気に入り詳細は対象カードが無いので非活性。
            // 実フォルダ/仮想フォルダのタブは一覧全体が同一の viewing_dir を指すので「フォルダを開く」を
            // 有効にする。お気に入り/検索はカードごとに実パスが違うため余白では出さない。
            let bg_open_dir = if self.folder_pane_tab.shows_real_dir() { self.viewing_dir.clone() } else { None };
            grid_bg.context_menu(|ui| {
                crate::ui_widgets::menu_theme_heading(ui, i18n::t().menu_theme_file_settings());
                crate::ui_widgets::menu_theme_items(ui, |ui| {
                    ui.add_enabled(false, egui::Button::new(i18n::t().favorite_detail_menu()));
                });
                if let Some(dir) = &bg_open_dir {
                    ui.separator();
                    crate::ui_widgets::menu_theme_heading(ui, i18n::t().menu_theme_os_file_manager());
                    crate::ui_widgets::menu_theme_items(ui, |ui| {
                        let r_item = ui.button(i18n::t().explorer_open_folder_menu());
                        help_tip_auto(&r_item, &i18n::t().help_card_open_folder());
                        if r_item.clicked() {
                            crate::translate::open_in_file_manager(dir);
                            ui.close();
                        }
                    });
                }
            });
            list_nav.or(grid_response.inner)
        })
        }).inner;
        // ユーザーの手動スクロールを読み戻してストアを更新
        self.explorer_scroll_offset = output.state.offset.y;
        // 固定の列見出しを同じだけ横にずらすため、リストの横スクロール量を覚える
        self.list_scroll_x = if list_mode { output.state.offset.x } else { 0.0 };
        self.explorer_viewport_h = output.inner_rect.height();
        // 選択（カーソル）カードの並び上の位置。入力側(cur_entry)と同じ優先順位
        let cursor_entry = self.grid_cursor.clone()
            .or_else(|| self.selected_archive_index.map(GridEntry::Archive));
        let selected_pos = cursor_entry.and_then(|e| match e {
            GridEntry::Archive(idx) => self.filtered_indices.iter().position(|&i| i == idx)
                .map(|p| folder_entries.len() + p),
            other => folder_entries.iter().position(|f| *f == other),
        });
        self.layout_snapshot = Some(super::layout_anchor::Snapshot {
            geometry,
            offset: self.explorer_scroll_offset,
            viewport_h: self.explorer_viewport_h,
            total: grid_total,
            selected: selected_pos,
        });
        if !list_mode {
            self.grid_anchor.end_frame(self.explorer_scroll_offset, self.explorer_viewport_h, cell_h, cols, grid_total, selected_pos);
        }
        // 「実フォルダ」アイコンの移動も、描画が終わってから消化する（一覧の差し替えを描画の途中でしない）
        if let Some(file) = self.pending_goto_real.take() {
            self.open_file_location_in_folders_tab(file);
            return;
        }
        // 「仮想フォルダ」アイコンも同様。登録が1つならそこへ移り、複数なら選択メニューを出す。
        if let Some((file, anchor)) = self.pending_goto_virtual.take() {
            self.start_goto_virtual(file, anchor);
            return;
        }
        match output.inner {
            Some(GridNav::Real(path)) => self.navigate_to(path, DirectoryNavigationSource::ItemPane),
            Some(GridNav::Virtual(id)) => self.select_virtual_node(id),
            None => {}
        }
    }
}

/// 右クリックしたフォルダ自身を対象にするメニュー項目（「このフォルダをファイラーで開く」）。
/// 表示中のフォルダ（PWD）が対象の「現在のフォルダをファイラーで開く」とは別物。ネットワークパスは無効化する。
pub(super) fn this_folder_menu_items(ui: &mut egui::Ui, folder: &Path) {
    let enabled = crate::fs::mount::network_mount_root(folder).is_none();
    let r_item = ui.add_enabled(enabled, egui::Button::new(i18n::t().explorer_open_this_folder_menu()));
    help_tip_auto(&r_item, &i18n::t().help_open_this_folder());
    if r_item.clicked() {
        crate::translate::open_in_file_manager(folder);
        ui.close();
    }
}

/// 実ツリーの右クリックメニューに出す項目。登録ピッカーなど、メニューを出さないツリーは `NONE`。
#[derive(Clone, Copy)]
pub(super) struct TreeMenu {
    /// 「仮想フォルダに追加する」（仮想タブ内の実ツリーペインだけ）
    pub add_to_virtual: bool,
    /// 「このフォルダをファイラーで開く」（実フォルダ/仮想フォルダタブのツリーだけ）
    pub open_folder: bool,
    /// 「ソート条件設定」
    pub sort: bool,
}

impl TreeMenu {
    pub const NONE: Self = Self { add_to_virtual: false, open_folder: false, sort: false };

    fn any(self) -> bool {
        self.add_to_virtual || self.open_folder || self.sort
    }
}

/// 実ツリーの右クリックメニュー。`path` が行のパス、行の外（ツリー内の余白）は None。
/// 行の外では、ツリー全体に効く「ソート条件設定」だけが有効で、ほかはグレーアウトする。
fn real_tree_context_menu(ui: &mut egui::Ui, path: Option<&PathBuf>, menu: TreeMenu, action: &mut TreeAction) {
    // テーマ見出し（太字・クリック不可）＋インデントした項目。テーマ間は区切り線。
    let mut need_separator = false;
    if menu.add_to_virtual {
        crate::ui_widgets::menu_theme_heading(ui, i18n::t().menu_theme_virtual_folder());
        crate::ui_widgets::menu_theme_items(ui, |ui| {
            let r = ui.add_enabled(path.is_some(), egui::Button::new(i18n::t().virtual_menu_add_from_real()));
            help_tip_auto(&r, &i18n::t().help_tree_add_to_virtual());
            if r.clicked() {
                if let Some(p) = path {
                    *action = TreeAction::AddToVirtual(p.clone());
                }
                ui.close();
            }
        });
        need_separator = true;
    }
    if menu.open_folder {
        if need_separator {
            ui.separator();
        }
        crate::ui_widgets::menu_theme_heading(ui, i18n::t().menu_theme_os_file_manager());
        crate::ui_widgets::menu_theme_items(ui, |ui| {
            // ネットワークパスは対象外（OS差が埋められないため）
            let target = path.filter(|p| crate::fs::mount::network_mount_root(p).is_none());
            let r = ui.add_enabled(target.is_some(), egui::Button::new(i18n::t().explorer_open_this_folder_menu()));
            help_tip_auto(&r, &i18n::t().help_open_this_folder());
            if r.clicked() {
                if let Some(p) = target {
                    crate::translate::open_in_file_manager(p);
                }
                ui.close();
            }
        });
        need_separator = true;
    }
    if menu.sort {
        if need_separator {
            ui.separator();
        }
        crate::ui_widgets::menu_theme_heading(ui, i18n::t().menu_theme_view());
        crate::ui_widgets::menu_theme_items(ui, |ui| {
            let r = ui.button(i18n::t().tree_sort_menu());
            help_tip_auto(&r, &i18n::t().help_tree_sort());
            if r.clicked() {
                *action = TreeAction::SortSetting;
                ui.close();
            }
        });
    }
}

pub(super) fn show_tree_node(
    ui: &mut egui::Ui,
    path: &PathBuf,
    depth: usize,
    viewing_dir: &Option<PathBuf>,
    tree_cursor: &Option<PathBuf>,
    tree_focused: bool,
    tree_expanded: &HashSet<PathBuf>,
    tree_children: &HashMap<PathBuf, Vec<PathBuf>>,
    show_hidden: bool,
    menu: TreeMenu,
    action: &mut TreeAction,
    scroll_pending: &mut bool,
) {
    // 注意: アクションが確定した後も、以降の行を描くのをやめてはいけない（早期リターン禁止）。
    // 行を描かないとそのフレームのScrollAreaの内容サイズが縮み、eguiがスクロール位置を丸め込んで、
    // クリックした行が下端／リスト先頭へ飛んでしまう。最初のアクションを優先する扱いは、
    // 下の各代入側の条件（`matches!(*action, TreeAction::None)`）で行う。
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| path.display().to_string());

    let is_expanded = tree_expanded.contains(path);
    let is_current = viewing_dir.as_ref() == Some(path);
    let is_cursor = tree_focused && tree_cursor.as_ref() == Some(path);

    let show_arrow = is_expanded
        || match tree_children.get(path) {
            None => true,
            Some(ch) => !ch.is_empty(),
        };

    ui.horizontal(|ui| {
        ui.add_space(depth as f32 * 12.0);

        if show_arrow {
            let arrow = if is_expanded { "▼" } else { "▶" };
            let r = ui.add(egui::Label::new(arrow).sense(egui::Sense::click()));
            if r.clicked() && matches!(*action, TreeAction::None) {
                *action = TreeAction::ToggleExpand(path.clone());
            }
        } else {
            ui.add_space(12.0);
        }

        ui.add_space(4.0);

        let r = ui.scope(|ui| {
            if is_current {
                ui.visuals_mut().selection.bg_fill =
                    egui::Color32::from_rgb(160, 50, 50);
                ui.visuals_mut().selection.stroke.color = egui::Color32::WHITE;
            }
            ui.selectable_label(is_current, &name)
        }).inner;
        if is_cursor { draw_cursor_ring(ui, r.rect); }
        if r.clicked() && matches!(*action, TreeAction::None) {
            *action = TreeAction::Navigate(path.clone());
        }
        if r.double_clicked() && matches!(*action, TreeAction::None | TreeAction::Navigate(_)) {
            *action = TreeAction::DoubleClick(path.clone());
        }
        if menu.any() {
            r.context_menu(|ui| real_tree_context_menu(ui, Some(path), menu, action));
        }
        // 自動追従の展開完了直後、現在地ノードが実際に描画されたこのフレームでスクロールする。
        // align=None は「はみ出ている分だけ最小スクロールで見える位置に持ってくる」動作なので、
        // 現在地が可視範囲より上ならその分だけ上へ、下ならその分だけ下へ寄る。
        if is_current && *scroll_pending {
            r.scroll_to_me(None);
            *scroll_pending = false;
        }
    });

    if is_expanded {
        if let Some(children) = tree_children.get(path) {
            let children = children.clone();
            for child in &children {
                if !show_hidden {
                    let hidden = child
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map_or(false, |n| n.starts_with('.'));
                    if hidden {
                        continue;
                    }
                }
                show_tree_node(
                    ui,
                    child,
                    depth + 1,
                    viewing_dir,
                    tree_cursor,
                    tree_focused,
                    tree_expanded,
                    tree_children,
                    show_hidden,
                    menu,
                    action,
                    scroll_pending,
                );
            }
        }
    }
}

/// フォーカス+キーボードカーソルの共通表示。egui標準のButton/SelectableLabelは
/// 非選択かつ非ホバー時にフレーム自体を描画しない仕様（frame_when_inactive）のため、
/// visualsの上書きでは何も表示されない。Responseのrectに対して直接描画することで、
/// 選択状態・有効/無効に関わらず確実に見せる（グリッドの選択枠と同じ方式）。
pub(super) fn draw_cursor_ring(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().rect_stroke(
        rect,
        3.0,
        egui::Stroke::new(2.0, egui::Color32::WHITE),
        egui::StrokeKind::Outside,
    );
}

pub(super) fn truncate_filename(path: &std::path::Path) -> String {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?");
    const MAX: usize = 24;
    if name.chars().count() <= MAX {
        name.to_string()
    } else {
        let s: String = name.chars().take(MAX - 3).collect();
        format!("{s}...")
    }
}

/// SystemTime を暦日へ分解し、カード情報帯の設定書式で文字列化する。
/// 分解は Howard Hinnant の civil-from-days アルゴリズム。時刻・ローカルオフセットは
/// 扱わない（UTC 基準。ローカル化は別チケット）。
pub(super) fn format_mtime(
    t: std::time::SystemTime,
    fmt: &crate::card_date_format::CardDateFormat,
    lang: i18n::Lang,
) -> String {
    let secs = t.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    let days = (secs / 86400) as i64 + 719468;
    let era = if days >= 0 { days } else { days - 146096 } / 146097;
    let doe = days - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    fmt.format_ymd(y, m, d, lang)
}

/// ファイルサイズを人間可読形式にする。
/// 1MB以上 → "12.3 MB"（小数1桁）／ 1KB以上 → "856 KB"（整数）／ それ未満 → "< 1 KB"。
/// GB帯もMB表示（GB単位は使わない）。
pub(super) fn humanize_size(bytes: u64) -> String {
    const KB: u64 = 1 << 10;
    const MB: u64 = 1 << 20;
    if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{} KB", bytes / KB)
    } else {
        "< 1 KB".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorite_markers_start_one_line_lower_when_error_marker_is_present() {
        assert_eq!(favorite_marker_layout(256.0, false), (4.0, 11));
        assert_eq!(favorite_marker_layout(256.0, true), (25.0, 10));
    }

    #[test]
    fn favorite_marker_layout_stays_within_minimum_thumbnail_height() {
        let cell_h = 64.0;
        let (top, max_lines) = favorite_marker_layout(cell_h, true);

        assert_eq!(max_lines, 1);
        assert!(
            top + max_lines as f32 * THUMB_MARKER_LINE_H
                + THUMB_MARKER_BOTTOM_PADDING
                <= cell_h
        );
    }

    #[test]
    fn saved_setting_marker_slots_keep_fixed_vertical_positions() {
        let thumbnail = egui::Rect::from_min_size(
            egui::pos2(10.0, 20.0),
            egui::vec2(180.0, 256.0),
        );

        let spread = saved_setting_marker_rect(thumbnail, 0).unwrap();
        let sort = saved_setting_marker_rect(thumbnail, 1).unwrap();
        let custom_thumbnail = saved_setting_marker_rect(thumbnail, 2).unwrap();

        assert_eq!(spread.min, egui::pos2(169.0, 24.0));
        assert_eq!(sort.min, egui::pos2(169.0, 45.0));
        assert_eq!(custom_thumbnail.min, egui::pos2(169.0, 66.0));
    }

    #[test]
    fn saved_setting_marker_slot_is_hidden_when_it_does_not_fit() {
        let thumbnail = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(64.0, 64.0),
        );

        assert!(saved_setting_marker_rect(thumbnail, 0).is_some());
        assert!(saved_setting_marker_rect(thumbnail, 1).is_some());
        assert!(saved_setting_marker_rect(thumbnail, 2).is_none());
    }

    #[test]
    fn saved_setting_marker_labels_preserve_empty_slots() {
        let assert_labels =
            |settings: crate::spread_state::SavedArchiveSettings,
             expected: [Option<&'static str>; 4]| {
                assert_eq!(saved_setting_marker_labels(settings), expected);
            };

        assert_labels(
            crate::spread_state::SavedArchiveSettings {
                spread_mode: None,
                has_saved_sort: true,
                has_custom_thumbnail: false,
                has_bookmark: false,
            },
            [None, Some("S"), None, None],
        );
        assert_labels(
            crate::spread_state::SavedArchiveSettings {
                spread_mode: Some(crate::types::PageMode::SpreadLeft),
                has_saved_sort: false,
                has_custom_thumbnail: true,
                has_bookmark: false,
            },
            [Some("L"), None, Some("T"), None],
        );
        assert_labels(
            crate::spread_state::SavedArchiveSettings {
                spread_mode: Some(crate::types::PageMode::SpreadRight),
                has_saved_sort: true,
                has_custom_thumbnail: true,
                has_bookmark: true,
            },
            [Some("R"), Some("S"), Some("T"), Some("B")],
        );
    }
}

/// 実ツリー（と登録ピッカー）でフォルダをクリックしたとき、スクロール位置が飛ばないことの回帰テスト。
/// 以前は show_tree_node がアクション確定後の行を描かなかったため、そのフレームのScrollAreaの
/// 内容サイズが縮み、eguiがスクロール位置を丸め込んで、クリックした行が下端／リスト先頭へ飛んでいた。
#[cfg(test)]
mod tree_click_scroll_tests {
    use super::*;

    const ROWS: usize = 60;
    const VIEW_H: f32 = 240.0;

    struct Sim {
        ctx: egui::Context,
        root: PathBuf,
        expanded: HashSet<PathBuf>,
        children: HashMap<PathBuf, Vec<PathBuf>>,
        first: bool,
        area_top: f32,
        offset: f32,
        action: Option<TreeAction>,
    }

    impl Sim {
        fn new() -> Self {
            let root = PathBuf::from("/t");
            let kids: Vec<PathBuf> = (0..ROWS).map(|i| root.join(format!("d{i:02}"))).collect();
            let mut children: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
            // 子を持たないことを明示して、行頭の▶を出さない（ラベルだけをクリック対象にする）
            for k in &kids {
                children.insert(k.clone(), Vec::new());
            }
            children.insert(root.clone(), kids);
            Self {
                ctx: egui::Context::default(),
                expanded: HashSet::from([root.clone()]),
                root,
                children,
                first: true,
                area_top: 0.0,
                offset: 0.0,
                action: None,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 600.0)));
            input.events = events;
            let (root, expanded, children, first) =
                (self.root.clone(), self.expanded.clone(), self.children.clone(), self.first);
            let (mut area_top, mut offset) = (0.0, 0.0);
            let mut action = TreeAction::None;
            let _ = self.ctx.run_ui(input, |ui| {
                area_top = ui.cursor().min.y;
                let mut area = egui::ScrollArea::both()
                    .id_salt("folder_scroll")
                    .max_height(VIEW_H)
                    .auto_shrink([false, false]);
                if first {
                    area = area.vertical_scroll_offset(600.0);
                }
                let out = area.show(ui, |ui| {
                    let mut scroll_pending = false;
                    show_tree_node(
                        ui,
                        &root,
                        0,
                        &None,
                        &None,
                        false,
                        &expanded,
                        &children,
                        false,
                        TreeMenu::NONE,
                        &mut action,
                        &mut scroll_pending,
                    );
                });
                offset = out.state.offset.y;
            });
            self.first = false;
            self.area_top = area_top;
            self.offset = offset;
            self.action = Some(action);
        }

        /// pos でクリック（移動→押下→離す）して、離したフレームのアクションを返す。
        fn click(&mut self, pos: egui::Pos2) -> TreeAction {
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            self.frame(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }]);
            self.frame(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }]);
            self.action.take().unwrap_or(TreeAction::None)
        }
    }

    /// 表示領域の中央付近の行をクリックして、選択（Navigate）が出るまで少しずつy座標をずらす。
    fn click_middle_row(sim: &mut Sim) -> PathBuf {
        let mid = sim.area_top + VIEW_H / 2.0;
        for dy in (0..40).step_by(3) {
            if let TreeAction::Navigate(p) = sim.click(egui::pos2(45.0, mid + dy as f32)) {
                return p;
            }
        }
        panic!("中央付近の行をクリックできなかった（テストの座標設定を確認）");
    }

    #[test]
    fn clicking_a_middle_row_does_not_jump_the_scroll_position() {
        let mut sim = Sim::new();
        for _ in 0..4 {
            sim.frame(vec![]);
        }
        let before = sim.offset;
        assert!(before > 100.0, "前提: 下方へスクロール済み（offset={before}）");

        let clicked = click_middle_row(&mut sim);
        assert_eq!(clicked.parent(), Some(std::path::Path::new("/t")), "子フォルダが選択された: {clicked:?}");

        for _ in 0..3 {
            sim.frame(vec![]);
        }
        assert!(
            (sim.offset - before).abs() < 0.5,
            "クリックでスクロール位置が動いた: {before} → {}",
            sim.offset
        );
    }
}

impl NekoviewApp {
    /// 実ツリー（実ツリータブ・仮想タブ内の実ツリーペイン・検索タブ内）の右クリックメニュー。
    /// 「仮想フォルダに追加する」は仮想タブ内だけ。「ソート条件設定」はどのタブでも出る。
    fn real_tree_menu(&self) -> TreeMenu {
        TreeMenu {
            add_to_virtual: self.folder_pane_tab == FolderPaneTab::VirtualFolders,
            open_folder: self.folder_pane_tab.shows_real_dir(),
            sort: true,
        }
    }
}

/// 1行・幅上限つきで、はみ出す分を`…`で省略したテキストレイアウトを作る。
fn truncated_galley(
    ui: &egui::Ui,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap.max_width = max_width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.painter().layout_job(job)
}

/// タグ要素のチップ（角丸の背景＋1行テキスト）。1個で1ウィジェットとして確保するため、
/// `horizontal_wrapped`内で収まらなければチップごと次の行へ折り返される（`Frame`+`label`や
/// `Button::truncate`は行の残りに潰れて折り返さず見切れていた）。1チップが行全体
/// (`full_w`)より広い場合だけ`…`で省略する。`hover_fill`がtrueなら、ホバー時に背景を出す。
pub(super) fn tag_chip(
    ui: &mut egui::Ui,
    text: &str,
    full_w: f32,
    fill: egui::Color32,
    text_color: egui::Color32,
    sense: egui::Sense,
    hover_fill: bool,
) -> egui::Response {
    let pad = egui::vec2(6.0, 2.0);
    let font = egui::TextStyle::Button.resolve(ui.style());
    // 別名つき（`A|B|C`）は先頭の別名だけを表示し、ホバーで全文を出す。
    let shown = crate::tag_master::display_name(text);
    let galley = truncated_galley(ui, shown, font, text_color, (full_w - pad.x * 2.0).max(8.0));
    let size = galley.size() + pad * 2.0;
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let fill = if hover_fill && resp.hovered() { ui.visuals().widgets.hovered.weak_bg_fill } else { fill };
    ui.painter().rect_filled(rect, 3.0, fill);
    ui.painter().galley(rect.min + pad, galley, text_color);
    resp.on_hover_text(text)
}

/// 検索タブの「有効なタグ」一覧用の、×付きチップ。×が押されたら true。文字部分は反応しない
/// （`tag_chip_removable` と違い、別名の先頭切替ポップアップは持たない）。長い要素は文字側だけ`…`で省略し、×は右端に残す。
pub(super) fn tag_chip_with_x(
    ui: &mut egui::Ui,
    text: &str,
    full_w: f32,
    fill: egui::Color32,
    text_color: egui::Color32,
    key: u64,
) -> bool {
    const X_W: f32 = 16.0;
    let pad = egui::vec2(6.0, 2.0);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let shown = crate::tag_master::display_name(text);
    let galley = truncated_galley(ui, shown, font.clone(), text_color, (full_w - pad.x * 2.0 - X_W).max(8.0));
    let size = egui::vec2(galley.size().x + pad.x * 2.0 + X_W, galley.size().y + pad.y * 2.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, 3.0, fill);
    ui.painter().galley(rect.min + pad, galley, text_color);
    let x_rect = egui::Rect::from_min_max(egui::pos2(rect.right() - X_W - pad.x, rect.top()), rect.right_bottom());
    let x_resp = ui.interact(x_rect, ui.id().with(("tag_search_active_x", key)), egui::Sense::click());
    let x_color = if x_resp.hovered() { text_color } else { text_color.gamma_multiply(0.6) };
    ui.painter().text(
        egui::pos2(rect.right() - X_W / 2.0 - pad.x / 2.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        "×",
        font,
        x_color,
    );
    resp.on_hover_text(text);
    x_resp.clicked()
}

/// `tag_chip`の削除ボタン(×)付き版。文字部分と×を1個の矩形として確保するため、チップごと
/// 折り返す。長い要素は文字側だけを`…`で省略し、×は常に右端に残す。×がクリック
/// された（＝削除要求）時にtrueを返す。`key`はチップごとに一意なID用（要素のindex等）。
/// 別名つき（`A|B|C`）は先頭の別名だけを表示し、ホバーで全文を出す。別名があるチップは、文字部分を
/// クリックすると「先頭にする別名」のラジオが開き、選んだ別名の位置を返す（`(削除要求, 先頭にする別名の位置)`）。
fn tag_chip_removable(
    ui: &mut egui::Ui,
    text: &str,
    full_w: f32,
    fill: egui::Color32,
    text_color: egui::Color32,
    key: usize,
) -> (bool, Option<usize>) {
    const X_W: f32 = 16.0;
    let pad = egui::vec2(6.0, 2.0);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let aliases = crate::tag_master::split_aliases(text);
    let has_aliases = aliases.len() > 1;
    let shown = crate::tag_master::display_name(text);
    let galley = truncated_galley(ui, shown, font.clone(), text_color, (full_w - pad.x * 2.0 - X_W).max(8.0));
    let size = egui::vec2(galley.size().x + pad.x * 2.0 + X_W, galley.size().y + pad.y * 2.0);
    let sense = if has_aliases { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    ui.painter().rect_filled(rect, 3.0, fill);
    ui.painter().galley(rect.min + pad, galley, text_color);
    let x_rect = egui::Rect::from_min_max(egui::pos2(rect.right() - X_W - pad.x, rect.top()), rect.right_bottom());
    let x_resp = ui.interact(x_rect, ui.id().with(("tag_chip_x", key)), egui::Sense::click());
    let x_color = if x_resp.hovered() { text_color } else { text_color.gamma_multiply(0.6) };
    ui.painter().text(
        egui::pos2(rect.right() - X_W / 2.0 - pad.x / 2.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        "×",
        font,
        x_color,
    );
    let mut promote = None;
    if has_aliases {
        egui::Popup::menu(&resp).show(|ui| {
            ui.weak(i18n::t().tag_confirm_primary_alias());
            for (pos, a) in aliases.iter().enumerate() {
                if ui.radio(pos == 0, *a).clicked() && pos != 0 {
                    promote = Some(pos);
                }
            }
        });
    }
    resp.on_hover_text(text);
    (x_resp.clicked(), promote)
}

/// タグ編集モードの絞り込みで出す要素。語が空なら全部。カテゴリ名に当たればそのカテゴリは全部、
/// それ以外は要素名（`A|B|C` の別名まとめも、そのままの文字列で）に当たったものだけ。大文字小文字は区別しない。
fn tag_filter_hits<'a>(filter: &str, category: &str, elements: &'a [(u64, String)]) -> impl Iterator<Item = &'a (u64, String)> {
    let q = filter.to_lowercase();
    let all = q.is_empty() || category.to_lowercase().contains(&q);
    elements.iter().filter(move |(_, name)| all || name.to_lowercase().contains(&q))
}

#[cfg(test)]
mod tag_edit_filter_tests {
    use super::tag_filter_hits;

    fn els() -> Vec<(u64, String)> {
        vec![(1, "Sailor|セーラー服".into()), (2, "Glasses".into()), (3, "ポニーテール".into())]
    }

    #[test]
    fn empty_filter_shows_everything() {
        assert_eq!(tag_filter_hits("", "服装", &els()).count(), 3);
    }

    #[test]
    fn element_names_match_case_insensitively_including_aliases() {
        let e = els();
        let ids = |q: &str| tag_filter_hits(q, "服装", &e).map(|(id, _)| *id).collect::<Vec<_>>();
        assert_eq!(ids("glass"), vec![2]);
        assert_eq!(ids("セーラー"), vec![1]);
        assert_eq!(ids("なし"), Vec::<u64>::new());
    }

    #[test]
    fn a_category_name_hit_shows_the_whole_category() {
        assert_eq!(tag_filter_hits("服", "服装", &els()).count(), 3);
    }
}

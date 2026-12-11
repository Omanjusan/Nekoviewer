use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::sync::atomic::AtomicU64;

use crate::cache::{FileCache, FileCacheEntry, LoadRequest, LoadResult, PageCache, ThumbRequest, ThumbResult, ThumbResultStage, EntryThumbRequest, EntryThumbResult, spawn_worker, spawn_thumb_worker, spawn_entry_thumb_worker, spawn_file_cache_worker};
use crate::decode_jobs::{DecodeJobQueue, DesiredDecodeJob};
use crate::config::AppConfig;
use crate::gui_config::{SortState, ViewerConfig, WindowSlot};
use crate::view_gui_config::{SettingsDraft, SettingsTab};
use crate::i18n;
use crate::types::ExplorerSortKey;
use crate::fs::{dir, mount::{list_local_drives, MountEntry}};
use crate::view_reader::ViewerState;

impl crate::explorer_sort::RatingSortKey {
    fn label(self) -> &'static str {
        let t = i18n::t();
        match self {
            Self::Score => t.sort_score(),
            Self::Visits => t.sort_visits(),
            Self::Pages => t.sort_pages(),
            Self::SourceRating => t.sort_source_rating(),
        }
    }
}

impl ExplorerSortKey {
    fn label(self) -> &'static str {
        let t = i18n::t();
        match self {
            Self::Name => t.sort_name(),
            Self::Date => t.sort_date(),
            Self::Size => t.sort_size(),
        }
    }

    fn as_state_key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Date => "date",
            Self::Size => "size",
        }
    }

    fn from_state_key(s: &str) -> Self {
        match s {
            "date" => Self::Date,
            "size" => Self::Size,
            _ => Self::Name,
        }
    }
}

/// グリッドのフォルダカード（ダブルクリック）/ Enter による移動要求。
enum GridNav {
    Real(PathBuf),
    /// 仮想ノードid
    Virtual(u32),
}

enum TreeAction {
    None,
    ToggleExpand(PathBuf),
    Navigate(PathBuf),
    /// ダブルクリック（1回目のクリックで Navigate が出た後の2回目。登録ピッカーの確定に使う。
    /// 通常のツリーでは Navigate と同じ扱い）
    DoubleClick(PathBuf),
    /// 実ツリー右クリック「仮想フォルダに追加する」
    AddToVirtual(PathBuf),
    /// 実ツリー右クリック「ソート条件設定」（ツリー全体の設定でパスに依存しない）
    SortSetting,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FolderPaneTab {
    RealTree,
    Favorites,
    Search,
    VirtualFolders,
    /// タグ検索（ツリーなし、左ペインはタグ一覧。中身は現状モックで検索には未接続）
    TagSearch,
}

impl FolderPaneTab {
    /// 中央のアイテム欄が実ディレクトリ（current_dir）由来の表示になるタブか。
    /// お気に入り/検索は横断一覧に差し替えるため対象外。
    fn shows_real_dir(self) -> bool {
        matches!(self, Self::RealTree | Self::VirtualFolders)
    }
}

/// キーボード操作のフォーカス巡回順（Tab/Shift+Tabで一周する）。今どのタブ（folder_pane_tab）を
/// 選んでいるかで経路が変わる（本体の中身がタブごとに違うため）:
///   RealTree:  FolderTabBar → TreeTab(本体) → Drives → Grid → Filter → MenuBar → (戻る)
///   Favorites: FolderTabBar → FavoriteTab(本体) → Grid → Filter → MenuBar → (戻る)  ※Drivesなし
///   Virtual:   FolderTabBar → VirtualTab(本体) → [実ツリーペイン展張中のみ TreeTab → Drives] → Grid → Filter → MenuBar → (戻る)
///   Search:    FolderTabBar → SearchForm(各項目) → SearchHistory → TreeTab → Drives → Grid → Filter → MenuBar → (戻る)
/// FolderTabBar はタブ切替バー自体（左右キーでswitch_folder_tab、Tab/Shift+Tabでは巡回の
/// 起点/終点として1箇所だけ現れる）。TreeTab/Drives は実ツリー選択時とSearch選択時の両方で
/// 使われる（アイテムペイン内のツリー/ドライブと表示・状態を共有する二重の顔を持つ）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FocusPane {
    FolderTabBar,
    TreeTab,
    FavoriteTab,
    /// 仮想フォルダタブの仮想ツリー本体（3M。キー操作は未対応でフォーカス巡回とリングのみ）
    VirtualTab,
    SearchForm,
    SearchHistory,
    Drives,
    Grid,
    Filter,
    MenuBar,
}

impl FocusPane {
    /// `real_pane_open` は仮想フォルダタブで実ツリーペインが展張中か（他タブでは無視）。
    fn next(self, tab: FolderPaneTab, real_pane_open: bool) -> Self {
        match self {
            Self::FolderTabBar => match tab {
                FolderPaneTab::RealTree => Self::TreeTab,
                FolderPaneTab::Favorites => Self::FavoriteTab,
                FolderPaneTab::Search => Self::SearchForm,
                FolderPaneTab::VirtualFolders => Self::VirtualTab,
                // 左ペインのタグ一覧はキー操作未対応（モック）。巡回は本体を飛ばしてGridへ
                FolderPaneTab::TagSearch => Self::Grid,
            },
            Self::VirtualTab => if real_pane_open { Self::TreeTab } else { Self::Grid },
            Self::TreeTab => Self::Drives,
            Self::SearchForm => Self::SearchHistory,
            Self::SearchHistory => Self::TreeTab,
            Self::Drives => Self::Grid,
            Self::FavoriteTab => Self::Grid,
            Self::Grid => Self::Filter,
            Self::Filter => Self::MenuBar,
            Self::MenuBar => Self::FolderTabBar,
        }
    }

    fn prev(self, tab: FolderPaneTab, real_pane_open: bool) -> Self {
        match self {
            Self::FolderTabBar => Self::MenuBar,
            Self::VirtualTab => Self::FolderTabBar,
            Self::TreeTab => match tab {
                FolderPaneTab::Search => Self::SearchHistory,
                FolderPaneTab::VirtualFolders => Self::VirtualTab,
                _ => Self::FolderTabBar,
            },
            Self::SearchForm => Self::FolderTabBar,
            Self::SearchHistory => Self::SearchForm,
            Self::Drives => Self::TreeTab,
            Self::FavoriteTab => Self::FolderTabBar,
            Self::Grid => match tab {
                FolderPaneTab::Favorites => Self::FavoriteTab,
                FolderPaneTab::VirtualFolders if !real_pane_open => Self::VirtualTab,
                FolderPaneTab::TagSearch => Self::FolderTabBar,
                _ => Self::Drives,
            },
            Self::Filter => Self::Grid,
            Self::MenuBar => Self::Filter,
        }
    }
}

/// 検索タブのモード。新=ID台帳の全件走査（検索文字列＋サイズ）、旧=基点フォルダ配下の
/// サムネDB照会（従来の検索）。既定は新。
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SearchMode {
    #[default]
    New,
    Legacy,
}

impl SearchMode {
    /// このモードで、フォームの先頭になる入力欄。
    pub(crate) fn first_field(self) -> SearchFormFocus {
        match self {
            Self::New => SearchFormFocus::NewText,
            Self::Legacy => SearchFormFocus::NamePattern,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SearchFormFocus {
    // 旧モード
    NamePattern, IncludeSubdirs, SizeMin, SizeMax, DateAfter, DateBefore,
    // 新モード
    NewText, NewSizeMin, NewSizeMax,
    // 共通（ボタン。フォームの下に固定）
    Start, Clear,
}

impl SearchFormFocus {
    /// モードごとの巡回順（Tab）。ボタンはどちらも末尾。
    fn order(mode: SearchMode) -> &'static [Self] {
        use SearchFormFocus::*;
        match mode {
            SearchMode::New => &[NewText, NewSizeMin, NewSizeMax, Start, Clear],
            SearchMode::Legacy => &[NamePattern, IncludeSubdirs, SizeMin, SizeMax, DateAfter, DateBefore, Start, Clear],
        }
    }
    fn next(self, mode: SearchMode) -> Option<Self> {
        let order = Self::order(mode);
        let pos = order.iter().position(|f| *f == self)?;
        order.get(pos + 1).copied()
    }
    fn prev(self, mode: SearchMode) -> Option<Self> {
        let order = Self::order(mode);
        let pos = order.iter().position(|f| *f == self)?;
        pos.checked_sub(1).map(|p| order[p])
    }
}

#[cfg(test)]
mod search_focus_tests {
    use super::SearchFormFocus::*;
    use super::SearchMode;

    fn walk(mode: SearchMode) -> Vec<super::SearchFormFocus> {
        let mut current = mode.first_field();
        let mut visited = vec![current];
        while let Some(next) = current.next(mode) {
            visited.push(next);
            current = next;
        }
        visited
    }

    #[test]
    fn search_form_focus_visits_every_legacy_field_in_confirmed_order() {
        assert_eq!(walk(SearchMode::Legacy), vec![NamePattern, IncludeSubdirs, SizeMin, SizeMax,
            DateAfter, DateBefore, Start, Clear]);
        assert_eq!(NamePattern.prev(SearchMode::Legacy), None);
        assert_eq!(Clear.next(SearchMode::Legacy), None);
    }

    #[test]
    fn search_form_focus_visits_new_mode_fields_and_skips_legacy_only_ones() {
        assert_eq!(walk(SearchMode::New), vec![NewText, NewSizeMin, NewSizeMax, Start, Clear]);
        assert_eq!(NewText.prev(SearchMode::New), None);
        assert_eq!(Clear.prev(SearchMode::New), Some(Start));
        // 別モードの欄に居るときは、巡回できない（None）。モード切替側が先頭へ戻す。
        assert_eq!(IncludeSubdirs.next(SearchMode::New), None);
    }
}

/// 1回の検索実行結果。左ペインの検索結果リストに1行として表示される
/// （検索された順で最上位に追加され、下へ送られていく）。
#[derive(Clone, Default)]
pub(crate) struct SearchResultEntry {
    /// リスト表示用ラベル（検索ファイル名の表示ができるだけの文字数）。
    /// 新モードの実行中エントリは、ヒット・進捗が届くたびに作り直す。
    pub label: String,
    /// ヒットしたファイルのフルパス一覧（実行中のエントリは、集まった分まで）
    pub hits: Vec<PathBuf>,
    /// 検索開始時点のフォーム入力。履歴を選択した際にフォームへ復元する。
    pub form: SearchFormState,
    /// 新モードの検索が実行中のエントリ（同時に1つだけ）。旧モードのエントリは常に false。
    pub running: bool,
    /// 新モード: 進捗（調べた件数, 台帳の総数）。
    pub progress: Option<(usize, usize)>,
    /// 新モード: 前回の確認で見つからなかったため、一覧から外した件数。
    pub unconfirmed: usize,
    /// 新モード: 途中で中断した（それまでの結果は残る）。
    pub cancelled: bool,
    /// 結果を持たない行（再起動後に条件だけ復元した行、またはセッション内で結果を手放した行）。
    /// 選ぶと、条件をフォームへ復元して再走査する。
    pub restored: bool,
    /// 保存ファイルの行の保存時刻（unix秒）。検索条件の履歴ファイルの行と対応する。
    pub saved_at: Option<i64>,
    /// 新モードの結果: `hits` と同じ並びのファイルID（重複マーカーの引き当てに使う）。旧モードの行は空。
    pub hit_ids: Vec<u64>,
    /// セッション内で一意な行の識別子（0 は未割り当て）。検索タブへ戻ったときに、直前に見ていた行を探す。
    pub uid: u64,
}

/// 検索結果を履歴の先頭に追加する（新しい実行が最上位に来て、既存分は下に送られる）。
pub(crate) fn push_search_result(history: &mut Vec<SearchResultEntry>, mut entry: SearchResultEntry) {
    static NEXT_UID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    if entry.uid == 0 {
        entry.uid = NEXT_UID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    history.insert(0, entry);
}

/// 検索条件フォームの入力状態。テキスト欄はすべて未パース文字列のまま保持し、
/// 実行時（Phase3）にパースする。
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchFormState {
    /// 検索タブのモード（新／旧）。履歴の復元でも一緒に戻る。
    pub mode: SearchMode,
    /// 検索の基点ディレクトリ。None のうちは検索タブ初回入場時に current_dir で初期化される
    /// （switch_folder_tab参照）。以降はアイテムペイン内ツリー/ドライブのクリックで更新され、
    /// タブを行き来しても保持される。
    pub base_dir: Option<PathBuf>,
    pub name_pattern: String,
    pub include_subdirs: bool,
    pub size_min_mb: String,
    pub size_max_mb: String,
    pub date_after: String,
    pub date_before: String,
    /// 新モードの検索文字列（スペース区切り・`"..."` で句・どれかに当たればヒット。ファイル名とタグ名が対象）。
    /// 旧モードの欄とは意味が違うので共有しない。
    pub new_text: String,
    pub new_size_min_mb: String,
    pub new_size_max_mb: String,
}

/// サムネグリッドの「↑・サブフォルダ・アーカイブファイル」を貫通する統一カーソル位置。
/// draw_archive_grid内で実際に描画される順序（↑→サブフォルダ→フィルタ後アーカイブ）と
/// 一致させること。↑・サブフォルダ部分は folder_grid_entries() を描画側と共有している
/// （grid_entries()参照）。
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum GridEntry {
    Up(PathBuf),
    Subdir(PathBuf),
    /// 仮想フォルダ表示中の「↑」。仮想の親ノードのid（`/` は 0）
    VirtualUp(u32),
    /// 仮想フォルダ表示中のフォルダカード。仮想ノードのid（同一実パスの複数登録を区別する）
    VirtualSubdir(u32),
    /// archives へのインデックス（実インデックス、filtered_indices経由ではない）
    Archive(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FavoriteSelection {
    None,
    /// 未整理のお気に入り（どのフォルダにも紐付かないテンポラリお気に入り群）
    Unsorted,
    Folder(u8),
}

/// メニューバー内のボタンをインデックス化した識別子（左から右への表示順そのもの）。
/// キーボードでの左右移動・Enter確定（handle_menu_bar_keys）の対象になる。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MenuBarButton {
    Reload,
    /// ソート条件の展開メニュー（基本キー＝名前・日付・サイズ＋昇降、評価キー＝スコア・訪問回数＋昇降）。
    Sort,
    /// カード帯の設定ダイアログを開く（旧「情報」「情報2」の2ボタンを1つに集約）。
    CardBand,
    /// UIベースカラー（ダーク⇄ライト）の切替。永続設定。メニューバー右端の[stat]と[?]の間。
    ThemeToggle,
    StatusToggle,
    /// ヘルプ（ツールチップ）表示のON/OFF。非永続。メニューバーの視覚上の右端。
    HelpToggle,
    /// 便利機能の展開メニュー（フォルダ本アクセス・スコアリング・ツールボックスのON/OFF）。
    /// 旧3ボタンを1個に集約した。操作はソート展開メニューと同じ作法（convenience_menu.rs）。
    Convenience,
    /// 画面外へ行ったビューアー窓を中央へ戻す単発ボタン。ビューアーが開いているときだけ有効。
    ViewerRecover,
    Settings,
}

/// ソート展開メニュー内のカーソル対象（キーボード操作と描画で共用）。
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum SortMenuItem {
    PrimaryOrder,
    PrimaryKey(ExplorerSortKey),
    RatingOrder,
    RatingKey(crate::explorer_sort::RatingSortKey),
    /// ビューアーのデフォルト（任意）の昇降。キーが未指定の間は押せない
    ViewerDefaultOrder,
    ViewerDefaultKey(crate::types::ReaderSortKey),
}

/// 便利機能メニュー内のカーソル対象（キーボード操作と描画で共用。並びが表示順）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ConvenienceItem {
    FolderBook,
    Scoring,
    ToolBox,
}

pub(crate) const CONVENIENCE_ITEMS: [ConvenienceItem; 3] =
    [ConvenienceItem::FolderBook, ConvenienceItem::Scoring, ConvenienceItem::ToolBox];

/// 表示順そのもの（draw_menu_barの描画順と一致させること）。
/// 見開き・ページモード群はビューアーツールバーへ移設した（toolbar.rs 参照）。
pub(crate) const MENU_BAR_ORDER: [MenuBarButton; 9] = [
    MenuBarButton::Reload,
    MenuBarButton::Sort,
    MenuBarButton::CardBand,
    MenuBarButton::Convenience,
    MenuBarButton::ViewerRecover,
    MenuBarButton::Settings,
    MenuBarButton::StatusToggle,
    MenuBarButton::ThemeToggle,
    MenuBarButton::HelpToggle,
];

#[cfg(test)]
mod menu_bar_order_tests {
    use super::{MenuBarButton, MENU_BAR_ORDER};

    #[test]
    fn sort_menu_button_follows_reload() {
        assert_eq!(&MENU_BAR_ORDER[..2], &[MenuBarButton::Reload, MenuBarButton::Sort]);
    }

    #[test]
    fn settings_status_and_help_keep_the_visual_right_end_order() {
        assert_eq!(
            &MENU_BAR_ORDER[5..],
            &[
                MenuBarButton::Settings,
                MenuBarButton::StatusToggle,
                MenuBarButton::ThemeToggle,
                MenuBarButton::HelpToggle,
            ],
        );
    }
}

/// サムネカード下部の情報オーバーレイ帯の表示量。メニューバーの1ボタンで循環する。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum CardInfoMode {
    /// 何も表示しない
    #[default]
    Off,
    /// ファイル名のみ
    Name,
    /// ファイル名 + 更新日時
    NameDate,
    /// ファイル名 + 更新日時 + サイズ
    NameDateSize,
}

impl CardInfoMode {
    /// 押下ごとの循環順: Off → Name → NameDate → NameDateSize → Off
    pub(crate) fn next(self) -> Self {
        match self {
            Self::Off => Self::Name,
            Self::Name => Self::NameDate,
            Self::NameDate => Self::NameDateSize,
            Self::NameDateSize => Self::Off,
        }
    }

    /// 帯に描画する行数（0..=3）
    pub(crate) fn line_count(self) -> usize {
        match self {
            Self::Off => 0,
            Self::Name => 1,
            Self::NameDate => 2,
            Self::NameDateSize => 3,
        }
    }

    /// nekoviewer.state への保存キー
    pub(crate) fn as_state_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Name => "name",
            Self::NameDate => "name_date",
            Self::NameDateSize => "name_date_size",
        }
    }

    /// nekoviewer.state からの復元（未知値は Off）
    pub(crate) fn from_state_str(s: &str) -> Self {
        match s {
            "name" => Self::Name,
            "name_date" => Self::NameDate,
            "name_date_size" => Self::NameDateSize,
            _ => Self::Off,
        }
    }
}

/// サムネカード下段の評価帯（info2）の表示量。メニューバーの1ボタンで循環する。
/// 情報帯（CardInfoMode）とは独立で、帯の最下段に星の行・訪問回数の行を足す。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum CardRatingMode {
    /// 何も表示しない
    #[default]
    Off,
    /// 星のみ
    Stars,
    /// 訪問回数のみ
    Visits,
    /// 星 + 訪問回数
    StarsVisits,
}

impl CardRatingMode {
    /// 押下ごとの循環順: Off → Stars → Visits → StarsVisits → Off
    pub(crate) fn next(self) -> Self {
        match self {
            Self::Off => Self::Stars,
            Self::Stars => Self::Visits,
            Self::Visits => Self::StarsVisits,
            Self::StarsVisits => Self::Off,
        }
    }

    /// 星の行を出すか
    pub(crate) fn shows_stars(self) -> bool {
        matches!(self, Self::Stars | Self::StarsVisits)
    }

    /// 訪問回数の行を出すか
    pub(crate) fn shows_visits(self) -> bool {
        matches!(self, Self::Visits | Self::StarsVisits)
    }

    /// 評価帯に描画する行数（0..=2）
    pub(crate) fn line_count(self) -> usize {
        self.shows_stars() as usize + self.shows_visits() as usize
    }

    /// nekoviewer.state への保存キー
    pub(crate) fn as_state_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Stars => "stars",
            Self::Visits => "visits",
            Self::StarsVisits => "stars_visits",
        }
    }

    /// nekoviewer.state からの復元（未知値は Off）
    pub(crate) fn from_state_str(s: &str) -> Self {
        match s {
            "stars" => Self::Stars,
            "visits" => Self::Visits,
            "stars_visits" => Self::StarsVisits,
            _ => Self::Off,
        }
    }
}

#[cfg(test)]
mod card_rating_mode_tests {
    use super::CardRatingMode;

    #[test]
    fn toggle_cycles_through_the_four_modes_and_returns_to_off() {
        let mut m = CardRatingMode::Off;
        let mut seen = Vec::new();
        for _ in 0..4 {
            m = m.next();
            seen.push(m);
        }
        assert_eq!(
            seen,
            vec![
                CardRatingMode::Stars,
                CardRatingMode::Visits,
                CardRatingMode::StarsVisits,
                CardRatingMode::Off,
            ]
        );
    }

    #[test]
    fn state_string_round_trips_and_unknown_falls_back_to_off() {
        for m in [
            CardRatingMode::Off,
            CardRatingMode::Stars,
            CardRatingMode::Visits,
            CardRatingMode::StarsVisits,
        ] {
            assert_eq!(CardRatingMode::from_state_str(m.as_state_str()), m);
        }
        assert_eq!(CardRatingMode::from_state_str("bogus"), CardRatingMode::Off);
        assert_eq!(CardRatingMode::from_state_str(""), CardRatingMode::Off);
    }

    #[test]
    fn line_count_matches_the_visible_rows() {
        assert_eq!(CardRatingMode::Off.line_count(), 0);
        assert_eq!(CardRatingMode::Stars.line_count(), 1);
        assert_eq!(CardRatingMode::Visits.line_count(), 1);
        assert_eq!(CardRatingMode::StarsVisits.line_count(), 2);
        assert!(CardRatingMode::StarsVisits.shows_stars() && CardRatingMode::StarsVisits.shows_visits());
        assert!(!CardRatingMode::Visits.shows_stars() && CardRatingMode::Visits.shows_visits());
    }
}

/// 情報帯の見た目。将来 GUI 設定から供給する想定で、今は Default 固定。
#[derive(Clone, Copy)]
pub(crate) struct CardInfoStyle {
    /// 帯の背景色（透過度込み。画像の上にオーバーレイ合成される）
    pub band_color: egui::Color32,
    /// 文字色
    pub text_color: egui::Color32,
    /// 基準文字サイズ(px)。実サイズは cell_h 連動で clamp する。
    pub text_size: f32,
}

impl Default for CardInfoStyle {
    fn default() -> Self {
        Self {
            band_color: egui::Color32::from_black_alpha(150),
            text_color: egui::Color32::from_rgb(240, 240, 240),
            text_size: 13.0,
        }
    }
}

#[derive(Clone, Copy)]
enum FavoriteDialogMode {
    Create,
    Rename(u8),
}

#[derive(Clone)]
struct FavoriteDialogState {
    mode: FavoriteDialogMode,
    name: String,
    marker: String,
    color: egui::Color32,
    error: Option<String>,
}

/// お気に入りマーカーの固定候補セット。
/// マーカーはグリフの単色アルファマスクに色を乗せて描くため、候補は「塗り（solid）
/// グリフ」または「線画（インク全面に色が乗る）グリフ」に限定する。空洞グリフ（☆等）は
/// 内部に色が乗らないため除外。収録・塗り率は glyph_audit テストで機械検証しており、
/// リストを変更したら Windows / Linux 両方で `cargo test glyph -- --nocapture` を通すこと。
const FAVORITE_MARKER_CANDIDATES: &[&str] = &[
    // 星・スート・スパーク
    "★", "✪", "✱", "♥", "❤", "❥", "♦", "♣", "♠",
    // 幾何図形
    "●", "■", "▲", "▼", "◀", "▶", "◆", "◢", "◥", "⬟",
    // 花・記号
    "✿", "✚", "✖", "✔",
    // 音符（線画）
    "♪", "♫", "♬",
    // 物・シンボル
    "☂", "✈", "⚑", "♨", "☎", "✉", "⌛", "☯", "☮",
    // チェス駒
    "♚", "♛", "♜", "♝", "♞", "♟",
];

/// 廃止した空洞・豆腐マーカーから塗り版への移行対応表。
/// 塗りペアが存在しない文字は既定の ★ に寄せる（DB読込時に適用・書き戻し）。
const FAVORITE_MARKER_MIGRATION: &[(&str, &str)] = &[
    ("☆", "★"), // 塗りペア
    ("⚐", "⚑"), // 塗りペア
    ("☀", "★"),
    ("☁", "★"),
    ("☺", "★"),
    ("☻", "★"), // Linux ではフォント未収録（豆腐）
    ("✂", "★"),
    ("⌚", "⌛"), // 同モチーフの塗り版
];

/// ビューアー右クリック「お気に入り詳細設定」ダイアログの状態。
/// 左＝定義済みお気に入りフォルダ一覧、右＝対象ファイルの登録先（デュアルリストボックス）。
struct FavoriteDetailDialogState {
    /// 対象ファイルの絶対パス。単一選択時は1件、複数選択時は選択集合全件。
    targets: Vec<PathBuf>,
    favorite_enabled: bool,
    /// ダイアログを開いた時点での対象ファイル全員の所属フォルダの積集合（共通部分）。
    /// 単一選択時はそのファイルの実際の所属そのものと一致する。
    /// 決定時、この共通部分と `assigned`（ユーザー操作後の右リスト）の差分だけを
    /// 各ファイルの実際の所属に対して加減算適用する（表示されない個別所属を保持するため）。
    common: Vec<u8>,
    assigned: Vec<u8>,
    left_selected: HashSet<u8>,
    right_selected: HashSet<u8>,
    /// 複数選択時のみ使用: チェックボックスOFF（全削除）決定後にもう一段の確認を挟むためのフラグ
    pending_overwrite_confirm: bool,
}

/// エクスプローラー右クリック「ソート条件」一括変更ダイアログの状態。
/// 【モック段階】DB読み書きは行わず、見た目確認のみ。初期値は常にName/昇順で開く。
#[derive(Clone)]
struct SortConditionDialogState {
    targets: Vec<PathBuf>,
    sort_key: crate::types::ReaderSortKey,
    ascending: bool,
    /// 「未定義に戻す」の確認表示中
    confirm_clear: bool,
}

/// エクスプローラー右クリック「しおり保存」一括変更ダイアログの状態。
/// 【モック段階】DB読み書きは行わず、見た目確認のみ。初期値は常にOFFで開く。
#[derive(Clone)]
struct BookmarkSettingDialogState {
    targets: Vec<PathBuf>,
    enabled: bool,
}

/// エクスプローラー右クリック「見開き設定」一括変更ダイアログの状態。
/// 【モック段階】DB読み書きは行わず、見た目確認のみ。初期値は常にSingle/offset0で開く。
#[derive(Clone)]
struct SpreadSettingDialogState {
    targets: Vec<PathBuf>,
    page_mode: crate::types::PageMode,
    offset: i32,
}

/// エクスプローラー右クリック「スコアの設定」一括変更ダイアログの状態。
/// `rating_half`: これから書き込む値。`None`=どのラジオも未選択（複数選択時の初期状態。
/// 未選択のままOKを押しても何も書き込まない）、`Some(0)`=「未評価」選択、
/// `Some(1..=10)`=★0.5〜★5.0選択（`archive_rating`の値域と一致）。
#[derive(Clone)]
struct RatingSettingDialogState {
    targets: Vec<PathBuf>,
    rating_half: Option<u8>,
    /// 単品選択時に`read_archive_rating`で復元した、開いた時点の保存済みスコア
    /// （表示専用、「変更前のスコア」欄に出す）。複数選択時は常にNone。
    original_rating: Option<u8>,
}

/// タグマネージャー: カテゴリのUI状態（`tag_manager.rs`でJSON永続化される）。
#[derive(Clone)]
pub(crate) struct TagManagerCategoryUi {
    /// 保存名。メインカテゴリは表示に使わない（`display_name`参照）。
    pub(crate) name: String,
    pub(crate) tiers: Vec<TagManagerTierUi>,
    /// カテゴリ共通色。要素ネームプレートとカテゴリ表示の両方に使い、
    /// タグピッカー側でカテゴリを見分けやすくする（利用箇所はTM3以降）。
    pub(crate) color: egui::Color32,
    /// メインカテゴリ（排他選択のメインタグドラムに対応）フラグ。常にちょうど1つ
    /// 存在し、削除不可・カテゴリ一覧の先頭に固定表示する。それ以外は属性タグ
    /// （複数選択）に対応する一般カテゴリ。
    pub(crate) is_main: bool,
    /// カテゴリ内で要素を単一選択（排他）にするか、複数選択にするか。
    /// `is_main`のカテゴリは常にtrue固定（メインタグドラムと同じ排他選択）。
    /// それ以外のカテゴリはタグ管理画面のラジオボタンで切り替え可能（既定false＝複数選択）。
    pub(crate) single_select: bool,
    /// システムが作るカテゴリの種別。`Some` のカテゴリは削除できない（名前・色の変更と要素の増減は自由）。
    /// 種別キーでJSONに保存するので、名前を変えても追跡できる（`tag_master::SystemKind`）。
    pub(crate) system_kind: Option<crate::tag_master::SystemKind>,
}

impl TagManagerCategoryUi {
    /// 表示名。メインカテゴリは保存名を無視して現在の言語の名前を返す。
    pub(crate) fn display_name(&self) -> String {
        if self.is_main {
            crate::i18n::t().tag_main_category_name().to_string()
        } else {
            self.name.clone()
        }
    }
}

/// タグマネージャー: 既存カテゴリの色と極力衝突しない色をランダム生成する。
/// 彩度・明度は固定し、色相だけを既存色群から最も離れるように選ぶ（外部の乱数
/// crateには依存せず、時刻ベースの簡易疑似乱数で十分）。
pub(crate) fn pick_distinct_tag_color(existing: &[egui::Color32]) -> egui::Color32 {
    fn hue_dist(a: f32, b: f32) -> f32 {
        let d = (a - b).abs();
        d.min(1.0 - d)
    }
    let existing_hues: Vec<f32> = existing.iter().map(|c| egui::ecolor::Hsva::from(*c).h).collect();
    let mut seed = {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0) as u64;
        nanos.wrapping_mul(2654435761).wrapping_add(std::process::id() as u64)
    };
    let mut next_unit = move || -> f32 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 40) as f32) / ((1u64 << 24) as f32)
    };
    let mut best_h = 0.0f32;
    let mut best_min_dist = -1.0f32;
    for _ in 0..24 {
        let h = next_unit();
        if existing_hues.is_empty() {
            best_h = h;
            break;
        }
        let min_dist = existing_hues.iter().map(|&eh| hue_dist(h, eh)).fold(f32::INFINITY, f32::min);
        if min_dist > best_min_dist {
            best_min_dist = min_dist;
            best_h = h;
        }
    }
    // 彩度・明度も幅を持たせ、色相だけでなく見た目のバリエーションを広げる。
    let s = 0.55 + next_unit() * 0.35; // 0.55〜0.90
    let v = 0.70 + next_unit() * 0.25; // 0.70〜0.95
    egui::ecolor::Hsva::new(best_h, s, v, 1.0).into()
}

/// タグマネージャー: tier1件ぶんのUI状態。
#[derive(Clone)]
pub(crate) struct TagManagerTierUi {
    /// tier（＝要素）の不変ID。連番採番で削除しても再利用しない。要素名(`element`)は
    /// リネーム可能だが`id`は変わらないため、将来ファイルとの紐付けをID参照で持たせても
    /// リネームで紐付けが切れない。tier_no/negativeはあくまで表示順のインデックスとして扱う。
    pub(crate) id: u64,
    pub(crate) tier_no: i32,
    /// negative境界以降のtierはtrue。スコア計算はフェーズ後日実装。
    pub(crate) negative: bool,
    /// tierが持てる要素は0個か1個のみ（カテゴリ側で複数tierにまたがって「多」になる）。
    /// 要素が空のtierも許容する（＋を押さず編集を終えてよい）。
    pub(crate) element: Option<String>,
}

fn default_favorite_color() -> egui::Color32 {
    egui::Color32::from_rgb(255, 204, 0)
}

/// 背景色に対して読みやすい文字色（黒/白）を輝度から選ぶ。カテゴリ色を背景にした
/// ネームプレート（タグ管理画面・タグ編集/閲覧モード）で共通して使う。
pub(crate) fn contrasting_text_color(bg: egui::Color32) -> egui::Color32 {
    let luminance = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if luminance > 140.0 {
        egui::Color32::BLACK
    } else {
        egui::Color32::WHITE
    }
}

fn color32_to_rgba_u32(c: egui::Color32) -> u32 {
    let [r, g, b, a] = c.to_array();
    u32::from_be_bytes([r, g, b, a])
}

fn rgba_u32_to_color32(v: u32) -> egui::Color32 {
    let [r, g, b, a] = v.to_be_bytes();
    egui::Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// エクスプローラーのディレクトリスキャン状態
enum ScanState {
    /// アイドル（未スキャン）
    Idle,
    /// バックグラウンドでスキャン中
    Loading {
        dir: PathBuf,
        rx: mpsc::Receiver<dir::DirScan>,
        started_at: std::time::Instant,
    },
    /// スキャン完了
    Done,
}

/// ツリー展開のバックグラウンドスキャン状態
struct TreeScanPending {
    path: PathBuf,
    rx: mpsc::Receiver<Vec<PathBuf>>,
}

/// ディレクトリツリーの自動追従（現在地までの祖先チェーンを1階層ずつ展開していく）の進行状態。
/// root から target までの経路は既知の一本道なので、探索ではなく構築として扱う
/// （兄弟ディレクトリの中身には踏み込まない）。
struct TreeAutoFocus {
    /// 最終的にカーソル・選択状態を合わせる対象パス
    target: PathBuf,
    /// これから展開すべき残りの path component（root寄りが先頭）
    remaining: std::collections::VecDeque<std::ffi::OsString>,
    /// 現時点で到達済みのノード（この直下から remaining の先頭を探す）
    current: PathBuf,
}

/// ディレクトリ遷移を開始したUI／内部処理。
/// ツリー内の選択は既に可視なノードを対象とするため、自動スクロールの対象外にする。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DirectoryNavigationSource {
    Tree,
    ItemPane,
    System,
}

/// リロードボタンによるツリー一括再取得の待ち状態（スレッド1本で全対象を処理）
struct TreeReloadPending {
    rx: mpsc::Receiver<Vec<(PathBuf, Vec<PathBuf>)>>,
}

/// 7zのFileCache展開待ちで保留したページ/サムネ要求。
/// FileCache結果が届いた時点でこれをまとめて実際のワーカーへ送出する。
enum DeferredArchiveRequest {
    Page(DesiredDecodeJob<LoadRequest>),
    Thumb(EntryThumbRequest),
}

pub struct NekoviewApp {
    pub(crate) config: AppConfig,
    current_dir: PathBuf,
    subdirs: Vec<PathBuf>,
    /// `subdirs` の更新日時（フォルダカードの日付ソート用。取得できたものだけ）
    subdir_mtimes: HashMap<PathBuf, std::time::SystemTime>,
    archives: Vec<PathBuf>,
    tree_root: PathBuf,
    tree_expanded: HashSet<PathBuf>,
    tree_children: HashMap<PathBuf, Vec<PathBuf>>,
    /// 実ツリーの子フォルダの更新日時（日付順の並び条件用。別スレッドで調べる）
    tree_mtimes: real_tree_sort::TreeMtimes,
    tree_mtimes_rx: Option<mpsc::Receiver<Vec<(PathBuf, Option<std::time::SystemTime>)>>>,
    /// 左ペイン: 実フォルダツリー / お気に入りペインの切替状態
    folder_pane_tab: FolderPaneTab,
    /// 仮想フォルダタブのUIモック状態（3M。実データ未接続）
    virtual_state: virtual_ui::VirtualState,
    /// キーボードフォーカスが現在どの領域にあるか（Tab/Shift+Tabで巡回）
    pub(crate) focused_pane: FocusPane,
    /// 実ツリー内のプレターゲティングカーソル（Enterで確定navigate）
    tree_cursor: Option<PathBuf>,
    /// ドライブ一覧内のプレターゲティングカーソル。Favoritesタブ経由でDrivesへ
    /// 移動した際、実ツリー側にいた頃のこの値を復元する（無効ならフォールバック）
    drive_cursor: Option<PathBuf>,
    /// お気に入りタブ内のプレターゲティングカーソル（[未整理, フォルダ...]の並び）
    favorite_cursor: Option<FavoriteSelection>,
    /// MenuBar内のプレターゲティングカーソル（MENU_BAR_ORDER上のインデックス）
    menu_cursor: usize,
    /// ソート展開メニューが開いているか（マウス・キーボード共通）。
    sort_menu_open: bool,
    /// キーボードでメニュー内を操作中のカーソル（`sort_menu_items()` の添字）。None = メニュー外（バー側）にカーソルがある。
    sort_menu_cursor: Option<usize>,
    /// 定義済みお気に入りフォルダ一覧のキャッシュ（DB操作の都度リフレッシュ）
    favorite_folders: Vec<crate::favorites::FavoriteFolder>,
    favorite_selected: FavoriteSelection,
    favorite_dialog: Option<FavoriteDialogState>,
    /// 削除確認待ちのお気に入りフォルダID
    favorite_delete_confirm: Option<u8>,
    /// お気に入りタブ右クリック「移動先を指定して再紐付け」のダイアログ状態（`relink_ui.rs`）
    relink_dialog: Option<relink_ui::RelinkDialog>,
    /// 右クリックしたファイルの、検索の切り口になる名前（種類別・解決済み）。「タグ検索」のすだれメニューが読む（`key_search_ui.rs`）
    key_menu: Option<key_search_ui::KeyMenuCache>,
    /// 複数候補のときの選択ダイアログ
    key_pick: Option<key_search_ui::KeyPickDialog>,
    /// 「主要タグ検索」のステータスボタンから開く、取得状況の案内ダイアログの状態（押された時点の状態）
    key_notice: Option<crate::search_keys::KeyStatus>,
    /// 予約された「主要タグ検索」の検索文字列。描画が終わってから実行する（`run_pending_key_search`）
    key_search_pending: Option<String>,
    /// 予約された「この要素をタグ検索」のtier ID（右タグパネルのチップの右クリック）。描画後に実行する（`run_pending_tag_search`）
    tag_search_pending: Option<u64>,
    /// 左クリックで開いている「この要素名をタグ検索」ポップアップの要素ID（1つだけ開く）。None=閉じている
    tag_chip_menu: Option<u64>,
    /// タグ検索タブの要素フィルタ欄の入力（保存しない）
    tag_search_filter: String,
    /// タグ検索タブの要素フィルタ欄が、入力フォーカスを持ったまま描かれた最後のフレーム番号。
    /// 直近のフレームなら、エクスプローラーのキー操作と、毎フレームのテキスト入力解除（`stop_text_input`）を止める
    /// （タブを離れて欄が描かれなくなったら、自然に切れる）。`tag_search_filter_focused` で判定する。
    tag_search_filter_focus_frame: Option<u64>,
    /// 再紐付けのバックグラウンド実行（結果の受け取り口）。実行中は Some
    relink_job: Option<mpsc::Receiver<crate::identity_relink::RelinkReport>>,
    /// 複数件の「お気に入り設定から外す」の確認待ちパス
    favorite_unset_confirm: Option<Vec<PathBuf>>,
    /// 設定→データベース管理で、復元の確認待ちの世代ファイル名（`db_backup_ui.rs`）
    db_restore_confirm: Option<String>,
    /// 設定→データベース管理の「追えない記録の掃除」の進行状態（`unreachable_clean_ui.rs`）
    unreachable_clean: Option<unreachable_clean_ui::UnreachableClean>,
    /// 「DBを一括更新」のモーダル（注意書き・進捗）。
    db_bulk: Option<db_bulk_update_ui::DbBulk>,
    /// ビューアー右クリック「お気に入り詳細設定」ダイアログの状態
    favorite_detail_dialog: Option<FavoriteDetailDialogState>,
    /// エクスプローラー右クリック「ソート条件」一括変更ダイアログの状態（モック段階）
    sort_condition_dialog: Option<SortConditionDialogState>,
    /// エクスプローラー右クリック「しおり保存」一括変更ダイアログの状態（モック段階）
    bookmark_setting_dialog: Option<BookmarkSettingDialogState>,
    /// エクスプローラー右クリック「見開き設定」一括変更ダイアログの状態（モック段階）
    spread_setting_dialog: Option<SpreadSettingDialogState>,
    /// エクスプローラー右クリック「スコアの設定」一括変更ダイアログの状態（レイアウト確定フェーズ）
    rating_setting_dialog: Option<RatingSettingDialogState>,
    /// Some(_) の間、中央グリッドは実ディレクトリではなく選択中のお気に入り
    /// （フォルダ横断）一覧を表示している。
    viewing_favorites: Option<FavoriteSelection>,
    viewing_dir: Option<PathBuf>,
    /// Some(id) の間、中央グリッドは仮想ノード（`/` は 0）経由の表示。ファイルはそのノードの
    /// 実パス（current_dir）を実スキャンして出し、フォルダカードと「↑」は仮想ツリーが正になる。
    /// navigate_to / navigate_to_drive / タブ離脱で必ず None に戻す。
    viewing_virtual_node: Option<u32>,
    /// 仮想ノード表示のため current_dir を実パスへ移す直前の、実ツリータブ自身の位置の退避。
    /// last_dir の保存と実表示への復帰はこちらを使う（仮想タブに位置を引っ張られないため）。
    real_dir_stash: real_dir_stash::RealDirStash,
    /// viewing_virtual_node のノードの実パスが到達不能（リンク切れ）。実スキャンは行わない。
    virtual_link_broken: bool,
    /// 現PWDのサムネイル進捗 (path, current, total, replacing_old)。
    cd_summary: Option<(PathBuf, usize, usize, bool)>,
    /// バックグラウンドで計算中のサマリー結果受信チャンネル
    cd_summary_rx: Option<mpsc::Receiver<(PathBuf, usize, usize, bool)>>,
    cd_summary_updated_at: Option<std::time::Instant>,
    /// 現在ディレクトリの redb キャッシュDB（キャッシュ無効なら None）
    cache_db: Option<std::sync::Arc<std::sync::Mutex<redb::Database>>>,
    /// リストの「ページ数」「詳細」列用。フォルダ単位で cache.redb の記録を読んで持つ。
    archive_info: archive_info_cache::ArchiveInfoCache,
    /// 現在ディレクトリに対応するキャッシュディレクトリのパス。
    /// DB未作成のフォルダで対象ファイルが見つかった時点の遅延作成に使う。
    cache_neko_dir: Option<PathBuf>,
    /// exe横の見開き状態DB（アプリ起動時に一度だけ開き、使い回す）
    spread_db: Option<std::sync::Arc<std::sync::Mutex<redb::Database>>>,
    /// 現在ディレクトリ内で保存済みの見開き状態 (filename -> (mode, offset, page_index))
    spread_states: HashMap<String, (crate::types::PageMode, i32)>,
    /// 現在ディレクトリ内で保存済みのアーカイブ内ソート条件
    archive_sort_states: HashMap<String, (crate::types::ReaderSortKey, bool)>,
    /// 現在ディレクトリ内のお気に入り登録状態 (filename -> 所属folder_id一覧、空Vec=未整理)
    favorite_states: HashMap<String, Vec<u8>>,
    /// 現在ディレクトリ内の重複マーカー (filename -> 自身のマーカーと被参照)。通常のフォルダ表示でだけ使う
    /// （お気に入り・検索の横断一覧では引かない）。
    dir_markers: HashMap<String, crate::duplicate_marker::DirMarker>,
    /// 表示領域に入った移動マーカーのファイルID。フォルダ離脱・終了時にまとめてDBへ印を書く。
    marker_seen: HashSet<u64>,
    /// `marker_seen` を集めているフォルダ。同じフォルダの再スキャンでは書かず、別のフォルダへ移る時に書く。
    marker_seen_dir: Option<PathBuf>,
    /// 今フレームに描いたアイコンの矩形 (archives のインデックス -> 矩形)。クリックの振り分け用。
    marker_icon_hits: HashMap<usize, egui::Rect>,
    /// リストの「ファイラー」ボタンの矩形（行番号 → 矩形）。毎フレーム `draw_archive_list` の頭で作り直す。
    reveal_icon_hits: HashMap<usize, egui::Rect>,
    /// リストの「実フォルダ」列の移動アイコンの当たり判定（行の実インデックス → 矩形）。今フレームに描いた行だけ。
    goto_real_hits: HashMap<usize, egui::Rect>,
    /// 同じく「仮想フォルダ」列（登録した仮想フォルダがあるときだけ押せる）。
    goto_virtual_hits: HashMap<usize, egui::Rect>,
    /// 実フォルダ → それを登録している仮想ノードのID（登録順）。移動アイコンの有効・無効と移動先に使う。
    virtual_lookup: HashMap<PathBuf, Vec<u32>>,
    /// `virtual_lookup` が最新か。タブを移ったとき・仮想ノードを読み直したときに false にし、描画の前に引き直す。
    virtual_lookup_loaded: bool,
    /// 「仮想フォルダ」アイコンが押されたファイルと、押した位置。描画の後に消化する。
    pending_goto_virtual: Option<(PathBuf, egui::Pos2)>,
    /// 移動先の仮想フォルダが複数あるときに出す選択メニュー。
    goto_virtual_menu: Option<goto_virtual::GotoVirtualMenu>,
    /// 「実フォルダ」アイコンが押されたファイル。描画の途中で表示を差し替えないよう、一覧の描画後に消化する。
    pending_goto_real: Option<PathBuf>,
    /// リストの「詳細」アイコンの矩形（行番号 → 矩形）。毎フレーム `draw_archive_list` の頭で作り直す。
    detail_icon_hits: HashMap<usize, Vec<(egui::Rect, detail_window::DetailKind)>>,
    /// 開いている詳細ウィンドウ（ComicInfo・nfo・zipコメント）。
    detail_window: Option<detail_window::DetailWindow>,
    /// 開いている重複マーカーのポップアップ。
    marker_popup: Option<dup_marker_ui::MarkerPopup>,
    /// 下段フィルタ「重複」。自身にマーカーがあるファイルだけを出す（保存しない）。
    dup_filter: bool,
    /// 下段フィルタ「消去済」。消去済みのマーカーも、絞り込み・並び・アイコンの対象にする（保存しない）。
    dup_show_dismissed: bool,
    /// リスト見出し「重複」のソート。マーカー付きを検出日時の新しい順で先頭に寄せる（保存しない）。
    dup_sort: bool,
    /// サムネのdHash計算の専用スレッド。
    thumb_hash: thumb_hash_worker::ThumbHashWorker,
    /// 「消した組」ウィンドウ（開いている間だけ持つ。下段フィルタ行の↩で開閉）。
    dismissed_window: Option<dismissed_window::DismissedWindow>,
    /// 一覧を開く依頼（アイコンのクリックで置き、次のフレームの頭で実行する）。
    pending_similar_entry: Option<dup_marker_ui::SimilarEntryRequest>,
    /// 似ている画像の照合結果（ファイル名 → 距離の近い順の相手）。保存しない派生情報。
    sim_matches: HashMap<String, Vec<crate::thumb_similar::SimilarMatch>>,
    /// 似ている画像の「？」を出す類似度(%)のしきい値。パス行のコンボボックス。`nekoviewer.state` の `explorer_sim_threshold` に保存する。
    sim_threshold_pct: u8,
    /// リストの「★/訪問回数の編集」のロック。起動時は必ずロック（保存しない）。
    list_edit_lock: list_edit_lock::ListEditLock,
    /// 今フレームに描いた＋－ボタンの当たり判定（行 → ボタン・矩形・押せるか）。描画のたびに作り直す。
    list_edit_hits: Vec<(usize, list_edit_ui::EditBtn, egui::Rect, bool)>,
    /// 編集で値を動かした後、まだ並び・絞り込みに反映していない。ロックし直した時点で反映する。
    list_edit_dirty: bool,
    /// 【モック】下段フィルタ「サムネ類似」。
    sim_filter: bool,
    /// 【モック】今フレームに描いた「？」の矩形 (archives のインデックス -> (矩形, 中身))。クリックの振り分け用。
    sim_icon_hits: HashMap<usize, (egui::Rect, dup_marker_ui::SimSummary)>,
    /// 重複先の存在確認のワーカー（専用スレッド）。
    marker_probe: marker_probe::MarkerProbeWorker,
    /// 確認済みの重複先ID -> 現存／消失／オフライン。フォルダを読み込むたびに作り直す。
    marker_presence: HashMap<u64, crate::file_identity::Presence>,
    /// 今のフォルダの読み込みで、確認を依頼済みのID。
    marker_probe_requested: HashSet<u64>,
    /// 完全比較のワーカー（専用スレッド）。
    marker_compare: marker_compare::MarkerCompareWorker,
    /// 完全比較の組ごとの状態（組 = (マーカー持ちのID, 重複先のID)）。ポップアップを閉じても、フォルダを移っても残す。
    marker_compare_states: HashMap<marker_compare::PairKey, marker_compare::CompareState>,
    /// 依頼中の比較の、比べるパス（終了時に、比べた時点のサイズ・更新日時を控えるのに使う）。
    marker_compare_jobs: HashMap<marker_compare::PairKey, (PathBuf, PathBuf)>,
    /// 一致・相違が出た組の、比べた時点のサイズ・更新日時。今と違えば結果は捨てる。
    marker_compare_stamps: HashMap<marker_compare::PairKey, (marker_compare::Stat, marker_compare::Stat)>,
    /// 類似ファイル一覧の表示中の状態（現在のタブ内の一時ビュー）。閉じると実フォルダの表示に戻る。
    viewing_similar: Option<similar_view::SimilarView>,
    /// 類似ファイル一覧を開くたびに進める番号。収集結果が古い一覧のものか見分ける。
    similar_token: u64,
    /// 類似ファイル一覧を開く前の表示モード（閉じるときに戻す。一覧中はリスト表示にする）。
    similar_saved_mode: Option<view_mode::ViewMode>,
    /// 前フレームでウィンドウにフォーカスがあったか（復帰の検出用）。
    similar_was_focused: bool,
    /// 類似ファイル一覧から戻った後、再スキャンの完了時に選び直してスクロールするファイル。
    similar_return: Option<(PathBuf, Vec<PathBuf>)>,
    /// 類似ファイル一覧へ入る直前の、元のフォルダの並び（戻ったときの選び直しの基準）。
    similar_entry_order: Vec<PathBuf>,
    /// 戻った直後の選び直しの基準。ユーザーが選択・フィルタを動かすか、別の読み込みで捨てる。
    return_anchor: Option<similar_view::ReturnAnchor>,
    /// 次の描画で、選択中のアーカイブを表示領域の中央へスクロールする。
    selection_scroll_pending: bool,
    /// 「この組を正常として消す」の確認中なら、対象の一覧の token。
    similar_dismiss_confirm: Option<u64>,
    /// お気に入り・検索の横断一覧表示中のマーカー情報 (フルパス -> 所属folder_id一覧)。
    /// ディレクトリ横断のため favorite_states とは別にフルパスキーで持つ。
    cross_view_favorite_markers: HashMap<PathBuf, Vec<u8>>,
    /// サムネイル上へ表示する保存設定状態。通常・お気に入り・検索をフルパスで共通管理する。
    saved_archive_settings: HashMap<PathBuf, crate::spread_state::SavedArchiveSettings>,
    /// 到達不能と判定済みのネットワークマウント大元（定期ポーリングはしない）
    network_unreachable_mounts: HashSet<PathBuf>,
    /// バックグラウンドで進行中のマウント到達可否チェック
    mount_check_pending: Vec<(PathBuf, mpsc::Receiver<(PathBuf, bool)>)>,
    thumbnails: HashMap<PathBuf, egui::TextureHandle>,
    thumb_req_tx: mpsc::SyncSender<ThumbRequest>,
    thumb_res_rx: mpsc::Receiver<ThumbResult>,
    thumb_session: Arc<AtomicU64>,
    thumb_pending: HashSet<PathBuf>,
    /// 設定（サムネサイズ・フィルタ）を変えた時点で表示中だった、旧形式のテクスチャのパス。旧サムネを見せたまま、
    /// 新形式で作り直して差し替えるための印（新形式が届くか、フォルダに入り直して `thumbnails` を空にすると消える）。
    thumb_stale_textures: HashSet<PathBuf>,
    /// サムネ生成の待ち時間の計測（`[perf/thumb-wait]` ログ用。perf ログOFFのときは使わない）。
    /// 送信した時刻と種類（優先・通常・手すき）を、結果が返るまで覚える。
    thumb_trace: HashMap<PathBuf, (std::time::Instant, &'static str)>,
    /// 同じ計測の集計（件数・送信→結果の合計と最大・最初の送信時刻）。フォルダのサムネ生成が済んだ時に出して戻す。
    thumb_trace_count: usize,
    thumb_trace_sum_ms: f64,
    thumb_trace_max_ms: f64,
    thumb_trace_first_sent: Option<std::time::Instant>,
    thumb_display_requested: HashSet<PathBuf>,
    thumb_queue: VecDeque<PathBuf>,
    thumb_priority_queue: VecDeque<PathBuf>,
    thumb_queued: HashSet<PathBuf>,
    thumb_missing_queued: HashSet<PathBuf>,
    thumb_priority_queued: HashSet<PathBuf>,
    thumb_last_user_activity: std::time::Instant,
    /// 手すき生成の判定に使う「最後の操作」。`thumb_last_user_activity`（並列度の絞り用。マウス移動などあらゆる
    /// イベントで更新）と違い、キー・テキスト・マウスボタン・タッチ・コピー貼り付けの「操作」だけで更新する
    /// （マウスを動かす・ホイールで一覧をスクロールするだけでは、手すき生成のタイマーを戻さない）。
    idle_last_activity: std::time::Instant,
    /// `idle_last_activity` を戻す操作の見分け（クリックとドラッグの区別のため、押した位置を覚える）。
    idle_op_tracker: idle_thumb::OperationTracker,
    /// 手すき時間のサムネ生成の進行状態（idle_thumb.rs）。
    idle_thumb: idle_thumb::IdleThumb,
    /// 直近フレームで確定した可視範囲（filtered_indices順のposition）。
    /// スクロール方向の判定にのみ使う（[[update_thumbnail_lookahead]]）。
    thumb_visible_order_range: Option<(usize, usize)>,
    /// サムネキューを最後に作り直した（＝フォルダを開いた）時刻。並列度ウォームアップの起点。
    thumb_queue_built_at: std::time::Instant,
    /// 現PWDのRDBプロファイルに基づく、サムネイル生成の許可状態と競合防止世代。
    thumb_generation_state: crate::neko_dir::ThumbnailGenerationState,
    /// アーカイブ内サムネイルバー用（フォルダグリッドの thumb_req_tx とは別系統）
    entry_thumb_req_tx: mpsc::Sender<EntryThumbRequest>,
    entry_thumb_res_rx: mpsc::Receiver<EntryThumbResult>,
    viewer: Arc<Mutex<Option<ViewerState>>>,
    /// ファイル切替後も維持するビューア設定（zoom・fullscreen 等）
    pub(crate) viewer_cfg: Arc<Mutex<ViewerConfig>>,
    drives: Vec<MountEntry>,
    /// 既知のGVFS SMBマウント一覧（到達可否に関係なく列挙時点の全件）。ドライブ一覧の組み立て用。
    /// gvfs のトップレベル readdir は FUSE 経由で止まりうるため、起動時・reload_current() で
    /// バックグラウンド取得を発火し、結果が届いた時点（poll_gvfs_list）で差し替える。
    gvfs_mount_entries: Vec<MountEntry>,
    /// バックグラウンドで進行中の gvfs マウント一覧取得（同時に1件のみ）
    gvfs_list_pending: Option<mpsc::Receiver<Vec<MountEntry>>>,
    page_cache: Arc<Mutex<PageCache>>,
    file_cache: FileCache,
    file_cache_req_tx: mpsc::Sender<std::path::PathBuf>,
    file_cache_res_rx: mpsc::Receiver<(std::path::PathBuf, Option<FileCacheEntry>)>,
    file_cache_pending: HashSet<PathBuf>,
    /// 7zがFileCacheへの展開待ちの間、ページ/サムネ要求を送らずここに溜めておく。
    /// FileCache結果が届いた時点でまとめてフラッシュする（デコードワーカー側での
    /// スレッドごとの重複展開を避けるため）。
    deferred_archive_requests: HashMap<PathBuf, Vec<DeferredArchiveRequest>>,
    req_tx: DecodeJobQueue<LoadRequest>,
    res_rx: Arc<Mutex<mpsc::Receiver<LoadResult>>>,
    pending_loads: Arc<Mutex<HashSet<(PathBuf, usize)>>>,
    /// デコード失敗ページ。毎フレームの無限再要求を防ぎ、世代変更・再オープン・
    /// FileCache準備完了時には解除して再試行可能にする。
    failed_loads: HashSet<crate::decode_jobs::DecodeJobKey>,
    scan_state: ScanState,
    tree_scan_pending: Option<TreeScanPending>,
    tree_reload_pending: Option<TreeReloadPending>,
    /// ディレクトリツリーの自動追従の進行状態。手動トグル展開（tree_scan_pending）とは
    /// 別レーンで動かし、互いのロード結果を潰さないようにする。
    tree_autofocus: Option<TreeAutoFocus>,
    /// 自動追従が発行した子ディレクトリロードの待ち状態（tree_scan_pendingとは独立）
    tree_autofocus_pending: Option<TreeScanPending>,
    /// 自動追従が完了した直後の1フレームだけtrueにし、対象ノード描画時にスクロールを行わせる
    tree_autofocus_scroll_pending: bool,
    /// 仮想タブの「実ツリーと同期」で始めた追従が、経路の途中で打ち切られたとき通知する
    /// （`start_tree_autofocus` で下ろし、同期側が立てる。他の追従は通知しない）
    tree_autofocus_notify_abort: bool,
    /// フレームごとに更新されるウィンドウサイズ（論理ピクセル）
    window_size: (u32, u32),
    /// ビューアウィンドウの位置・サイズスロット（viewer と共有して永続化）
    viewer_slots: [Option<WindowSlot>; 4],
    /// archives のうち生画像ファイルのセット（赤枠表示・シングルクリック開封用）
    raw_image_files: std::collections::HashSet<PathBuf>,
    /// 起動時にCLIでファイル指定された場合の自動オープン対象。
    /// 初回スキャン完了時（poll_scan）に一度だけ試行し、成否に関わらずNoneへ戻す。
    pending_open_target: Option<PathBuf>,
    /// 無効確定済みZIP（画像エントリなし）のセット（現ディレクトリセッション中に保持）
    invalid_archives: std::collections::HashSet<PathBuf>,
    /// サムネイル生成に失敗したファイルのセット（DB非永続・セッション中のみ。
    /// 無限リトライを止めるためのマーカーで、invalid_archives とは異なり
    /// 次回スキャンでの一覧除外は行わない）
    thumb_failed: std::collections::HashSet<PathBuf>,
    /// アプリレベルのトーストメッセージ（3秒で自動消去）
    pub(crate) app_toast: Option<(String, std::time::Instant)>,
    /// 処理中の間だけ出し続けるトースト（ID解決の進捗など）。
    pub(crate) sticky_toast: Option<String>,
    /// フェーズ2: ページキャッシュ予算（見積もりゲートの閾値。resolve_cache_budgetsのpage_max）
    cache_budget_bytes: usize,
    /// フェーズ4: アニメリングバッファ先読み枚数の(下限, 上限)。見積もりゲートも同じ値を使う。
    anim_ring_bounds: (usize, usize),
    /// フェーズ2: メモリ見積もり超過を知らせる確認ダイアログの表示状態
    memory_warning_open: bool,
    /// エクスプローラーからのアーカイブオープン非同期処理。Some の間は
    /// 中央オーバーレイでプログレスバー＋キャンセルボタンを表示し、
    /// エクスプローラー側の他操作（キーボードショートカット等）を止める。
    pending_open: Option<open_progress::PendingOpen>,
    /// 次に開くアーカイブを、このエントリのページから開く（詳細モードの内部サムネのダブルクリック）。
    /// しおりより優先する。`open_viewer` で必ず取り出す（別のアーカイブが開いたら捨てる）。
    open_at_entry: Option<(PathBuf, String)>,
    /// 開く操作の所要時間の計測メモ（`[perf/open]` ログ用）。
    open_trace: Option<open_progress::OpenTrace>,
    /// 「現フォルダ内タグ情報取得」の走査中のジョブ。
    tag_scan_job: Option<tag_scan::TagScanJob>,
    /// 次に始める走査のモード（入口メニュー・学習の案内を経由しても、押したボタンのモードを保つ）。
    tag_scan_mode_pending: tag_scan::TagScanMode,
    /// 初回ダイアログ（処理済みの記録が無いフォルダでインクリメンタル走査を押した）。Some の間は開いていて、中身は選択中の方。
    tag_incr_first: Option<tag_scan::IncrFirstChoice>,
    /// 次の走査で「処理済みとして扱う」ファイル（初回ダイアログの「タグ付きを処理済み」）。(名前, mtime, size)。走査の対象から外し、確定時にスタンプを書く（P4）。
    tag_scan_assumed_pending: Vec<(String, i64, u64)>,
    /// いまの走査で、処理済みとして扱ったファイル。
    tag_scan_assumed: Vec<(String, i64, u64)>,
    /// 走査中・直近の結果の、走査モード。
    tag_scan_mode: tag_scan::TagScanMode,
    /// 入口メニューに出す、インクリメンタル走査の対象件数（メニューを開いたとき取り直す）。
    tag_incr_info: Option<tag_scan::IncrInfo>,
    /// 直近の走査結果（メモリのみ。候補生成・確認ウィンドウ・適用が読む）。
    tag_scan_result: Option<tag_scan::TagScanResult>,
    /// 開いているタグ候補の確認ウィンドウ（2枚）。
    tag_confirm: Option<tag_confirm::TagConfirm>,
    /// 適用中のジョブ（バックアップ → マスター保存 → タグ書き込み）。
    tag_apply_job: Option<tag_confirm::TagApplyJob>,
    /// 試用中の確定・破棄の確認ダイアログ。
    tag_trial_dialog: Option<tag_trial_ui::TrialDialog>,
    /// 試用の破棄の実行中（各ファイルからタグを外している間）。
    tag_discard_job: Option<tag_trial_ui::TagDiscardJob>,
    /// 試用中の案内トーストを出したか（起動後に1回だけ）。
    tag_trial_notified: bool,
    /// 設定ダイアログの表示状態・選択中タブ・編集用下書き
    pub(crate) settings_open: bool,
    pub(crate) settings_tab: SettingsTab,
    pub(crate) settings_draft: SettingsDraft,
    /// ファイルID解決ワーカー（フォルダ表示時に、移動・リネームされたファイルへ評価等を引き継ぐ）。
    identity_worker: identity_worker::IdentityWorker,
    /// ID解決が済むまで「ファイル検証中」を出すパス（新規・移動直後のファイル）。
    pub(super) identity_verifying: HashSet<PathBuf>,
    /// 「検証中」のうち、画面に見えているため優先解決を依頼済みのパス（同じ依頼を毎フレーム出さない）。
    identity_priority_sent: HashSet<PathBuf>,
    /// 解決で評価等が付き替わった（完了時に並び・フィルタを作り直す）。
    identity_dirty: bool,
    /// 重複・曖昧の解決UI（現状はレイアウトのモック。仮データ）。
    identity_resolve_ui: identity_resolution_ui::ResolveUiState,
    /// ID解決の進捗。サムネイル状況ラベルのID取得状況（取得中/取得済）の元になる。
    identity_progress: Option<identity_worker::IdentityProgress>,
    /// 未解決（重複・曖昧）の総数。解決の完了ごとに更新する（解決UIの本実装で、ボタンの数字に使う）。
    identity_pending_count: usize,
    /// 旧レコードのバックフィル依頼を出したか（起動後1回）。
    identity_backfill_started: bool,
    /// 次に期限切れの未確認IDの自動掃除を依頼する時刻
    identity_sweep_due: std::time::Instant,
    /// 起動時の自動バックアップ失敗の確認待ち（選ぶまでID層は止まっている）。
    backup_failure: Option<backup_failure_ui::BackupFailure>,
    /// 1.11の起動時の注意ダイアログ（ファイルID管理への移行の案内）の表示待ち。バックアップ失敗の確認が済んでから出す。
    release_notice_pending: bool,
    /// アプリ終了の要求（確認ダイアログの「終了」）。`winit_app` が拾う。
    exit_requested: bool,
    /// 開発用DBツール（デバッグタブ）の状態。実リリース時に dev_db_tools.rs ごと削除する。
    pub(crate) dev_db_ui: dev_db_tools::DevDbUiState,
    /// 計測フィクスチャー（カード右クリック）のダイアログ状態。開発専用。
    perf_fixture_ui: perf_fixture_ui::PerfFixtureUi,
    /// 翻訳機能(実験的)の永続設定。設定ダイアログの[反映]でのみ書き換わる。
    pub(crate) translate_cfg: crate::translate::TranslateConfig,
    /// お気に入り・検索・仮想フォルダの各タブが最後にいた位置（stateファイルに保存・復元）。
    pub(crate) tab_positions: crate::gui_config::TabPositions,
    /// ツリー（仮想・実）の並び条件（stateファイルに保存・復元）。
    pub(crate) tree_sorts: crate::tree_sort::TreeSorts,
    /// ツリーの「ソート条件設定」ダイアログ。
    tree_sort_dialog: Option<tree_sort_ui::TreeSortDialog>,
    /// 詳細モード（1アーカイブにフォーカスする3ペイン表示）の画面状態。
    detail_mode: detail_mode::DetailModeState,
    /// タグ機能・レイアウト器: 右タグパネルの開閉状態。
    pub(crate) tag_panel_open: bool,
    /// タグ機能・レイアウト器: 右タグパネルの幅（開いている時、自由リサイズ対象）。
    pub(crate) tag_panel_width: f32,
    /// タグ機能・レイアウト器: タグパネルの編集モード展開状態（上側ツマミでさらに中央側へ拡張）。
    pub(crate) tag_panel_edit_expanded: bool,
    /// 「選択した項目を維持したままファイラーで開く」複数選択時のダイアログ状態
    reveal_dialog: Option<reveal_ui::RevealDialogState>,
    /// ファイラー呼び出し（別スレッド）の結果待ち
    reveal_pending: Vec<std::sync::mpsc::Receiver<crate::fs::reveal::RevealReport>>,
    /// タグ付けレイアウト: メインタグ(排他)の固定順序リスト（tier_id, 要素名）。
    /// ドラムUIで並べ替えは行わず、中央に来たものが選択扱いになる。要素名は表示用で、
    /// 選択・紐付けの同一性判定は常にtier_id（リネームで変わらない不変ID）で行う。
    pub(crate) tag_main_options: Vec<(u64, String)>,
    /// タグ付けレイアウト: 現在選択中（ドラム中央）のメインタグのtier_id。
    pub(crate) tag_main_selected: Option<u64>,
    /// タグ付けレイアウト・ドラムUI: メインタグ編集トグル。ONの間だけドラムのドラッグ
    /// （左右スワイプ相当）を許可する。既定OFF。フォーカスが外れたら（別ファイル／
    /// 別フォルダへ移動、ビューアを閉じる）自動的にOFFへ戻す。
    pub(crate) tag_main_edit_toggle: bool,
    /// タグ付けレイアウト: 属性タグ(複数可・単一選択カテゴリ含む)のtier_id一覧。
    /// タグマネージャーの実データから`save_tag_manager`で導出される（tier_idの
    /// 妥当性チェック用。表示のカテゴリ分けは`tag_manager_categories`を直接使う）。
    pub(crate) tag_attr_options: Vec<u64>,
    /// タグ付けレイアウト: 選択済み属性タグ（カテゴリ横断、tier_idで一致判定。
    /// リネームで紐付けが切れないよう要素名ではなく不変IDを持つ）。
    /// 編集モードのワンクリックでここに追加/削除する。単一選択カテゴリは常に
    /// 最大1個に保つ（再クリックで0個へ戻せる。`tag_manager::enforce_single_select`で矯正）。
    pub(crate) tag_attr_selected: Vec<u64>,
    /// タグ編集モードの絞り込み: 入力中の語と、[検索]で確定した語（空なら絞り込まない）。編集モードを抜けると消える。
    tag_edit_filter_draft: String,
    tag_edit_filter: String,
    /// タグ編集モードの絞り込み欄が、入力フォーカスを持ったまま描かれた最後のフレーム番号。
    /// タグ検索タブのフィルタ欄と同じ仕組みで、直近ならエクスプローラーのキー操作と毎フレームの入力解除を止める。
    tag_edit_filter_focus_frame: Option<u64>,
    /// タグ編集モードで折りたたんだカテゴリ（名前）。保存しない。表示するアーカイブが変わると空（全部展開）に戻す。
    tag_edit_collapsed: std::collections::HashSet<String>,
    /// 単一選択カテゴリで有効値から外れているが、DBには残す休眠タグ（非破壊切替）。
    /// 複数選択へ戻すと`save_tag_manager`で`tag_attr_selected`へ合流する。保存時は
    /// `tag_attr_selected`と一緒に必ず書き戻す。単一カテゴリで別の値を明示選択したときだけ消える。
    pub(crate) tag_attr_dormant: Vec<u64>,
    /// タグ付けレイアウト: `tag_main_selected`/`tag_attr_selected`が現在どのファイルの
    /// 保存済みタグを表しているか。選択中ファイルとズレたら`sync_tag_binding`が
    /// 検知し、旧ファイルを確定保存してから新ファイルの保存済みタグを読み込む。
    pub(crate) tag_binding_path: Option<PathBuf>,
    /// タグパネルのプレビューを、グリッドサムネの引き伸ばしではなく専用解像度で
    /// 再デコードして表示するか（ON=高画質・OFF=既定＝サムネ流用）。設定として永続化する。
    pub(crate) tag_preview_high_quality: bool,
    /// タグパネル高画質プレビュー: 生成済みテクスチャ（対象パスとセットで持ち、
    /// 選択中ファイルと一致する時だけ使う。不一致ならサムネへフォールバック）。
    pub(crate) tag_preview_texture: Option<(PathBuf, egui::TextureHandle)>,
    /// タグパネル高画質プレビュー: 生成リクエスト発行済みで結果待ちのパス
    /// （多重リクエスト防止用）。
    pub(crate) tag_preview_pending: Option<PathBuf>,
    /// 高画質プレビューを要求したいパスと、その選択が始まった時刻（デバウンス用。`draw_tag_panel_preview` 参照）。
    pub(crate) tag_preview_want: Option<(PathBuf, std::time::Instant)>,
    /// タグマネージャー(フェーズTM0): カテゴリ・tier・要素を管理する独立画面の開閉状態。
    /// 既存のメインタグ／属性タグUIとは今回切り離して考える。
    pub(crate) tag_manager_open: bool,
    /// タグマネージャー: CentralPanel＋右タグパネルの合成矩形（直近フレーム）。
    /// オーバーレイをこの範囲全体に重ねて表示するために使う。
    pub(crate) tag_manager_area_rect: egui::Rect,
    /// タグマネージャー: カテゴリ一覧（名前＋tierリスト）。`tag_manager.rs`経由で
    /// 操作確定ごとにJSON永続化される。
    pub(crate) tag_manager_categories: Vec<TagManagerCategoryUi>,
    /// タグマネージャー: 次に採番するtier(要素)ID。削除しても減らさない単調増加カウンタ。
    pub(crate) tag_manager_next_tier_id: u64,
    /// 一括タグ付けの判定の学習データ（全フォルダ共通）。設定フォルダの `nekoviewer_tag_learning.json`。
    pub(crate) tag_learned: crate::tag_learning::LearnedSet,
    /// 学習データから作ったモデル（学習データが空なら None）。使うかどうかは `config.tag_learning_use`。
    pub(crate) tag_model: Option<std::sync::Arc<crate::tag_model::Model>>,
    /// タグ自動取得のタグ抽出ルール（抽出の下処理）。設定フォルダの `nekoviewer_tag_rules.json`。
    pub(crate) tag_rules: crate::tag_rules::RuleSet,
    /// 一括タグ取得の確認窓で保存した候補ルール（カテゴリ振替）。設定フォルダの `nekoviewer_candidate_rules.json`。
    pub(crate) candidate_rules: crate::candidate_rules::CandidateRules,
    /// タグ学習窓（開いている間 Some）。
    tag_learn: Option<tag_learning_ui::TagLearn>,
    /// タグ抽出ルールの一覧窓（仮。編集UIは後で決める）を開いているか。
    tag_rules_open: bool,
    /// タグ管理の入口メニュー（エクスプローラー中央の選択メニュー）を開いているか。
    tag_entry_menu_open: bool,
    /// ルール一覧で、削除の確認を出しているルールのID。
    tag_rules_del_ask: Option<u64>,
    /// ルール一覧の「コピーして編集」で、コピー元に選んでいるルールのID。
    tag_rules_copy_src: Option<u64>,
    /// ルール編集画面（ステップ式）の下書き。Some の間は、窓に一覧でなく編集画面を出す。
    tag_rules_editor: Option<tag_rules_ui::RuleEditor>,
    /// 一括タグ付けの適用後の「試用中」か。試用中は仮マスター（`nekoviewer_tags.trial.json`）を読み書きし、
    /// 本物のマスターは確定まで変えない。ファイルが残っていれば、次回起動も試用中から始まる。
    pub(crate) tag_trial_active: bool,
    /// タグ検索タブ（モック）: 有効化中のタグ(tier_id)。`TAG_MAIN_UNSET_ID`はメイン未設定の疑似タグ。
    /// セッション中のみ保持し、永続化はしない。
    pub(crate) tag_search_enabled: std::collections::HashSet<u64>,
    /// タグ検索タブ: 中央の `archives` をタグ検索の結果で差し替え中か（タブを出るときに実フォルダへ戻す判定）。
    tag_search_view_open: bool,
    /// タグ検索タブ: 実行中の走査（捨てると打ち切る）。
    tag_search_scan: Option<crate::tag_search::TagScan>,
    /// タグ検索タブ: 走査が完了前か（見出しの「走査中」表示用）。
    tag_search_running: bool,
    /// タグ検索タブ: 一覧から外した「確認できないファイル」の数。
    tag_search_unconfirmed: usize,
    /// タグマネージャー(フェーズTM1): 選択中カテゴリのインデックス。
    pub(crate) tag_manager_selected_category: Option<usize>,
    /// タグマネージャー: カテゴリ削除の確認待ち（カテゴリindex, 押した時点の表示名）。表示名が変わっていたら破棄する。
    tag_manager_delete_confirm: Option<(usize, String)>,
    /// タグマネージャー: マスター世代の窓（開いている間だけ Some）。
    tag_master_gen_ui: Option<tag_master_gen_ui::GenWindow>,
    /// タグマネージャー: ロールバックボタンの範囲（押した位置が窓の外かの判定から除く）。
    tag_master_gen_btn_rect: egui::Rect,
    /// タグマネージャー: 「危険な設定」窓を開いているか。
    tag_danger_open: bool,
    /// タグマネージャー: 「危険な設定」ボタンの範囲（押した位置が窓の外かの判定から除く）。
    tag_danger_btn_rect: egui::Rect,
    /// 「危険な設定」のタグのクリア: 確認の段階（0=なし、1=内容の確認、2=最終確認）。
    tag_danger_clear_stage: u8,
    /// 「危険な設定」のリカバリポイント: 確認待ちの操作（0=なし、1=上書きして設定、2=削除）。
    tag_danger_recovery_ask: u8,
    /// タグマネージャー: 今回開いている間に、開く前の状態の世代を取り済みか（開くたびに false へ戻す）。
    tag_manager_session_snapped: std::cell::Cell<bool>,
    /// タグマネージャー: インライン編集中の要素(カテゴリindex, tier内index)。
    /// ダイアログは使わず、tier行のその場でテキスト入力に切り替える。
    pub(crate) tag_manager_editing_element: Option<(usize, usize)>,
    /// タグマネージャー: 上記の編集中バッファ。
    pub(crate) tag_manager_editing_buffer: String,
    /// タグマネージャー: 編集開始した直後の1フレームだけtrueにし、その
    /// フレームでテキスト入力にrequest_focusする（毎フレーム呼ぶとユーザーの
    /// 手動フォーカス解除を上書きしてしまうため）。
    pub(crate) tag_manager_editing_focus_pending: bool,
    /// タグマネージャー: インライン編集中のカテゴリ名（対象カテゴリのindex）。
    /// 選択カテゴリが切り替わったら自動的にNoneへ戻す。
    pub(crate) tag_manager_editing_category_name: Option<usize>,
    /// タグマネージャー: 上記の編集中バッファ。
    pub(crate) tag_manager_editing_category_buffer: String,
    /// タグマネージャー: カテゴリ名編集開始直後の1フレームだけtrueにし、
    /// そのフレームでテキスト入力にrequest_focusする。
    pub(crate) tag_manager_editing_category_focus_pending: bool,
    /// タグマネージャー: 複数選択カテゴリのフラット要素一覧における一括入力欄バッファ。
    /// カンマ区切りで複数要素を一度に追加する（`,,`はリテラルカンマ1文字のエスケープ）。
    pub(crate) tag_manager_bulk_input: String,
    /// 接続テストの進行中受信チャンネル（ダイアログを閉じたら破棄）。
    pub(crate) translate_conn_rx: Option<mpsc::Receiver<crate::translate::ConnCheckMsg>>,
    /// 直近の接続テスト結果表示用（疎通/vision結果の文字列、または失敗理由）。
    pub(crate) translate_conn_status: Option<String>,
    /// ツールバーの翻訳トグルボタンを有効化してよいか（セッション単位、非永続）。
    /// [反映]時に、直前の疎通チェック成功URLと実際に反映されるURLが一致する場合だけtrueになる。
    pub(crate) translate_conn_verified: bool,
    /// 直近に疎通チェックが成功した時点のURL（[反映]時のURL一致検証に使う）。
    pub(crate) translate_conn_verified_url: Option<String>,
    pub(crate) translate_ocr_rx: Option<mpsc::Receiver<crate::translate::OcrMsg>>,
    pub(crate) translate_ocr_status: Option<String>,
    /// 実行中のOCRリクエストがどのページ宛てか。結果到着時にそのページ用のtxtへ保存する
    /// （待っている間にユーザーがページ送りしても、要求時点のページへ正しく保存するため）。
    pub(crate) translate_ocr_inflight_key: Option<(PathBuf, usize)>,
    /// 見開き時、2ページぶんを1リクエストに結合せず個別に逐次実行するための残りキュー。
    /// モデルに「どこまでが左ページか」を自己申告させると信頼できないため、ページの
    /// 切り分け・ラベル付けは常にアプリ側(この構造)で行い、モデルには単独ページとして
    /// 1枚ずつ渡す。
    pub(crate) translate_ocr_queue: std::collections::VecDeque<(PathBuf, usize)>,
    /// OCR/翻訳子ウィンドウ（独立OS窓）の表示状態。既存txtが1P分でも残っていれば
    /// 自動で開き、無ければビューアー部の[翻訳]ボタンでユーザーが開く。
    pub(crate) translate_window_open: bool,
    /// OCR/翻訳子ウィンドウの最前面固定トグル。低解像度モニターでウィンドウが混線する
    /// 環境向け。ONのときは本体窓の操作を奪ってよい（子側優先の設計）。
    pub(crate) translate_window_always_on_top: bool,
    /// OCR/翻訳子ウィンドウが現在フォーカスしている単一ページ。見開き中は親の可視2ページの
    /// うちどちらかを指す。親の可視集合に含まれなくなったら(=親が別に動いた)先頭へ再同期する。
    pub(crate) translate_child_cursor: Option<(PathBuf, usize)>,
    /// 子ウィンドウ左ペイン(OCR原文)の表示内容。`translate_child_cursor`のページ分のtxt。
    pub(crate) translate_child_ocr_lines: Vec<String>,
    /// 子ウィンドウで選択中の原文言語。未設定(None)ならOCR/翻訳プロンプトへは反映しない。
    pub(crate) translate_child_source_lang: Option<crate::translate::TranslateLang>,
    /// 子ウィンドウで選択中の翻訳先言語。未設定(None)なら翻訳を実行できない。
    pub(crate) translate_child_target_lang: Option<crate::translate::TranslateLang>,
    /// 保存済み翻訳データが記録している言語ペア（アーカイブを開いた/翻訳を保存した時点の
    /// スナップショット）。現在UIで選択中の言語ペアとの食い違いをUIへ警告表示するために使う。
    pub(crate) translate_child_saved_lang_meta: Option<(crate::translate::TranslateLang, crate::translate::TranslateLang)>,
    /// 子ウィンドウ右ペイン(翻訳結果)の表示内容。OCRとは完全に独立した処理単位・状態。
    pub(crate) translate_child_translation_lines: Vec<String>,
    pub(crate) translate_translate_rx: Option<mpsc::Receiver<crate::translate::TranslateMsg>>,
    pub(crate) translate_translate_status: Option<String>,
    /// 実行中の翻訳リクエストがどのページ宛てか。OCRのinflight_keyと同じ理由で保持する。
    pub(crate) translate_translate_inflight_key: Option<(PathBuf, usize)>,
    /// 実行中の翻訳リクエストで使った言語ペア。完了時にアーカイブ単位の言語メタとして
    /// 保存するために、リクエスト開始時点の値を保持しておく。
    pub(crate) translate_translate_inflight_lang: Option<(crate::translate::TranslateLang, crate::translate::TranslateLang)>,
    /// 原文言語判定リクエストの受信チャネル・ステータス表示。[言語判定]ボタンが
    /// 押された時だけ発火する（自動実行はしない）。
    pub(crate) translate_lang_detect_rx: Option<mpsc::Receiver<crate::translate::LangDetectMsg>>,
    pub(crate) translate_lang_detect_status: Option<String>,
    /// 判定結果が現在の原文/翻訳先設定と食い違う場合の確認待ち状態。Some中はUIに
    /// 「判定結果を設定」「現在の設定を維持」の選択を出し、ユーザーが選ぶまで反映しない。
    pub(crate) translate_lang_detect_pending: Option<crate::translate::TranslateLang>,
    /// 直近に子ウィンドウの原文/翻訳先言語を保存済みメタから同期したアーカイブパス。
    /// アーカイブが変わった時だけ復元処理を行うためのキャッシュ。
    pub(crate) translate_child_lang_synced_for: Option<PathBuf>,
    /// 直近に自動オープン判定を行ったアーカイブパス（同一アーカイブ内での毎フレーム
    /// 再チェックを避けるためのキャッシュ）。
    pub(crate) translate_window_autocheck_done_for: Option<PathBuf>,
    /// ビューアウィンドウをフォーカス前面に出すフラグ
    viewer_focus_requested: bool,
    /// ビューアー窓を画面中央へ戻す要求（メニューバーの「ビューアー復帰」）。winit_app が取り出して実行する
    viewer_recover_requested: bool,
    pub(crate) show_hidden: bool,
    /// サムネカード下部の情報帯の表示量（メニューバーの1ボタンで循環）。
    pub(crate) card_info_mode: CardInfoMode,
    /// 評価帯（info2）の表示量
    pub(crate) card_rating_mode: CardRatingMode,
    /// 中央部の表示モード（カード／リスト／一覧）。全タブ共通。
    pub(crate) view_mode: view_mode::ExplorerViewMode,
    /// リストの列幅（サムネ列を除く6列）。全モード・全タブ共通で保存する。
    pub(crate) list_cols: list_columns::ListColumns,
    /// リスト本体の横スクロール量（固定の列見出しを同じだけずらすため、直前のフレームの値）。
    list_scroll_x: f32,
    /// 情報帯の「更新日時」行に使う日付書式。設定ダイアログのエクスプローラータブで編集。
    pub(crate) card_date_format: crate::card_date_format::CardDateFormat,
    /// 情報帯の見た目（背景色・透過度・文字色・文字サイズ）。今は Default 固定。
    pub(crate) card_info_style: CardInfoStyle,
    /// カード帯のカスタム書式・有効な導線・背景の透過度（state に保存。従来方式の選択は card_info_mode / card_rating_mode）
    pub(crate) card_band: crate::card_band::BandSettings,
    /// カード帯設定ダイアログ（開いている間のドラフト）
    card_band_dialog: card_band_dialog_ui::CardBandDialog,
    /// 情報帯の行が帯幅を超えた時のホバー横スクロール状態: (対象パス, ホバー開始時刻)。
    pub(crate) card_info_hover: Option<(PathBuf, std::time::Instant)>,
    /// 可視カードぶんだけ遅延取得するファイルメタデータのキャッシュ: パス → (更新日時, サイズbytes)。
    /// スキャンで archives を作り直すたびにクリアする。
    pub(crate) archive_meta_cache: HashMap<PathBuf, (std::time::SystemTime, u64)>,
    /// 評価帯（info2）用の評価・訪問キャッシュ。値の None = レコード不在（一度も開いていない）。
    /// スキャン時に現在フォルダぶんを一括ロードし、横断一覧のカードは描画時に遅延取得する。
    /// ビューアが評価・訪問を書いたら該当パスを即更新する。
    pub(crate) archive_rating_cache: HashMap<PathBuf, Option<crate::spread_state::ArchiveRating>>,
    sort_key: ExplorerSortKey,
    sort_ascending: bool,
    /// 第2ソートセット（スコア／訪問回数）。ON のときは第1セット（sort_key）がサブ軸になる
    rating_sort: crate::explorer_sort::RatingSort,
    /// サムネグリッドの統一カーソル位置（↑/サブフォルダ/アーカイブを貫通）
    grid_cursor: Option<GridEntry>,
    selected_archive_index: Option<usize>,
    selected_archive_meta: Option<(std::time::SystemTime, u64)>,
    /// Ctrl/Shift併用による複数選択の集合（archivesへのインデックス）。
    /// 空 = 単一選択モード。非空時は selected_archive_index も含めて保持する。
    multi_selected: std::collections::HashSet<usize>,
    /// Shift範囲選択の起点インデックス。
    select_anchor: Option<usize>,
    /// サムネフィルタ: 有効フラグ・入力文字列・絞り込み後の archives インデックス一覧
    filter_enabled: bool,
    filter_text: String,
    /// 評価フィルタ（文字列フィルタとAND結合。チェックボックスで一括ON/OFF）
    rating_filter: crate::rating_filter::RatingFilter,
    filtered_indices: Vec<usize>,
    /// 検索結果の履歴（新しい実行が先頭。セッション内のみ保持）
    search_history: Vec<SearchResultEntry>,
    /// 履歴内で選択中の位置（Someなら中央ペインにその結果を表示）
    search_selected: Option<usize>,
    /// 検索条件フォームの入力状態
    search_form: SearchFormState,
    search_form_focus: SearchFormFocus,
    search_form_focus_request: bool,
    search_date_start_calendar: calendar_gui::CalendarGui,
    search_date_end_calendar: calendar_gui::CalendarGui,
    search_calendar_today: calendar_gui::LocalDate,
    /// true: 検索実行中（完了までは多重実行不可、検索開始ボタンを無効化する）
    search_running: bool,
    /// 検索ワーカーからの結果受信チャンネル（実行中のみSome）
    search_pending: Option<mpsc::Receiver<Vec<PathBuf>>>,
    /// 実行中の検索を開始した時点のフォーム入力。
    search_pending_form: Option<SearchFormState>,
    /// 旧モードの実行中の検索について、保存した条件の行の時刻（完了時に履歴の行へ引き継ぐ）。
    search_pending_saved_at: Option<i64>,
    /// 新モードの検索ジョブ（実行中のみSome）。タブを切り替えても、アプリ本体が持つので継続する。
    /// 結果は履歴の実行中エントリ（`running`）へ溜まる。
    search_job: Option<crate::ledger_search::LedgerSearchJob>,
    /// 新モードの検索結果の各ファイルの重複マーカー（保存済みの分を、ファイルIDで読んだもの。キー = フルパス）。
    /// 検索タブで新モードの結果を表示している間だけ持つ。読み取り専用の表示で、検出や照合は動かさない。
    cross_markers: HashMap<PathBuf, crate::duplicate_marker::DirMarker>,
    /// 新モードの検索結果の各ファイルのID（キー = フルパス）。重複マーカーと「？」の引き当てに使う。
    cross_hit_ids: HashMap<PathBuf, u64>,
    /// 新モードの検索結果の「？」（保存済みハッシュによる、表示中の行だけの遅延照合）の状態と専用スレッド。
    sim_cross: similar_cross::SimilarCrossState,
    sim_cross_worker: Option<similar_cross::SimilarCrossWorker>,
    /// 検索タブを離れたときに見ていた履歴の行（`SearchResultEntry::uid`）。検索タブへ戻ったとき、その行の結果を出し直す。
    search_resume_uid: Option<u64>,
    /// 新モードの「注意点」ダイアログを開いているか。
    search_notice_open: bool,
    /// Some(_) の間、中央グリッドは実ディレクトリではなく選択中の検索結果
    /// （search_history[idx]）のフラット一覧を表示している。
    viewing_search: Option<usize>,
    explorer_cols: usize,
    explorer_scroll_offset: f32,
    explorer_viewport_h: f32,
    /// 列数が変わった時（タグパネル開閉・リサイズ）に見ていた位置を保つための基準カード
    grid_anchor: grid_anchor::GridScrollAnchor,
    /// 直前のフレーム末尾のレイアウトと見え方（カード↔リスト・サイズ変更時の位置補正用）
    layout_snapshot: Option<layout_anchor::Snapshot>,
    /// フォルダ名ラベルの1秒ホバー救済用: (対象パス, ホバー開始時刻)
    folder_label_hover: Option<(PathBuf, std::time::Instant)>,
    /// ステータスウィンドウ表示フラグ（[stat] ボタンでトグル）
    show_status_window: bool,
    /// ヘルプ（ツールチップ）表示フラグ（[?] ボタンでトグル）。永続化しない
    help_enabled: bool,
    /// 「フォルダ本アクセス」トグル。ONの間、条件を満たすフォルダに入ると
    /// 通常の一覧表示の代わりに仮想アーカイブとしてビューアーを開く。永続化しない（毎回OFF起動）。
    folder_book_access_enabled: bool,
    /// 便利機能メニューの開閉。非永続。
    convenience_menu_open: bool,
    /// 便利機能メニュー内のキーボードカーソル（CONVENIENCE_ITEMS の添字）。マウスで開いた間は None。
    convenience_menu_cursor: Option<usize>,
    status_window_data: Arc<Mutex<crate::view_status::StatusData>>,
    /// ステータスデータを最後に更新した時刻（1秒間隔制御用）
    last_status_update: std::time::Instant,
    /// 各 View から controller 経由でセットされる即時更新要求フラグ
    status_update_requested: Arc<std::sync::atomic::AtomicBool>,
    /// バックグラウンドワーカーから ROOT を起こす（イベント駆動再描画）ために保持する ctx
    egui_ctx: egui::Context,
    /// UIベースカラー（ダーク／ライト）。`nekoviewer.state` の `theme` に保存する。
    /// 全窓へ適用する（窓ごとの Context へは winit_app の render 直前に行き渡らせる）。
    theme_mode: crate::ui_theme::ThemeMode,
    /// ビューアー窓自身の ctx（render_viewer 毎フレーム更新）。OCR/翻訳子ウィンドウから
    /// ページ送りで共有 ViewerState を書き換えた際、独立 Context のビューアー窓を
    /// 起こす（request_repaint）ために保持する。
    viewer_egui_ctx: Option<egui::Context>,
    /// OCR/翻訳子ウィンドウ自身の ctx（render_translate_window 毎フレーム更新）。
    /// ビューアー窓側の通常のページ送り（子ウィンドウの操作を介さない）で子ウィンドウを
    /// 起こす（request_repaint）ために保持する。
    translate_egui_ctx: Option<egui::Context>,
    /// 直近にrender_viewerが観測した親の可視ページ集合。変化を検知したら子ウィンドウを起こす。
    translate_last_seen_parent_keys: Vec<(PathBuf, usize)>,
    /// フェーズ6: viewer_cfg.redecode_trigger_seq のうち処理済みの値（変化検知用）
    resize_redecode_last_seq: u64,
    /// フェーズ6: デバウンス期限（この時刻を過ぎたら再デコード発火）。None = 待ち無し
    resize_redecode_deadline: Option<std::time::Instant>,
    /// フェーズ6: 直近の再デコードで決まった、以降のデコード要求(先読み含む)に使うターゲットサイズ。
    /// None = 無制限(原寸、zoom_actual時)。起動直後の既定値は従来の固定上限と同じ。
    decode_target: Option<(u32, u32)>,
    /// 画面表示のフォールバックとして採用する確定世代。
    active_decode_generation: u64,
    /// 最新サイズを準備中の世代。完成ページはactiveより優先表示する。
    preparing_decode_generation: Option<u64>,
    /// 新しい世代番号の発行元。通常はpreparing、未準備時はactiveと同じ。
    decode_generation: u64,
    /// 項目(D): viewer_cfg.exif_orientation_enabled の変化検知用（設定ダイアログ・
    /// ビューアーツールバーのチェックボックス、どちらの経路で変更されても拾えるようにする）。
    exif_orientation_enabled_last_seen: bool,
    /// viewer_cfg.magnifier_on の変化検知用（ON/OFFで即時に再デコードを発火する）。
    magnifier_on_last_seen: bool,
    /// 虫眼鏡中のフィット基準軸の変化検知用（デコード目標が変わるので再デコードを発火する）。
    fit_mode_last_seen: crate::magnifier::FitMode,
    /// viewer_cfg.image_filter の変化検知用（exif_orientation_enabled_last_seenと同じ方式）。
    image_filter_last_seen: crate::image_filter::ImageFilterSettings,
    /// P8（等倍に近い縮小のスキップ）設定の変化検知用。
    near_unity_skip_last_seen: bool,
    /// viewer_cfg.tool_palette.visible の変化検知用。エクスプローラーメニューのトグルで
    /// 変更された値をビューアー側（開きっぱなしのViewerState）へライブ反映するのに使う。
    tool_palette_visible_last_seen: bool,
}

mod archive_info_cache;
mod detail_mode;
mod detail_pages;
mod tag_scan;
mod tag_scan_perf;
mod tag_confirm;
mod tag_trial_ui;
mod tag_master_gen_ui;
mod tag_danger_ui;
mod tag_learning_ui;
mod tag_rules_ui;
mod tag_menu_ui;
mod scan;
mod folder_sort;
mod workers;
mod viewer_host;
mod input;
mod panels;
mod convenience_menu;
mod favorites_ui;
mod real_dir_stash;
mod tab_position;
mod virtual_ui;
mod tag_search_ui;
mod tree_sort_ui;
mod real_tree_sort;
mod bulk_settings_ui;
mod search_ui;
mod search;
mod search_new;
mod goto_virtual;
mod similar_cross;
mod search_history_ui;
#[cfg(feature = "test-control")]
mod test_explore;
mod status;
mod nav_icons;
mod calendar_gui;
mod open_progress;
mod help;
mod dev_db_tools;
mod idle_thumb;
mod perf_fixture_ui;
mod identity_worker;
mod identity_resolution_ui;
mod backup_failure_ui;
mod release_notice_ui;
mod card_band_dialog_ui;
mod card_band_paint;
mod reveal_ui;
mod relink_ui;
mod key_search_ui;
mod db_backup_ui;
mod unreachable_clean_ui;
mod grid_anchor;
mod view_mode;
mod selection;
mod list_view;
mod list_columns;
mod list_attr_ui;
mod list_edit_lock;
mod list_edit_ui;
mod dup_marker_ui;
mod marker_probe;
mod marker_compare;
mod similar_view;
mod dismissed_window;
mod detail_window;
mod thumb_hash_worker;
mod db_bulk_update;
mod db_bulk_update_ui;
mod layout_anchor;

#[cfg(test)]
mod glyph_audit;


impl NekoviewApp {
    pub fn new(start_dir: PathBuf, mut config: AppConfig, viewer_slots: [Option<WindowSlot>; 4], sort_state: SortState, viewer_cfg: ViewerConfig, show_hidden: bool, card_info_mode: &str, card_rating_mode: &str, card_date_format: crate::card_date_format::CardDateFormat, card_band: crate::card_band::BandSettings, translate_cfg: crate::translate::TranslateConfig, tab_positions: crate::gui_config::TabPositions, tree_sorts: crate::tree_sort::TreeSorts, tag_panel_open: bool, tag_preview_high_quality: bool, explorer_view_mode: &str, explorer_list_cols: &str, explorer_sim_threshold: &str, explorer_detail_layout: &str, theme_mode: crate::ui_theme::ThemeMode, open_target: Option<PathBuf>, ctx: egui::Context) -> Self {
        // 「前回フォルダに復帰」がオフなら、他のフォルダ系タブの保存位置も復元しない（既定に戻す）
        let tab_positions = if config.startup.use_last_dir {
            tab_positions
        } else {
            // 左ペイン幅はレイアウト設定なので、位置を捨てても残す
            crate::gui_config::TabPositions {
                tag_search_left_width: tab_positions.tag_search_left_width,
                tag_search_mode: tab_positions.tag_search_mode,
                ..Default::default()
            }
        };
        // timeのローカルオフセット取得は、Unixでは他スレッド起動前に行う必要がある。
        let local_today = calendar_gui::LocalDate::today_local();
        let (cache_max, cache_min, file_cache_max) = crate::cache::resolve_cache_budgets(config.cache_total_mb);
        let ring_bounds = (config.anim_ring_min_frames, config.anim_ring_max_frames);
        let frame_hard_limit_bytes = config.anim_frame_hard_limit_mb * 1024 * 1024;
        // 長辺px上限のみ指定し、正方形の箱として resize_for_display に渡す。
        // fit-within(縦横比維持)なので短辺は箱の中に自動的に収まる。
        let max_decode_target = (config.max_decode_edge, config.max_decode_edge);
        let config_root = config.config_root.clone();
        // DBを開くと無ければ作られるので、新規インストールの判定は開く前に行う。
        let db_existed = crate::dev_db_backup::db_path(&config_root).exists();
        let (spread_db, backup_failure) = backup_failure_ui::open_spread_db_with_backup(&config_root);
        // 旧版からの更新なら注意ダイアログを出す。出さない起動では、前回起動バージョンを今のものへ更新する
        // （出す場合は、ダイアログのOKで更新する）。
        let current_version = env!("CARGO_PKG_VERSION");
        let release_notice_pending = crate::release_notice::should_show(&config.last_run_version, current_version, db_existed);
        if !release_notice_pending {
            config.last_run_version = current_version.to_string();
        }
        // 試用中（仮マスターが残っている）なら、仮マスターから始める。読めなければ破棄して本物に戻す。
        let mut tag_trial_active = crate::tag_manager::trial_exists(&config_root);
        let trial_loaded = if tag_trial_active { crate::tag_manager::load_slot(&config_root, crate::tag_manager::Slot::Trial) } else { None };
        if tag_trial_active && trial_loaded.is_none() {
            crate::log_common!("[tag-trial] 仮マスターを読めないので破棄して本物に戻す");
            let _ = crate::tag_manager::discard_trial(&config_root);
            tag_trial_active = false;
        }
        let (mut tag_manager_categories, mut tag_manager_next_tier_id) = trial_loaded
            .or_else(|| crate::tag_manager::load(&config_root))
            .unwrap_or_else(crate::tag_manager::default_state);
        // システムカテゴリ（アーカイブ形式）が無ければ、初期要素つきで作って保存する。
        if crate::tag_master::TagMaster::new(&mut tag_manager_categories, &mut tag_manager_next_tier_id)
            .ensure_system_categories()
        {
            let slot = if tag_trial_active { crate::tag_manager::Slot::Trial } else { crate::tag_manager::Slot::Real };
            crate::tag_manager::save_slot(&config_root, slot, &tag_manager_categories, tag_manager_next_tier_id);
        }
        let tag_learned = tag_learning_ui::load_learned(&config_root);
        let tag_model = tag_learning_ui::train_model(&tag_learned, &config.tag_match);
        // ルールファイルが無い初回だけ、初期ルール（すべて「無効」）を置く。壊れている・新しい版のファイルは、上書きしない。
        let tag_rules = match crate::tag_rules::RuleSet::load(&config_root) {
            Some(set) => set,
            None if !crate::tag_rules::RuleSet::file_exists(&config_root) => {
                let set = crate::tag_rules::RuleSet::with_initial_rules();
                set.save(&config_root);
                set
            }
            None => crate::tag_rules::RuleSet::default(),
        };
        let candidate_rules = crate::candidate_rules::CandidateRules::load(&config_root);
        let (tag_main_options, tag_attr_options) = crate::tag_manager::derive_tag_options(&tag_manager_categories);
        let tag_main_selected = tag_main_options.first().map(|(id, _)| *id);
        let mut tag_attr_selected: Vec<u64> = Vec::new();
        let _ = crate::tag_manager::enforce_single_select(&tag_manager_categories, &mut tag_attr_selected);
        // システム連動は使わず、保存値（既定ダーク）を明示的に渡す。
        theme_mode.apply(&ctx);
        let settings_draft = SettingsDraft::from_current(&config, &viewer_cfg, show_hidden, card_date_format, &translate_cfg);
        // viewer_cfg は下でArc<Mutex<..>>へムーブするため、そこで必要な値は先に控えておく
        // （config_root等、他のconfig系フィールドと同じ扱い）。
        let redecode_trigger_seq = viewer_cfg.redecode_trigger_seq;
        let exif_orientation_enabled = viewer_cfg.exif_orientation_enabled;
        let image_filter_snapshot = crate::image_filter::normalize_for_change_detection(viewer_cfg.image_filter);
        let viewer_cfg_near_unity_skip = viewer_cfg.near_unity_skip_enabled;
        let tool_palette_visible_snapshot = viewer_cfg.tool_palette.visible;
        let (req_tx, res_rx) = spawn_worker(config.viewer_filter.to_image_filter(), config.resolved_decode_threads(), ctx.clone(), cache_max, ring_bounds, frame_hard_limit_bytes);
        let (thumb_req_tx, thumb_res_rx, thumb_session) =
            spawn_thumb_worker(config.resolved_decode_threads(), ctx.clone());
        crate::cache::set_thumb_cache_root(config.cache_root());
        let (entry_thumb_req_tx, entry_thumb_res_rx) = spawn_entry_thumb_worker(config.thumb_filter.to_image_filter(), config.resolved_decode_threads(), ctx.clone());
        let (file_cache_req_tx, file_cache_res_rx) = spawn_file_cache_worker(ctx.clone(), file_cache_max);
        // gvfs の一覧はバックグラウンド取得（起動後に poll_gvfs_list で反映）。起動フォルダが
        // SMB 配下のときだけ、ツリールートを決めるためにパスからマウント大元を I/O なしで補う。
        let mut drives = list_local_drives();
        let gvfs_mount_entries: Vec<MountEntry> = crate::fs::mount::network_mount_root(&start_dir)
            .and_then(|root| crate::fs::mount::smb_mount_entry(&root))
            .into_iter()
            .collect();
        drives.extend(gvfs_mount_entries.iter().cloned());

        // start_dir を含むドライブのパスをツリーのルートにする
        let tree_root = drives
            .iter()
            .filter(|d| start_dir.starts_with(&d.path))
            .max_by_key(|d| d.path.components().count())
            .map(|d| d.path.clone())
            .unwrap_or_else(|| {
                std::env::var("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|_| PathBuf::from("/"))
            });

        // ツリールートのサブディレクトリをバックグラウンドで取得
        let tree_scan_pending = Some(TreeScanPending {
            path: tree_root.clone(),
            rx: dir::spawn_scan_subdirs(tree_root.clone(), {
                let c = ctx.clone();
                move || c.request_repaint()
            }),
        });

        // 段階5: 旧 1Hz ティッカースレッド＋ROOT 外部ウェイクは撤去。debug のステータス窓は
        // 独立 OS 窓になり、render_status 内の request_repaint_after(1s) で自分自身を 1Hz で
        // 起こし続ける（winit ループがその予定で WaitUntil する）。

        let initial_thumb_size = config.thumb_size;
        let initial_thumb_filter = config.thumb_filter.thumbnail_cache_id();
        let mut app = Self {
            config,
            current_dir: start_dir,
            subdirs: Vec::new(),
            subdir_mtimes: HashMap::new(),
            archives: Vec::new(),
            tree_root,
            tree_expanded: HashSet::new(),
            tree_children: HashMap::new(),
            tree_mtimes: HashMap::new(),
            tree_mtimes_rx: None,
            folder_pane_tab: FolderPaneTab::RealTree,
            virtual_state: virtual_ui::VirtualState::new(),
            focused_pane: FocusPane::TreeTab,
            tree_cursor: None,
            drive_cursor: None,
            favorite_cursor: None,
            menu_cursor: 0,
            sort_menu_open: false,
            sort_menu_cursor: None,
            favorite_folders: Vec::new(),
            favorite_selected: FavoriteSelection::None,
            favorite_dialog: None,
            favorite_delete_confirm: None,
            relink_dialog: None,
            key_menu: None,
            key_pick: None,
            key_notice: None,
            key_search_pending: None,
            tag_search_pending: None,
            tag_chip_menu: None,
            tag_search_filter: String::new(),
            tag_search_filter_focus_frame: None,
            relink_job: None,
            favorite_unset_confirm: None,
            db_restore_confirm: None,
            unreachable_clean: None,
            db_bulk: None,
            favorite_detail_dialog: None,
            sort_condition_dialog: None,
            bookmark_setting_dialog: None,
            spread_setting_dialog: None,
            rating_setting_dialog: None,
            viewing_favorites: None,
            viewing_dir: None,
            viewing_virtual_node: None,
            real_dir_stash: real_dir_stash::RealDirStash::default(),
            virtual_link_broken: false,
            cd_summary: None,
            cd_summary_rx: None,
            cd_summary_updated_at: None,
            cache_db: None,
            archive_info: Default::default(),
            cache_neko_dir: None,
            spread_db,
            backup_failure,
            release_notice_pending,
            exit_requested: false,
            spread_states: HashMap::new(),
            archive_sort_states: HashMap::new(),
            favorite_states: HashMap::new(),
            dir_markers: HashMap::new(),
            marker_seen: HashSet::new(),
            marker_seen_dir: None,
            marker_icon_hits: HashMap::new(),
            reveal_icon_hits: HashMap::new(),
            goto_real_hits: HashMap::new(),
            goto_virtual_hits: HashMap::new(),
            virtual_lookup: HashMap::new(),
            virtual_lookup_loaded: false,
            pending_goto_virtual: None,
            goto_virtual_menu: None,
            pending_goto_real: None,
            detail_icon_hits: HashMap::new(),
            detail_window: None,
            marker_popup: None,
            dup_filter: false,
            dup_show_dismissed: false,
            dup_sort: false,
            thumb_hash: thumb_hash_worker::ThumbHashWorker::spawn(ctx.clone()),
            dismissed_window: None,
            pending_similar_entry: None,
            sim_matches: HashMap::new(),
            sim_threshold_pct: dup_marker_ui::sim_pct_from_state(explorer_sim_threshold),
            list_edit_lock: list_edit_lock::ListEditLock::default(),
            list_edit_hits: Vec::new(),
            list_edit_dirty: false,
            sim_filter: false,
            sim_icon_hits: HashMap::new(),
            marker_probe: marker_probe::MarkerProbeWorker::spawn(ctx.clone()),
            marker_presence: HashMap::new(),
            marker_probe_requested: HashSet::new(),
            marker_compare: marker_compare::MarkerCompareWorker::spawn(ctx.clone()),
            marker_compare_states: HashMap::new(),
            marker_compare_jobs: HashMap::new(),
            marker_compare_stamps: HashMap::new(),
            viewing_similar: None,
            similar_token: 0,
            similar_saved_mode: None,
            similar_was_focused: true,
            similar_return: None,
            similar_entry_order: Vec::new(),
            return_anchor: None,
            selection_scroll_pending: false,
            similar_dismiss_confirm: None,
            cross_view_favorite_markers: HashMap::new(),
            saved_archive_settings: HashMap::new(),
            network_unreachable_mounts: HashSet::new(),
            mount_check_pending: Vec::new(),
            thumbnails: HashMap::new(),
            thumb_req_tx,
            thumb_res_rx,
            thumb_session,
            thumb_pending: HashSet::new(),
            thumb_stale_textures: HashSet::new(),
            thumb_trace: HashMap::new(),
            thumb_trace_count: 0,
            thumb_trace_sum_ms: 0.0,
            thumb_trace_max_ms: 0.0,
            thumb_trace_first_sent: None,
            thumb_display_requested: HashSet::new(),
            thumb_queue: VecDeque::new(),
            thumb_priority_queue: VecDeque::new(),
            thumb_queued: HashSet::new(),
            thumb_missing_queued: HashSet::new(),
            thumb_priority_queued: HashSet::new(),
            thumb_last_user_activity: std::time::Instant::now(),
            idle_last_activity: std::time::Instant::now(),
            idle_op_tracker: idle_thumb::OperationTracker::default(),
            idle_thumb: idle_thumb::IdleThumb::new(),
            thumb_visible_order_range: None,
            thumb_queue_built_at: std::time::Instant::now(),
            thumb_generation_state: crate::neko_dir::ThumbnailGenerationState {
                requested_edge: initial_thumb_size,
                requested_filter: initial_thumb_filter,
            },
            entry_thumb_req_tx,
            entry_thumb_res_rx,
            viewer: Arc::new(Mutex::new(None)),
            viewer_cfg: Arc::new(Mutex::new(viewer_cfg)),
            drives,
            gvfs_mount_entries,
            gvfs_list_pending: None,
            page_cache: Arc::new(Mutex::new(PageCache::new(cache_max, cache_min))),
            file_cache: FileCache::new(file_cache_max),
            file_cache_req_tx,
            file_cache_res_rx,
            file_cache_pending: HashSet::new(),
            deferred_archive_requests: HashMap::new(),
            req_tx,
            res_rx: Arc::new(Mutex::new(res_rx)),
            pending_loads: Arc::new(Mutex::new(HashSet::new())),
            failed_loads: HashSet::new(),
            scan_state: ScanState::Idle,
            tree_scan_pending,
            tree_reload_pending: None,
            tree_autofocus: None,
            tree_autofocus_pending: None,
            tree_autofocus_scroll_pending: false,
            tree_autofocus_notify_abort: false,
            window_size: (1024, 768),
            viewer_slots,
            raw_image_files: std::collections::HashSet::new(),
            pending_open_target: open_target,
            invalid_archives: std::collections::HashSet::new(),
            thumb_failed: std::collections::HashSet::new(),
            app_toast: None,
            sticky_toast: None,
            cache_budget_bytes: cache_max,
            anim_ring_bounds: ring_bounds,
            memory_warning_open: false,
            pending_open: None,
            open_at_entry: None,
            open_trace: None,
            tag_scan_job: None,
            tag_scan_mode_pending: tag_scan::TagScanMode::Full,
            tag_scan_mode: tag_scan::TagScanMode::Full,
            tag_incr_info: None,
            tag_incr_first: None,
            tag_scan_assumed_pending: Vec::new(),
            tag_scan_assumed: Vec::new(),
            tag_scan_result: None,
            tag_confirm: None,
            tag_apply_job: None,
            tag_trial_dialog: None,
            tag_discard_job: None,
            tag_trial_notified: false,
            settings_open: false,
            settings_tab: SettingsTab::Common,
            settings_draft,
            identity_worker: identity_worker::IdentityWorker::spawn(ctx.clone()),
            identity_verifying: HashSet::new(),
            identity_priority_sent: HashSet::new(),
            identity_dirty: false,
            identity_resolve_ui: Default::default(),
            identity_progress: None,
            identity_pending_count: 0,
            identity_backfill_started: false,
            identity_sweep_due: std::time::Instant::now() + identity_worker::SWEEP_FIRST_DELAY,
            dev_db_ui: dev_db_tools::DevDbUiState::load(&config_root),
            perf_fixture_ui: perf_fixture_ui::PerfFixtureUi::default(),
            translate_cfg,
            tab_positions,
            tree_sorts,
            tree_sort_dialog: None,
            detail_mode: detail_mode::DetailModeState::from_state_str(explorer_detail_layout),
            tag_panel_open,
            tag_panel_width: 280.0,
            tag_panel_edit_expanded: false,
            reveal_dialog: None,
            reveal_pending: Vec::new(),
            tag_main_options,
            tag_main_selected,
            tag_main_edit_toggle: false,
            tag_attr_options,
            tag_attr_selected,
            tag_edit_filter_draft: String::new(),
            tag_edit_filter: String::new(),
            tag_edit_filter_focus_frame: None,
            tag_edit_collapsed: std::collections::HashSet::new(),
            tag_attr_dormant: Vec::new(),
            tag_binding_path: None,
            tag_preview_high_quality,
            tag_preview_texture: None,
            tag_preview_pending: None,
            tag_preview_want: None,
            tag_manager_open: false,
            tag_search_enabled: std::collections::HashSet::new(),
            tag_search_view_open: false,
            tag_search_scan: None,
            tag_search_running: false,
            tag_search_unconfirmed: 0,
            tag_manager_area_rect: egui::Rect::NOTHING,
            tag_manager_categories,
            tag_manager_next_tier_id,
            tag_learned,
            tag_model,
            tag_rules,
            candidate_rules,
            tag_learn: None,
            tag_rules_open: false,
            tag_entry_menu_open: false,
            tag_rules_del_ask: None,
            tag_rules_copy_src: None,
            tag_rules_editor: None,
            tag_trial_active,
            tag_manager_selected_category: Some(0),
            tag_manager_delete_confirm: None,
            tag_master_gen_ui: None,
            tag_master_gen_btn_rect: egui::Rect::NOTHING,
            tag_danger_open: false,
            tag_danger_btn_rect: egui::Rect::NOTHING,
            tag_danger_clear_stage: 0,
            tag_danger_recovery_ask: 0,
            tag_manager_session_snapped: std::cell::Cell::new(false),
            tag_manager_editing_element: None,
            tag_manager_editing_buffer: String::new(),
            tag_manager_editing_focus_pending: false,
            tag_manager_editing_category_name: None,
            tag_manager_editing_category_buffer: String::new(),
            tag_manager_editing_category_focus_pending: false,
            tag_manager_bulk_input: String::new(),
            translate_conn_rx: None,
            translate_conn_status: None,
            translate_conn_verified: false,
            translate_conn_verified_url: None,
            translate_ocr_rx: None,
            translate_ocr_status: None,
            translate_window_open: false,
            translate_window_always_on_top: false,
            translate_child_cursor: None,
            translate_child_ocr_lines: Vec::new(),
            translate_child_source_lang: None,
            translate_child_target_lang: None,
            translate_child_saved_lang_meta: None,
            translate_child_translation_lines: Vec::new(),
            translate_translate_rx: None,
            translate_translate_status: None,
            translate_translate_inflight_key: None,
            translate_translate_inflight_lang: None,
            translate_lang_detect_rx: None,
            translate_lang_detect_status: None,
            translate_lang_detect_pending: None,
            translate_child_lang_synced_for: None,
            translate_window_autocheck_done_for: None,
            translate_ocr_inflight_key: None,
            translate_ocr_queue: std::collections::VecDeque::new(),
            viewer_focus_requested: false,
            viewer_recover_requested: false,
            show_hidden,
            card_info_mode: CardInfoMode::from_state_str(card_info_mode),
            card_rating_mode: CardRatingMode::from_state_str(card_rating_mode),
            view_mode: view_mode::ExplorerViewMode::from_state_str(explorer_view_mode),
            list_cols: list_columns::ListColumns::from_state_str(explorer_list_cols),
            list_scroll_x: 0.0,
            card_date_format,
            card_info_style: CardInfoStyle {
                band_color: egui::Color32::from_black_alpha(crate::card_band::band_alpha(card_band.transparency_pct)),
                ..CardInfoStyle::default()
            },
            card_band,
            card_band_dialog: Default::default(),
            card_info_hover: None,
            archive_meta_cache: HashMap::new(),
            archive_rating_cache: HashMap::new(),
            sort_key: ExplorerSortKey::from_state_key(&sort_state.key),
            sort_ascending: sort_state.ascending,
            rating_sort: sort_state.rating,
            grid_cursor: None,
            selected_archive_index: None,
            selected_archive_meta: None,
            multi_selected: std::collections::HashSet::new(),
            select_anchor: None,
            filter_enabled: true,
            filter_text: String::new(),
            rating_filter: crate::rating_filter::RatingFilter::default(),
            filtered_indices: Vec::new(),
            // 保存された検索条件を、結果を持たない行として並べる（選ぶと条件を復元して再走査する）。
            search_history: search_history_ui::load_restored_history(&config_root),
            search_selected: None,
            search_form: SearchFormState::default(),
            search_form_focus: SearchMode::default().first_field(),
            search_form_focus_request: false,
            search_date_start_calendar: calendar_gui::CalendarGui::new(local_today),
            search_date_end_calendar: calendar_gui::CalendarGui::new(local_today),
            search_calendar_today: local_today,
            search_running: false,
            search_pending: None,
            search_pending_form: None,
            search_pending_saved_at: None,
            search_job: None,
            cross_markers: HashMap::new(),
            cross_hit_ids: HashMap::new(),
            sim_cross: similar_cross::SimilarCrossState::default(),
            sim_cross_worker: None,
            search_resume_uid: None,
            search_notice_open: false,
            viewing_search: None,
            explorer_cols: 1,
            explorer_scroll_offset: 0.0,
            explorer_viewport_h: 0.0,
            grid_anchor: Default::default(),
            layout_snapshot: None,
            folder_label_hover: None,
            show_status_window: false,
            help_enabled: false,
            folder_book_access_enabled: false,
            convenience_menu_open: false,
            convenience_menu_cursor: None,
            status_window_data: Arc::new(Mutex::new(crate::view_status::StatusData::default())),
            last_status_update: std::time::Instant::now(),
            status_update_requested: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            egui_ctx: ctx,
            theme_mode,
            viewer_egui_ctx: None,
            translate_egui_ctx: None,
            translate_last_seen_parent_keys: Vec::new(),
            resize_redecode_last_seq: redecode_trigger_seq,
            resize_redecode_deadline: None,
            decode_target: Some(max_decode_target),
            active_decode_generation: 0,
            preparing_decode_generation: None,
            decode_generation: 0,
            exif_orientation_enabled_last_seen: exif_orientation_enabled,
            magnifier_on_last_seen: false,
            fit_mode_last_seen: crate::magnifier::FitMode::Contain,
            image_filter_last_seen: image_filter_snapshot,
            near_unity_skip_last_seen: viewer_cfg_near_unity_skip,
            tool_palette_visible_last_seen: tool_palette_visible_snapshot,
        };
        app.start_scan();
        app.refresh_favorite_folders();
        // 起動フォルダをディレクトリツリー側にも同期する。ドライブルート→現在地までを
        // 1階層ずつ逐次展開し、現在地ノードに現在地マーカー（赤反転）を点け、ツリー
        // ビューの外にあればビューポート内へ寄せる（poll_tree_autofocus が毎フレーム
        // 進める）。現在地が tree_root 配下でなければ start_tree_autofocus 側で no-op。
        app.viewing_dir = Some(app.current_dir.clone());
        app.start_tree_autofocus(app.current_dir.clone());
        // 起動時点でGVFSマウント一覧の取得を仕込んでおく。結果が届くと各マウントの到達可否確認も
        // 発火するため、ユーザーが最初にリロードを押す頃には判定が終わっている見込みが立ち、
        // 「初回リロードでは切断先が消えない」体感を和らげる。
        app.start_gvfs_list();
        // 最後に選んでいたタブを開く（実ツリー以外のとき。起動処理が済んだ後に切り替える）
        app.restore_active_tab();
        app
    }

    /// カレントディレクトリ・ウィンドウ状態・ソート順・言語・ビューア設定・設定ダイアログで
    /// 編集されうる AppConfig 値をまとめて state ファイルへ書き戻す。
    /// 実ツリータブ自身の位置。仮想ノード表示中は、仮想側へ移る前の実位置（`last_dir` に保存する値）。
    pub(super) fn real_tab_dir(&self) -> &std::path::Path {
        self.real_dir_stash.effective(&self.current_dir)
    }

    pub(crate) fn persist_state(&self) {
        crate::gui_config::save_state(
            &self.config.config_root,
            self.real_tab_dir(), self.window_size, &self.viewer_slots,
            &SortState { key: self.sort_key.as_state_key().to_string(), ascending: self.sort_ascending, rating: self.rating_sort },
            i18n::lang_code(),
            &*self.viewer_cfg.lock().unwrap(),
            self.show_hidden,
            self.card_info_mode.as_state_str(),
            self.card_rating_mode.as_state_str(),
            &self.card_date_format,
            &self.card_band,
            &self.config,
            &self.translate_cfg,
            &self.tab_positions,
            &self.tree_sorts,
            self.tag_panel_open,
            self.tag_preview_high_quality,
            &self.view_mode.as_state_str(),
            &self.list_cols.as_state_str(),
            &self.sim_threshold_pct.to_string(),
            &self.detail_mode.as_state_str(),
            self.theme_mode,
        );
    }
}

#[cfg(test)]
mod search_result_tests {
    use super::{push_search_result, SearchResultEntry};

    #[test]
    fn push_search_result_inserts_newest_at_top() {
        let mut history: Vec<SearchResultEntry> = Vec::new();

        push_search_result(&mut history, SearchResultEntry { label: "1回目".to_string(), hits: vec![], form: Default::default(), ..Default::default() });
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].label, "1回目");

        push_search_result(&mut history, SearchResultEntry { label: "2回目".to_string(), hits: vec![], form: Default::default(), ..Default::default() });
        assert_eq!(history.len(), 2);
        // 新しい実行が最上位、既存分は下に送られる
        assert_eq!(history[0].label, "2回目");
        assert_eq!(history[1].label, "1回目");

        push_search_result(&mut history, SearchResultEntry { label: "3回目".to_string(), hits: vec![], form: Default::default(), ..Default::default() });
        assert_eq!(
            history.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(),
            vec!["3回目", "2回目", "1回目"],
        );
    }
}

#[cfg(test)]
mod virtual_focus_order_tests {
    use super::*;

    fn walk(open: bool, forward: bool) -> Vec<FocusPane> {
        let mut out = vec![FocusPane::FolderTabBar];
        let mut cur = FocusPane::FolderTabBar;
        loop {
            cur = if forward {
                cur.next(FolderPaneTab::VirtualFolders, open)
            } else {
                cur.prev(FolderPaneTab::VirtualFolders, open)
            };
            if cur == FocusPane::FolderTabBar {
                return out;
            }
            out.push(cur);
        }
    }

    #[test]
    fn tab_order_closed_skips_real_tree() {
        use FocusPane::*;
        assert_eq!(walk(false, true), [FolderTabBar, VirtualTab, Grid, Filter, MenuBar]);
    }

    #[test]
    fn tab_order_open_visits_real_tree_and_drives_after_virtual() {
        use FocusPane::*;
        assert_eq!(walk(true, true), [FolderTabBar, VirtualTab, TreeTab, Drives, Grid, Filter, MenuBar]);
    }

    #[test]
    fn shift_tab_is_exact_reverse() {
        for open in [false, true] {
            let mut fwd = walk(open, true);
            let mut back = walk(open, false);
            fwd.remove(0);
            back.remove(0);
            back.reverse();
            assert_eq!(fwd, back, "open={open}");
        }
    }
}

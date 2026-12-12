use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::gui_config::AppState;
use crate::keymap::Keymap;

// ── ログ設定グローバル ─────────────────────────────────────────────────────────
// AtomicBool を使うのは、AppConfig::load() より前（main() 冒頭）で一度 log() が
// 呼ばれてしまってもデフォルト値で確定させず、設定ダイアログ（デバッグタブ）で
// 変更された state 側の値を後から上書きできるようにするため（以前は
// OnceLock<LogConfig> で、一度確定すると二度と変更できないバグがあった）。

pub struct LogConfig {
    pub perf:   bool,
    pub key:    bool,
    pub common: bool,
    /// サムネ周りのリファクタリング用。計測フィクスチャー（`perf_fixture`）のメニューを有効にする。
    pub thumb_refactor: bool,
}

static LOG_PERF:   AtomicBool = AtomicBool::new(false);
static LOG_KEY:    AtomicBool = AtomicBool::new(false);
static LOG_COMMON: AtomicBool = AtomicBool::new(false);
static LOG_THUMB_REFACTOR: AtomicBool = AtomicBool::new(false);

/// どこからでも呼べるログ設定取得。AppConfig::load() より前に呼ぶとデフォルト値を返す。
pub fn log() -> LogConfig {
    LogConfig {
        perf:   LOG_PERF.load(Ordering::Relaxed),
        key:    LOG_KEY.load(Ordering::Relaxed),
        common: LOG_COMMON.load(Ordering::Relaxed),
        thumb_refactor: LOG_THUMB_REFACTOR.load(Ordering::Relaxed),
    }
}

pub fn set_log(cfg: LogConfig) {
    LOG_PERF.store(cfg.perf, Ordering::Relaxed);
    LOG_KEY.store(cfg.key, Ordering::Relaxed);
    LOG_COMMON.store(cfg.common, Ordering::Relaxed);
    LOG_THUMB_REFACTOR.store(cfg.thumb_refactor, Ordering::Relaxed);
}

/// perf ログに出すファイル名の表記。先頭10文字に切り詰め、足りなければ空白で埋める（行の桁をそろえて読みやすくする）。
pub fn short_log_name(name: &str) -> String {
    let head: String = name.chars().take(10).collect();
    format!("{head:<10}")
}

// perf ログは高頻度パス（デコードループ等）から呼ばれるため、リングバッファ(Mutex)への
// 書き込みコストを避けてターミナル(eprintln!)出力のみに留める。
#[macro_export]
macro_rules! log_perf {
    ($($arg:tt)*) => { if $crate::config::log().perf   { eprintln!($($arg)*); } };
}
#[macro_export]
macro_rules! log_key {
    ($($arg:tt)*) => {
        if $crate::config::log().key {
            let msg = format!($($arg)*);
            eprintln!("{msg}");
            $crate::model_innerlog::push(&msg);
        }
    };
}
#[macro_export]
macro_rules! log_common {
    ($($arg:tt)*) => {
        if $crate::config::log().common {
            let msg = format!($($arg)*);
            eprintln!("{msg}");
            $crate::model_innerlog::push(&msg);
        }
    };
}

// ── 設定ファイル本体の置き場所（conf/keymap/state/spread.redb）───────────────
// 設定・キャッシュ・state・spread.redb は常に XDG（Windowsは%APPDATA%/%LOCALAPPDATA%）
// 固定。以前はバイナリ横保存(Local)も選べたが、AppImage/Flatpakで機能しない・
// 書き込み権限が環境依存という問題があったため廃止した。

/// Flatpak sandbox 内で実行中かどうか。
/// Flatpak は XDG_CACHE_HOME の扱いが通常と異なる（cache_root()参照）ため判定に使う。
pub fn is_flatpak() -> bool {
    std::env::var_os("FLATPAK_ID").is_some()
}

/// 設定ファイル本体（conf/keymap/state/spread.redb）用の XDG ルート。
/// キャッシュ本体（cache_root()）は XDG_DATA_HOME を使うが、こちらは設定ファイルらしく
/// XDG_CONFIG_HOME を使う（Windowsは %APPDATA%）。
fn xdg_config_root() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    #[cfg(not(windows))]
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::var("HOME")
                .map(|h| PathBuf::from(h).join(".config"))
                .unwrap_or_else(|_| PathBuf::from(".config"))
        });
    base.join("nekoview")
}

/// 設定フォルダ（XDG）を解決する。書き込み権限が無い場合はここで続行できないため
/// エラーメッセージを出して終了する（ユーザー環境の権限設定ミスを起動直後に検知させる）。
fn resolve_config_root() -> PathBuf {
    let root = xdg_config_root();
    if let Err(e) = ensure_writable_dir(&root) {
        eprintln!("[fatal] 設定フォルダに書き込めません: {} ({e})", root.display());
        std::process::exit(1);
    }
    root
}

/// dir を作成し、実際に書き込み可能か probe ファイルの作成・削除で確認する。
fn ensure_writable_dir(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let probe = dir.join(".write_test");
    std::fs::write(&probe, b"")?;
    std::fs::remove_file(&probe)?;
    Ok(())
}

/// 未確認IDの保持日数の範囲と既定値。
pub const UNCONFIRMED_RETENTION_DAYS_MIN: u32 = 1;
pub const UNCONFIRMED_RETENTION_DAYS_MAX: u32 = 120;
pub const UNCONFIRMED_RETENTION_DAYS_DEFAULT: u32 = 60;

/// DBバックアップの世代数の範囲と既定値。
pub const BACKUP_GENERATIONS_MIN: u32 = 1;
pub const BACKUP_GENERATIONS_MAX: u32 = 10;
pub const BACKUP_GENERATIONS_DEFAULT: u32 = 3;
/// タグマスター（`tag_master_gen/`）の世代数の範囲と既定値。
pub const TAG_MASTER_GENERATIONS_MIN: u32 = 1;
pub const TAG_MASTER_GENERATIONS_MAX: u32 = 10;
pub const TAG_MASTER_GENERATIONS_DEFAULT: u32 = 5;
/// 一括タグ取得で、1カテゴリあたりに作れる新規要素数の上限（既定値）の範囲。超えたときは確認ウィンドウで拡張・維持を選ぶ。
pub const TAG_NEW_ELEMENT_LIMIT_MIN: u32 = 1000;
pub const TAG_NEW_ELEMENT_LIMIT_MAX: u32 = 20000;
pub const TAG_NEW_ELEMENT_LIMIT_DEFAULT: u32 = 5000;

/// 一括タグ取得で、新規に登録する要素の主表記（`A|B` の先頭）にどの言語を優先するか。内部の照合は日本語のまま。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TagRegisterName {
    /// 表示言語に合わせる（日本語表示なら日本語、それ以外は英字だけの表記）。
    #[default]
    FollowUi,
    Japanese,
    English,
}

impl TagRegisterName {
    pub fn as_key(self) -> &'static str {
        match self {
            Self::FollowUi => "follow",
            Self::Japanese => "japanese",
            Self::English => "english",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim() {
            "follow" => Some(Self::FollowUi),
            "japanese" => Some(Self::Japanese),
            "english" => Some(Self::English),
            _ => None,
        }
    }

    /// 主表記を選ぶときに使う言語（`pick_registration_name` へ渡す）。表示言語に合わせるときは `ui` を返す。
    pub fn name_lang(self, ui: crate::i18n::Lang) -> crate::i18n::Lang {
        match self {
            Self::FollowUi => ui,
            Self::Japanese => crate::i18n::Lang::Japanese,
            Self::English => crate::i18n::Lang::English,
        }
    }
}
pub const TAG_NEW_ELEMENT_LIMIT_STEP: u32 = 1000;
/// 手すき時間のサムネ生成を始めるまでの待ち（最後の入力から、秒）。
pub const IDLE_THUMB_WAIT_MIN: u32 = 1;
pub const IDLE_THUMB_WAIT_MAX: u32 = 30;
pub const IDLE_THUMB_WAIT_DEFAULT: u32 = 1;
/// ビューアー窓が開いている間も手すき生成を続けるかの既定。
pub const IDLE_THUMB_WHILE_VIEWER_DEFAULT: bool = true;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeFilter {
    Nearest,
    Triangle,
    CatmullRom,
    Lanczos3,
}

impl ResizeFilter {
    /// cache.redbへ保存する安定ID。enumの宣言順には依存させない。
    pub const fn thumbnail_cache_id(self) -> u32 {
        match self {
            Self::Nearest => 1,
            Self::Triangle => 2,
            Self::CatmullRom => 3,
            Self::Lanczos3 => 4,
        }
    }

    pub fn to_image_filter(self) -> image::imageops::FilterType {
        match self {
            Self::Nearest   => image::imageops::FilterType::Nearest,
            Self::Triangle  => image::imageops::FilterType::Triangle,
            Self::CatmullRom => image::imageops::FilterType::CatmullRom,
            Self::Lanczos3  => image::imageops::FilterType::Lanczos3,
        }
    }
}

pub struct StartupConfig {
    /// true = 最後に開いていた場所から起動（アクセス不可時は fixed_dir にフォールバック）
    pub use_last_dir: bool,
    /// 固定起動フォルダ。None または空欄の場合はホームディレクトリ
    pub fixed_dir: Option<std::path::PathBuf>,
}

/// 表示デコードの取り扱い上限（長辺px）の既定値。旧既定は1920。
pub const DEFAULT_MAX_DECODE_EDGE: u32 = 4000;

/// 既定値の底上げ（1920→4000）に伴う、起動時の確認ダイアログの要否。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeEdgePrompt {
    /// 保存済みの値が新既定値より低く、未回答。現在値を示して1度だけ確認する。
    Ask(u32),
    /// 確認は不要。以後も出さないよう、回答済みとして記録する。
    MarkAnswered,
    /// 回答済み。何もしない。
    Nothing,
}

/// 確認ダイアログの要否を決める。回答済みでなく、保存値が新既定値より低いときだけ確認する。
/// 新既定値以上（新規ユーザー・値を上げている人）は、そのときに回答済みにしておく。
/// こうしておかないと、あとで自分で値を下げたときに、突然この確認が出てしまう。
pub fn decode_edge_prompt_decision(answered: bool, current: u32) -> DecodeEdgePrompt {
    if answered {
        DecodeEdgePrompt::Nothing
    } else if current < DEFAULT_MAX_DECODE_EDGE {
        DecodeEdgePrompt::Ask(current)
    } else {
        DecodeEdgePrompt::MarkAnswered
    }
}

/// 確認ダイアログへの回答（`accepted` なら新既定値へ更新）。どちらでも回答済みにして待機を解く。
fn apply_decode_edge_answer(
    accepted: bool,
    max_decode_edge: &mut u32,
    answered: &mut bool,
    pending: &mut Option<u32>,
) {
    if accepted {
        *max_decode_edge = DEFAULT_MAX_DECODE_EDGE;
    }
    *answered = true;
    *pending = None;
}

pub struct AppConfig {
    pub thumb_filter: ResizeFilter,
    pub viewer_filter: ResizeFilter,
    /// グリッドのサムネイル長辺サイズ（px）
    pub thumb_size: u32,
    /// 「未確認」のファイルID（実体が見つからないまま）をDBに残す日数（1〜120）。
    /// 重複の解決UIの「削除まで残り○日」の元。日数による削除自体はキャッシュ整理（別ブランチ）が行う。
    pub unconfirmed_retention_days: u32,
    /// DBバックアップ（`backup_auto/` の世代）を残す世代数（1〜10）。
    pub backup_generations: u32,
    /// タグマスターの履歴（`tag_master_gen/`）を残す世代数（1〜10）。
    pub tag_master_generations: u32,
    /// 一括タグ取得の、1カテゴリあたりの新規要素数の上限（既定値）。
    pub tag_new_element_limit: u32,
    /// 一括タグ取得で新規登録する要素の主表記の言語。
    pub tag_register_name: TagRegisterName,
    /// ページデコードの並列スレッド数（0 = 自動: 論理コア数/2）
    pub decode_threads: usize,
    /// 操作が止まっている間に、現在地フォルダのサムネ生成を続けるか（1件ずつ。idle_thumb.rs）。
    pub idle_thumb_generation: bool,
    /// 手すき生成を始めるまでの待ち（最後の入力から、秒。1〜30）。
    pub idle_thumb_wait_secs: u32,
    /// ビューアー窓が開いている間も手すき生成を続けるか（既定は続ける）。
    pub idle_thumb_while_viewer: bool,
    /// 虫眼鏡の拡大縮小（Shift+ホイール等）の割り当てを起動時に知らせ済みか。永続設定
    /// （state の `app_magnifier_zoom_notice_shown`）。
    pub magnifier_zoom_notice_shown: bool,
    /// 起動時に知らせる割り当て結果（OKで閉じるまで Some）。非永続・実行時のみ。
    pub pending_magnifier_zoom_notice: Option<crate::keymap::MagnifierZoomNotice>,
    pub startup: StartupConfig,
    /// このアプリが使ってよいキャッシュ合計の上限（MB、ページ+ファイル）。None = システムRAMの30%。
    /// ページ/ファイルへの内訳は cache::resolve_cache_budgets の固定比率で分配する。
    pub cache_total_mb: Option<u64>,
    /// ビューアー既定スロット index（0..3 = F5〜F8）。None = デフォルト無し（空欄/不正値）
    pub default_slot: Option<usize>,
    /// アニメーションリングバッファの先読み枚数下限（フェーズ4）。空欄/不正値は既定4。
    pub anim_ring_min_frames: usize,
    /// アニメーションリングバッファの先読み枚数上限（フェーズ4）。空欄/不正値は既定32。
    pub anim_ring_max_frames: usize,
    /// アニメーション1フレームあたりの生デコードサイズ上限（MB、フェーズ5）。空欄/不正値は既定100。
    pub anim_frame_hard_limit_mb: usize,
    /// 表示デコードの取り扱い上限（長辺px）。短辺は縦横比を保って自動的に収まる。
    /// 既定値はここに直書き（stateファイル経由の上書きのみ）。
    pub max_decode_edge: u32,
    /// `max_decode_edge` の既定値底上げの確認を済ませたか。永続設定
    /// （state の `app_max_decode_edge_prompt_answered`）。
    pub max_decode_edge_prompt_answered: bool,
    /// 起動時に確認する保存済みの値（回答するまで Some）。非永続・実行時のみ。
    pub pending_decode_edge_prompt: Option<u32>,
    /// キーアサイン設定（TODO項目J）。他のスカラー設定とは別のkeymap.iniから読み込む
    /// （Keymap::load/save参照）。行数が可変長で他のスカラー設定と性質が異なるため分離した。
    pub keymap: Keymap,
    /// keymap.ini/state/spread.redb の置き場所（resolve_config_root() で解決済み）。
    pub config_root: PathBuf,
    /// アーカイブ内TXTを画像ページとして開く設定（有効・高さ上限・切り詰め/分割・読込上限・ページ数への算入）。
    /// 永続設定（state の `app_text_page`）。変更時は `fs::archive::text_page::set_options` へ反映する。
    pub text_page: crate::fs::archive::text_page::TextPageOptions,
    /// PDF描画のピクセル数上限（百万画素）。GUIは持たず、state の `app_pdf_max_megapixels` を手で書き換えて変える。
    /// 起動時に `fs::archive::pdf::set_max_megapixels` へ反映する。
    pub pdf_max_megapixels: u32,
    /// 一括タグ付けの照合の切替項目（正規化5項目・類似のしきい値）。永続設定（state の `app_tag_match`）。
    pub tag_match: crate::tag_similarity::MatchOptions,
    /// 一括タグ付けの判定で、学習結果（`tag_learning`）を使うか。永続設定（state の `app_tag_learning_use`）。既定は使う。
    pub tag_learning_use: bool,
    /// 一括タグ付けの確認窓を開いたとき、要確認の候補だけを先に表示するか。永続設定（state の `app_tag_confirm_default_review`）。既定は表示する。
    pub tag_confirm_default_review: bool,
    /// 一括タグ付けの確認窓の冒頭の説明を、開いた状態にするか。永続設定（state の `app_tag_confirm_intro_open`）。既定は開く。
    pub tag_confirm_intro_open: bool,
    /// 学習データが無いまま一括取得を押したときの、学習の案内を今後表示しない。永続設定（state の `app_tag_learn_intro_hidden`）。
    pub tag_learn_intro_hidden: bool,
    /// 次回起動時に X11 バックエンド（XWayland）で起動するか（state の `app_launch_x11`）。
    /// Wayland セッションでだけ意味を持つ。詳細は [display_backend.rs](crate::display_backend)。
    pub launch_x11: bool,
    /// 前回起動したときのバージョン（state の `app_last_run_version`）。空=記録なし（1.11より前の版、または新規）。
    /// 起動時の注意ダイアログ（[release_notice.rs](crate::release_notice)）の表示判定に使う。
    pub last_run_version: String,
}

impl AppConfig {
    pub fn resolved_decode_threads(&self) -> usize {
        if self.decode_threads == 0 {
            let cores = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(2);
            (cores / 2).max(1)
        } else {
            self.decode_threads.max(1)
        }
    }
}

impl AppConfig {
    /// nekoviewer.conf は廃止済み。すべての既定値はここに直書きし、設定ダイアログで
    /// 底上げの確認ダイアログへの回答を反映する。`accepted` なら新既定値へ更新する。
    /// どちらでも回答済みにして、以後は出さない。
    pub fn answer_decode_edge_prompt(&mut self, accepted: bool) {
        apply_decode_edge_answer(
            accepted,
            &mut self.max_decode_edge,
            &mut self.max_decode_edge_prompt_answered,
            &mut self.pending_decode_edge_prompt,
        );
    }

    /// 変更した値は gui_config::AppState 経由で state ファイルへ永続化される
    /// （main() 起動シーケンスで state 側の値をこの既定値に上書き適用する）。
    pub fn load() -> Self {
        let root = resolve_config_root();

        AppConfig {
            thumb_filter: ResizeFilter::Triangle,
            viewer_filter: ResizeFilter::Lanczos3,
            thumb_size: 256,
            unconfirmed_retention_days: UNCONFIRMED_RETENTION_DAYS_DEFAULT,
            backup_generations: BACKUP_GENERATIONS_DEFAULT,
            tag_master_generations: TAG_MASTER_GENERATIONS_DEFAULT,
            tag_new_element_limit: TAG_NEW_ELEMENT_LIMIT_DEFAULT,
            tag_register_name: TagRegisterName::default(),
            decode_threads: 0,
            idle_thumb_generation: true,
            idle_thumb_wait_secs: IDLE_THUMB_WAIT_DEFAULT,
            idle_thumb_while_viewer: IDLE_THUMB_WHILE_VIEWER_DEFAULT,
            magnifier_zoom_notice_shown: false,
            pending_magnifier_zoom_notice: None,
            startup: StartupConfig {
                use_last_dir: false,
                fixed_dir: None,
            },
            cache_total_mb: None,
            default_slot: None,
            anim_ring_min_frames: 4,
            anim_ring_max_frames: 32,
            anim_frame_hard_limit_mb: 100,
            max_decode_edge: DEFAULT_MAX_DECODE_EDGE,
            max_decode_edge_prompt_answered: false,
            pending_decode_edge_prompt: None,
            keymap: Keymap::load(&root),
            config_root: root,
            text_page: Default::default(),
            pdf_max_megapixels: crate::fs::archive::pdf::DEFAULT_MAX_MEGAPIXELS,
            tag_match: Default::default(),
            tag_learning_use: true,
            tag_confirm_default_review: true,
            tag_confirm_intro_open: true,
            tag_learn_intro_hidden: false,
            launch_x11: false,
            last_run_version: String::new(),
        }
    }

    /// CLI引数のパスを解釈し、(起動時に開くディレクトリ, 起動後に自動で開くファイル) を返す。
    /// - DIR指定 → (そのDIR, None)
    /// - ファイル指定 → 親DIRにアクセス可能なら (親DIR, 対応拡張子ならそのファイル、非対応ならNone)
    /// - 上記のいずれも成立しない（存在しない・親DIRにもアクセス不可）→ (None, None)
    ///   （呼び出し元の resolve_start_dir が前回フォルダ→固定フォルダ→HOME のフォールバックへ委ねる）
    pub fn resolve_cli_open_target(path: PathBuf) -> (Option<PathBuf>, Option<PathBuf>) {
        if path.is_dir() {
            return (Some(path), None);
        }
        if path.is_file() {
            let openable = crate::fs::archive::detect::is_supported_image_file(&path)
                || crate::fs::dir::is_archive_path(&path);
            let parent = match path.parent() {
                Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
                _ => PathBuf::from("."),
            };
            if parent.is_dir() {
                return (Some(parent), if openable { Some(path) } else { None });
            }
        }
        (None, None)
    }

    /// 起動フォルダを最終決定する。CLI引数 > 前回フォルダ > フォールバック の優先順で
    /// 候補を選び、その候補が隠しディレクトリ経路（`.`始まりの構成要素を含む）でありながら
    /// 隠しフォルダ表示がオフのときは、由来（CLI引数・前回フォルダ・固定初期フォルダ）を
    /// 問わず候補を捨て、フォールバック機構（fixed_dir → HOME → ルート）へ委ねる。
    /// フォールバック先すら隠し経路なら fixed_dir も無視して HOME→ルートまで下がる。
    pub fn resolve_start_dir(&self, cli_path: Option<PathBuf>, state: &AppState) -> PathBuf {
        let candidate = match cli_path {
            Some(p) => p,
            None => self.startup_dir(state),
        };
        let fixed = self.startup.fixed_dir.as_deref()
            .filter(|p| !p.as_os_str().is_empty());
        guard_hidden_start_dir(candidate, state.show_hidden, fixed)
    }

    /// 起動時の初期フォルダを解決する（CLI引数は呼び出し元で優先済みを想定）
    pub fn startup_dir(&self, state: &AppState) -> PathBuf {
        let fixed = self.startup.fixed_dir.as_deref()
            .filter(|p| !p.as_os_str().is_empty());

        log_common!("[startup] use_last_dir = {}", self.startup.use_last_dir);
        log_common!("[startup] fixed_dir = {:?}", fixed);

        if self.startup.use_last_dir {
            // ① 復帰用データがあるか
            match &state.last_dir {
                None => {
                    log_common!("[startup] last_dir: state file なし or 空 → フォールバックへ");
                }
                Some(last) => {
                    log_common!("[startup] last_dir: state file から読み込み成功 = {:?}", last);
                    // ② 読み込めているか（アクセス可能か）。SMB 配下は確認せずフォールバックへ回す。
                    let smb = is_smb_mount_path(last);
                    let accessible = !smb && last.is_dir();
                    log_common!("[startup] last_dir: アクセス確認 = {} (smb = {})", accessible, smb);
                    // ③ 復帰動作をしているか
                    if accessible {
                        log_common!("[startup] → last_dir に復帰: {:?}", last);
                        return last.clone();
                    } else {
                        log_common!("[startup] last_dir にアクセス不可 → フォールバックへ");
                    }
                }
            }
        }

        let fallback = resolve_fallback_dir(fixed);
        log_common!("[startup] → フォールバック先: {:?}", fallback);
        fallback
    }

    pub fn cache_root(&self) -> Option<PathBuf> {
        if is_flatpak() {
            let base = std::env::var("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|_| {
                    std::env::var("HOME")
                        .map(|h| PathBuf::from(h).join(".cache"))
                        .unwrap_or_else(|_| PathBuf::from(".cache"))
                });
            return Some(base.join("nekoview"));
        }

        #[cfg(windows)]
        let base = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        #[cfg(not(windows))]
        let base = std::env::var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                std::env::var("HOME")
                    .map(|h| PathBuf::from(h).join(".local/share"))
                    .unwrap_or_else(|_| PathBuf::from(".local/share"))
            });
        Some(base.join("nekoview/cache"))
    }
}

/// 起動候補フォルダに隠し経路ガードを適用する。候補が隠しディレクトリ経路でありながら
/// 隠しフォルダ表示がオフのときは、候補を捨ててフォールバック機構（fixed → HOME → ルート）へ。
/// フォールバック先すら隠し経路なら fixed も無視して HOME→ルートまで下がる。
fn guard_hidden_start_dir(
    candidate: PathBuf,
    show_hidden: bool,
    fixed: Option<&std::path::Path>,
) -> PathBuf {
    if show_hidden || !path_has_hidden_component(&candidate) {
        return candidate;
    }
    log_common!(
        "[startup] 起動候補が隠し経路 かつ show_hidden=off → フォールバックへ: {:?}",
        candidate
    );
    let fb = resolve_fallback_dir(fixed);
    if path_has_hidden_component(&fb) {
        log_common!("[startup] フォールバック先も隠し経路 → fixed_dir を無視して HOME/ルートへ");
        resolve_fallback_dir(None)
    } else {
        fb
    }
}

/// パスの構成要素に隠しディレクトリ（`.` 始まりの通常セグメント）が含まれるか。
/// ルート（`/`）・カレント（`.`）・親（`..`）・Windows のドライブプレフィックスは対象外。
fn path_has_hidden_component(p: &std::path::Path) -> bool {
    use std::path::Component;
    p.components().any(|c| match c {
        Component::Normal(s) => s.to_str().map_or(false, |s| s.starts_with('.')),
        _ => false,
    })
}

/// 起動フォルダ候補が gvfs の SMB マウント配下か（パス構造のみで判定、I/O なし）。
/// 起動時はメインスレッドで is_dir() するため、接続先が落ちていると FUSE 経由で gvfsd の
/// 応答待ちになり起動が止まる。SMB 配下の候補は確認自体を行わずフォールバックへ回す。
/// Windows のネットワークドライブは未検証のため従来どおり（常に false）。
fn is_smb_mount_path(p: &std::path::Path) -> bool {
    #[cfg(unix)]
    { crate::fs::mount::network_mount_root(p).is_some() }
    #[cfg(not(unix))]
    { let _ = p; false }
}

fn resolve_fallback_dir(fixed: Option<&std::path::Path>) -> PathBuf {
    if let Some(p) = fixed {
        // SMB 配下の固定フォルダは last_dir と同じく確認せずスキップし、HOME へ回す。
        if !is_smb_mount_path(p) && p.is_dir() {
            return p.to_path_buf();
        }
    }
    #[cfg(windows)]
    let home_var = "USERPROFILE";
    #[cfg(not(windows))]
    let home_var = "HOME";

    if let Some(home) = std::env::var(home_var).ok().map(PathBuf::from) {
        if home.is_dir() {
            return home;
        }
    }

    #[cfg(windows)]
    return PathBuf::from("C:\\");
    #[cfg(not(windows))]
    return PathBuf::from("/");
}

pub(crate) fn parse_filter(s: &str) -> ResizeFilter {
    match s {
        "nearest"   => ResizeFilter::Nearest,
        "catmullrom" => ResizeFilter::CatmullRom,
        "lanczos3"  => ResizeFilter::Lanczos3,
        _           => ResizeFilter::Triangle,
    }
}

pub fn filter_to_str(f: ResizeFilter) -> &'static str {
    match f {
        ResizeFilter::Nearest    => "nearest",
        ResizeFilter::Triangle   => "triangle",
        ResizeFilter::CatmullRom => "catmullrom",
        ResizeFilter::Lanczos3   => "lanczos3",
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_log_name_cuts_at_ten_chars_and_pads_short_names() {
        assert_eq!(short_log_name("[Patreon] Waero [2023-01 - 2026].zip"), "[Patreon] ");
        assert_eq!(short_log_name("a.zip"), "a.zip     ");
        // 文字数で数える（バイト数ではない）。日本語名でも途中で切れて壊れない。
        assert_eq!(short_log_name("アサ - Fleurdelys (Wuthering Waves).zip"), "アサ - Fleur");
        assert_eq!(short_log_name("").chars().count(), 10);
    }

    #[cfg(unix)]
    #[test]
    fn smb_start_dir_candidates_are_skipped_without_io() {
        let uid = unsafe { libc::getuid() };
        let smb = PathBuf::from(format!("/run/user/{uid}/gvfs/smb-share:server=nas,share=media/comics"));
        assert!(is_smb_mount_path(&smb));
        assert!(!is_smb_mount_path(std::path::Path::new("/home/neko/comics")));
        // SMB 配下の固定フォルダは採用されず、HOME（またはルート）へ回る。
        assert_ne!(resolve_fallback_dir(Some(&smb)), smb);
    }

    #[test]
    fn decode_edge_default_is_4000() {
        assert_eq!(DEFAULT_MAX_DECODE_EDGE, 4000);
    }

    #[test]
    fn decode_edge_prompt_asks_only_when_unanswered_and_below_the_new_default() {
        // 旧既定(1920)や、それより低く設定している人には、1度だけ確認する。
        assert_eq!(decode_edge_prompt_decision(false, 1920), DecodeEdgePrompt::Ask(1920));
        assert_eq!(decode_edge_prompt_decision(false, 3999), DecodeEdgePrompt::Ask(3999));
        assert_eq!(decode_edge_prompt_decision(false, 200), DecodeEdgePrompt::Ask(200));
        // 新既定値以上は確認不要。回答済みとして記録する（あとで下げても確認は出ない）。
        assert_eq!(decode_edge_prompt_decision(false, 4000), DecodeEdgePrompt::MarkAnswered);
        assert_eq!(decode_edge_prompt_decision(false, 7680), DecodeEdgePrompt::MarkAnswered);
        // 回答済みなら、値が低くても何もしない。
        assert_eq!(decode_edge_prompt_decision(true, 1920), DecodeEdgePrompt::Nothing);
        assert_eq!(decode_edge_prompt_decision(true, 4000), DecodeEdgePrompt::Nothing);
    }

    #[test]
    fn answering_yes_updates_the_value_and_no_keeps_it() {
        // 実際の設定フォルダに触れないよう、回答の反映部だけを直接検証する。
        let (mut edge, mut answered, mut pending) = (1920u32, false, Some(1920u32));
        apply_decode_edge_answer(false, &mut edge, &mut answered, &mut pending);
        assert_eq!((edge, answered, pending), (1920, true, None));

        let (mut edge, mut answered, mut pending) = (1920u32, false, Some(1920u32));
        apply_decode_edge_answer(true, &mut edge, &mut answered, &mut pending);
        assert_eq!((edge, answered, pending), (4000, true, None));
    }

    #[test]
    fn log_defaults_to_all_quiet_until_something_calls_set_log() {
        // AppConfig::load() はもうログ設定に触れない（nekoviewer.conf廃止）。
        // main()がstate側の値をset_log()で明示的に適用するまで、既定は全false。
        let cfg = log();
        assert!(!cfg.perf);
        assert!(!cfg.key);
        assert!(!cfg.common);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nekoviewer_test_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn ensure_writable_dir_creates_and_accepts_writable_dir() {
        let dir = temp_dir("writable_ok");
        assert!(ensure_writable_dir(&dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn ensure_writable_dir_fails_on_read_only_parent() {
        use std::os::unix::fs::PermissionsExt;
        let parent = temp_dir("writable_ng_parent");
        let dir = parent.join("child");
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o500)).unwrap();
        assert!(ensure_writable_dir(&dir).is_err());
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o700)).unwrap();
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[test]
    fn is_flatpak_reflects_env_var() {
        unsafe { std::env::set_var("FLATPAK_ID", "io.github.Omanjusan.Nekoviewer"); }
        assert!(is_flatpak());
        unsafe { std::env::remove_var("FLATPAK_ID"); }
        assert!(!is_flatpak());
    }

    #[test]
    fn path_has_hidden_component_detects_dot_segments() {
        use std::path::Path;
        assert!(path_has_hidden_component(Path::new("/home/user/.config/app")));
        assert!(path_has_hidden_component(Path::new(".cache/thumbs")));
        assert!(path_has_hidden_component(Path::new("/srv/.snapshots")));
        assert!(!path_has_hidden_component(Path::new("/home/user/Pictures")));
        assert!(!path_has_hidden_component(Path::new("/")));
        assert!(!path_has_hidden_component(Path::new("../sibling")));
    }

    #[test]
    fn guard_hidden_start_dir_passes_through_when_show_hidden_on() {
        let hidden = PathBuf::from("/home/user/.config/app");
        assert_eq!(
            guard_hidden_start_dir(hidden.clone(), true, None),
            hidden,
            "show_hidden=on なら隠し経路でもそのまま復帰する"
        );
    }

    #[test]
    fn guard_hidden_start_dir_passes_through_for_visible_path() {
        let visible = PathBuf::from("/home/user/Pictures");
        assert_eq!(
            guard_hidden_start_dir(visible.clone(), false, None),
            visible,
            "隠し経路でなければ show_hidden の値に関わらずそのまま"
        );
    }

    #[test]
    fn guard_hidden_start_dir_falls_back_to_fixed_when_hidden_and_off() {
        let fixed = temp_dir("guard_fixed_visible");
        let got = guard_hidden_start_dir(
            PathBuf::from("/home/user/.local/share/x"),
            false,
            Some(fixed.as_path()),
        );
        assert_eq!(got, fixed, "隠し経路 × show_hidden=off → fixed_dir へフォールバック");
        let _ = std::fs::remove_dir_all(&fixed);
    }

    #[test]
    fn guard_hidden_start_dir_ignores_hidden_fixed_and_drops_further() {
        // 候補も fixed も隠し経路（fixed は実在しない）。最終結果には
        // 「隠しの候補」も「隠しの fixed」も出てこず、HOME/ルートまで下がる。
        // ※ HOME が隠し経路を含まない一般的な環境を前提にした判定。
        let hidden_candidate = PathBuf::from("/data/.snapshots/latest");
        let hidden_fixed = PathBuf::from("/nonexistent/.fixed");
        let got = guard_hidden_start_dir(hidden_candidate.clone(), false, Some(hidden_fixed.as_path()));
        assert_ne!(got, hidden_candidate);
        assert_ne!(got, hidden_fixed);
        assert!(!path_has_hidden_component(&got), "最終結果は隠し経路でない");
    }
}

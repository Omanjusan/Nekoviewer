#![cfg_attr(windows, windows_subsystem = "windows")]
mod anim;
mod cache;
mod candidate_rules;
mod card_band;
mod card_date_format;
mod config;
mod confirm_dialog;
mod controller;
mod decode_jobs;
mod flip_wait;
mod display_backend;
mod db_backup;
mod dev_db_backup;
mod duplicate_marker;
mod explorer_sort;
mod favorites;
mod file_identity;
mod file_settings;
mod fs;
mod gui_config;
mod i18n;
mod release_notice;
mod identity_pending;
mod identity_online;
mod identity_relink;
mod identity_sweep;
mod identity_resolve;
mod image_filter;
mod image_info;
mod types;
mod ui_theme;
mod ui_widgets;
mod keymap;
mod layer_scan;
mod koma;
// 変換関数はフェーズ2で配線済み。バー幅API・自動ハイド秒などはフェーズ4以降で配線するまで未使用。
#[allow(dead_code)]
mod magnifier;
mod magnifier_cursor;
mod model_innerlog;
mod monitor_geom;
#[cfg(feature = "test-control")]
mod test_control;
mod neko_dir;
mod perf_fixture;
mod perf_fixture_db;
mod rating_filter;
mod rating_overlay;
mod rotation;
mod single_instance;
mod spread_offset;
mod spread_state;
mod tag_apply;
mod tag_candidates;
mod tag_confirm_text;
mod convenience_text;
mod tag_corpus;
mod tag_eval;
mod tag_features;
mod tag_learning;
mod tag_manager;
mod tag_master;
mod tag_master_gen;
mod tag_recovery;
mod tag_meta;
mod tag_model;
mod tag_similarity;
mod tag_source;
mod tag_rules;
mod tag_search;
mod ledger_search;
mod search_keys;
mod similar_search;
mod search_history_store;
mod tag_trial;
mod tag_auto_record;
mod texture_window;
// 「似ている画像」マーカーの特徴量。照合・保存の配線（Phase 2以降）までは使われない。
#[allow(dead_code)]
mod thumb_hash;
mod thumb_hash_probe;
mod thumb_hash_store;
mod thumb_low_info;
mod thumb_similar;
mod tool_palette;
mod toolbar;
mod tree_sort;
mod translate;
mod view_explorer;
mod view_gui_config;
mod view_innerlog;
mod view_reader;
mod view_status;
mod virtual_folder_scan;
mod virtual_folders;
#[cfg(windows)]
mod win_registry;

mod winit_app;

use std::path::PathBuf;

fn main() {
    // config読み込み前はログ設定のデフォルト（common=false）が使われるため、この行自体は
    // 実際には出力されない。設定確定後の "[startup] config loaded" 以降が実質の起点。
    log_common!("[startup] main() start");

    let instance_guard = match single_instance::acquire() {
        single_instance::AcquireResult::Acquired(guard) => guard,
        single_instance::AcquireResult::AlreadyRunning => {
            log_common!("[startup] already running -> send ping");
            if single_instance::send_ping() {
                std::process::exit(0);
            } else {
                // 先発プロセスがロックを握ったままpingに応答しない
                // （フリーズ等）。救済せずエラー終了する。
                log_common!("[startup] ping failed (existing process unresponsive) -> exit(1)");
                std::process::exit(1);
            }
        }
    };

    // Windows は windows_subsystem="windows" によりコンソールを持たないため、
    // 初期化中に panic が起きても標準エラーが誰にも見えず、プロセスが無言で
    // 消えるだけになる。init_result で起動シーケンスを catch_unwind して
    // 拾い、Windows ではダイアログで知らせてから終了する（Linuxは従来通り
    // 標準エラーへの panic メッセージで足りるため、そちらに任せる）。
    let init_result = std::panic::catch_unwind(|| {
        let mut cfg = config::AppConfig::load();
        log_common!("[startup] config loaded");

        let mut state = gui_config::load_state(&cfg.config_root);
        log_common!("[startup] state loaded (window_size = {:?})", state.window_size);
        i18n::set_from_code(&state.lang);

        // 設定ダイアログ（共通/アニメタブ）で編集された値は state 側がハードコード既定値より優先される。
        if let Some(v) = state.app_cache_total_mb { cfg.cache_total_mb = Some(v); }
        if let Some(v) = state.app_anim_ring_min_frames { cfg.anim_ring_min_frames = v; }
        if let Some(v) = state.app_anim_ring_max_frames { cfg.anim_ring_max_frames = v; }
        if let Some(v) = state.app_anim_frame_hard_limit_mb { cfg.anim_frame_hard_limit_mb = v; }
        if let Some(v) = state.app_viewer_filter { cfg.viewer_filter = v; }
        if let Some(v) = state.app_max_decode_edge { cfg.max_decode_edge = v; }

        // デバッグタブで編集されたログ設定も同様に state 側を優先する。
        let mut log_cfg = config::log();
        if let Some(v) = state.app_log_perf { log_cfg.perf = v; }
        if let Some(v) = state.app_log_key { log_cfg.key = v; }
        if let Some(v) = state.app_log_common { log_cfg.common = v; }
        if let Some(v) = state.app_log_thumb_refactor { log_cfg.thumb_refactor = v; }
        config::set_log(log_cfg);

        // その他タブで編集された起動時フォルダ設定も同様に state 側を優先する。
        if let Some(v) = state.app_startup_use_last_dir { cfg.startup.use_last_dir = v; }
        if let Some(v) = state.app_startup_fixed_dir.clone() { cfg.startup.fixed_dir = Some(v); }

        // フェーズ4a: thumb_size/thumb_filter も config.ini直接保存を廃止しstate側優先へ。
        if let Some(v) = state.app_thumb_filter { cfg.thumb_filter = v; }
        if let Some(v) = state.app_thumb_size { cfg.thumb_size = v; }
        if let Some(v) = state.app_unconfirmed_retention_days {
            cfg.unconfirmed_retention_days =
                v.clamp(config::UNCONFIRMED_RETENTION_DAYS_MIN, config::UNCONFIRMED_RETENTION_DAYS_MAX);
        }
        if let Some(v) = state.app_idle_thumb_generation { cfg.idle_thumb_generation = v; }
        if let Some(v) = state.app_idle_thumb_wait_secs {
            cfg.idle_thumb_wait_secs = v.clamp(config::IDLE_THUMB_WAIT_MIN, config::IDLE_THUMB_WAIT_MAX);
        }
        if let Some(v) = state.app_idle_thumb_while_viewer { cfg.idle_thumb_while_viewer = v; }
        if let Some(v) = state.app_backup_generations {
            cfg.backup_generations = v.clamp(config::BACKUP_GENERATIONS_MIN, config::BACKUP_GENERATIONS_MAX);
        }
        if let Some(v) = state.app_tag_master_generations {
            cfg.tag_master_generations = v.clamp(config::TAG_MASTER_GENERATIONS_MIN, config::TAG_MASTER_GENERATIONS_MAX);
        }
        if let Some(v) = state.app_tag_register_name.as_deref().and_then(config::TagRegisterName::from_key) {
            cfg.tag_register_name = v;
        }
        if let Some(v) = state.app_tag_new_element_limit {
            cfg.tag_new_element_limit = v.clamp(config::TAG_NEW_ELEMENT_LIMIT_MIN, config::TAG_NEW_ELEMENT_LIMIT_MAX);
        }

        // フェーズ4b: decode_threads/default_slotも同様にstate側を優先する。
        if let Some(v) = state.app_decode_threads { cfg.decode_threads = v; }
        if let Some(v) = state.app_default_slot { cfg.default_slot = v; }
        if let Some(v) = state.app_magnifier_zoom_notice_shown { cfg.magnifier_zoom_notice_shown = v; }
        if let Some(v) = state.app_max_decode_edge_prompt_answered { cfg.max_decode_edge_prompt_answered = v; }
        if let Some(v) = state.app_launch_x11 { cfg.launch_x11 = v; }
        if let Some(v) = state.app_text_page { cfg.text_page = v; }
        if let Some(v) = state.app_tag_match { cfg.tag_match = v; }
        if let Some(v) = state.app_tag_learning_use { cfg.tag_learning_use = v; }
        if let Some(v) = state.app_tag_confirm_default_review { cfg.tag_confirm_default_review = v; }
        if let Some(v) = state.app_tag_confirm_intro_open { cfg.tag_confirm_intro_open = v; }
        if let Some(v) = state.app_tag_learn_intro_hidden { cfg.tag_learn_intro_hidden = v; }
        fs::archive::text_page::set_options(cfg.text_page);
        if let Some(v) = state.app_pdf_max_megapixels { cfg.pdf_max_megapixels = v; }
        fs::archive::pdf::set_max_megapixels(cfg.pdf_max_megapixels);
        if let Some(v) = &state.app_last_run_version { cfg.last_run_version = v.clone(); }

        // 原寸時の最大長辺幅の既定値を 1920 → 4000 に上げた。保存済みの値が新既定値より低く未回答なら、
        // 起動時に1度だけ更新するか確認する（新既定値以上の人は、確認不要として回答済みにしておく）。
        match config::decode_edge_prompt_decision(cfg.max_decode_edge_prompt_answered, cfg.max_decode_edge) {
            config::DecodeEdgePrompt::Ask(current) => cfg.pending_decode_edge_prompt = Some(current),
            config::DecodeEdgePrompt::MarkAnswered => cfg.max_decode_edge_prompt_answered = true,
            config::DecodeEdgePrompt::Nothing => {}
        }

        // 虫眼鏡の拡大縮小（既定 Shift+ホイール）の割り当て。他の操作と競合していたら空いている
        // 修飾キーへ割り当て直し（keymap.ini へ保存）、結果を1度だけOKダイアログで知らせる。
        if !cfg.magnifier_zoom_notice_shown {
            let (notice, changed) = cfg.keymap.register_magnifier_zoom();
            if changed {
                cfg.keymap.save(&cfg.config_root);
            }
            cfg.pending_magnifier_zoom_notice = Some(notice);
        }

        let args = CliArgs::parse();
        if let Some(v) = args.cache_max_mb { cfg.cache_total_mb = Some(v.max(64)); }

        // 「賢く開く」：ファイル指定なら親DIR起動＋起動後の自動オープン対象を、DIR指定なら
        // そのDIRをそれぞれ導出する。いずれも成立しなければ従来通りの起動フォルダ解決へ委ねる。
        // CLI引数で起動したときは実ツリータブ固定（他タブの保存位置は残す）。
        // その回の「最後のタブ」も実ツリーとして保存される。
        if args.start_path.is_some() {
            state.tab_positions.active = Some(gui_config::SavedTab::RealTree);
        }
        let (cli_dir, open_target) = match args.start_path {
            Some(p) => config::AppConfig::resolve_cli_open_target(p),
            None => (None, None),
        };
        let start_dir = cfg.resolve_start_dir(cli_dir, &state);
        log_common!("[startup] start_dir = {:?}, open_target = {:?}", start_dir, open_target);
        // デバッグ用: 起動するフォルダのサムネを、ワーカーが動き出す前に破棄する（直下のみ）。
        // 標準エラーへ必ず出す（`--clear-thumbs` を付けたときだけ実行されるので、うるさくない）。
        // 対象は「実際に開くフォルダ」。前回のタブが仮想フォルダなら、そのノードの実パス（`--scan-layers` と同じ選び方）。
        if args.clear_thumbs {
            let target = layer_scan::pick_scan_dir(&state.tab_positions, &start_dir);
            match neko_dir::clear_dir_thumbs(&target, &cfg) {
                Some(n) => eprintln!("[startup] --clear-thumbs: {:?} のサムネを {} 件破棄した", target, n),
                None => eprintln!("[startup] --clear-thumbs: {:?} はキャッシュDBが無い（または開けない）ため何もしなかった", target),
            }
        }
        // 走査対象は復帰先（実ツリー=start_dir、仮想フォルダタブ=ノードの実パス）。タブはCLI引数の固定後の値を見る。
        // 走査は別スレッドで走り、結果は標準出力に出る（起動は止めない）。
        if args.scan_layers {
            layer_scan::spawn_scan(layer_scan::pick_scan_dir(&state.tab_positions, &start_dir));
        }

        (cfg, state, start_dir, open_target)
    });

    let (cfg, state, start_dir, open_target) = match init_result {
        Ok(v) => v,
        Err(_) => {
            show_init_failure_dialog();
            std::process::exit(1);
        }
    };

    log_common!("[startup] starting winit event loop ...");
    winit_app::run(start_dir, cfg, state, open_target);
    // run() の戻りで WinitApp（spread.redb を含む）は破棄済み。DB を閉じてからロックを明示解放し、
    // FUSE 待ちのスレッドでプロセスが残っても、次の起動が「既に起動中」にならないようにする。
    drop(instance_guard);
}

/// 初期化失敗時のブロッキングダイアログ（Windowsのみ）。Linuxはコンソール起動が
/// 前提のため、panic 時の標準エラー出力（既定の panic hook）で足りるとして何もしない。
#[cfg(windows)]
fn show_init_failure_dialog() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_OK, MB_ICONERROR};

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let text = to_wide(
        "初期化に失敗しました。\n\
         nekoviewer.state, keymap.ini に汚染の疑いがあるので、\n\
         バックアップをとってから削除して再起動することをおすすめします。",
    );
    let caption = to_wide("Nekoviewer");

    unsafe {
        MessageBoxW(0, text.as_ptr(), caption.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

#[cfg(not(windows))]
fn show_init_failure_dialog() {}

/// 窓ごとの egui::Context を生成した直後に、日本語フォントとスタイルを適用する。
/// （旧 eframe では cc.egui_ctx に対し 1 回だけ行っていたが、winit では窓ごとに Context を持つ）
/// `wide_scrollbar`: 非ホバー時のスクロールバーを既定(2px)より太くする。リーダー窓は既定のまま。
fn setup_egui_context(ctx: &egui::Context, wide_scrollbar: bool) {
    setup_japanese_font(ctx);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.style_mut_of(theme, |s| {
            s.spacing.scroll.bar_outer_margin = 0.0;
            if wide_scrollbar {
                s.spacing.scroll.floating_width = WIDE_SCROLLBAR_FLOATING_WIDTH;
            }
        });
    }
}

/// エクスプローラー系の窓で使う、非ホバー時のスクロールバー幅（egui既定は2px）。
const WIDE_SCROLLBAR_FLOATING_WIDTH: f32 = 6.0;

fn setup_japanese_font(ctx: &egui::Context) {
    let Some(font_data) = japanese_font_data() else { return };

    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "PrimaryCJK".to_owned(),
        egui::FontData::from_owned(font_data).into(),
    );
    // ASCII はデフォルト優先、日本語はこちらにフォールバック
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .push("PrimaryCJK".to_owned());

    // Windows の日本語フォントは簡体字グリフを持たないため、
    // 簡体字中国語フォントをさらに後段の fallback として追加する。
    // Linux は NotoSansCJK が全 CJK をカバーするので不要。
    if let Some(cn_data) = simplified_chinese_font_data() {
        fonts.font_data.insert(
            "SimpChinese".to_owned(),
            egui::FontData::from_owned(cn_data).into(),
        );
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .push("SimpChinese".to_owned());
    }

    ctx.set_fonts(fonts);
}

#[cfg(target_os = "windows")]
pub(crate) fn japanese_font_data() -> Option<Vec<u8>> {
    let candidates = [
        r"C:\Windows\Fonts\meiryo.ttc",
        r"C:\Windows\Fonts\msgothic.ttc",
        r"C:\Windows\Fonts\YuGothM.ttc",
    ];
    candidates.iter().find_map(|p| std::fs::read(p).ok())
}

#[cfg(target_os = "windows")]
pub(crate) fn simplified_chinese_font_data() -> Option<Vec<u8>> {
    let candidates = [
        r"C:\Windows\Fonts\msyh.ttc",    // Microsoft YaHei（Win Vista 以降に同梱）
        r"C:\Windows\Fonts\simsun.ttc",  // SimSun
        r"C:\Windows\Fonts\simhei.ttf",  // SimHei
    ];
    candidates.iter().find_map(|p| std::fs::read(p).ok())
}

#[cfg(target_os = "linux")]
pub(crate) fn japanese_font_data() -> Option<Vec<u8>> {
    let candidates = [
        // Flatpak exposes the host fonts below /run/host/fonts.  Reading the
        // font bytes directly is necessary because egui does not use
        // fontconfig by itself.
        "/run/host/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/run/host/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/run/host/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    ];
    candidates.iter().find_map(|p| std::fs::read(p).ok()).or_else(|| {
        // Font locations differ between distributions and host setups.
        // Flatpak makes the host fontconfig database available, so ask it for
        // a Japanese-capable sans-serif font when no known path matched.
        let output = std::process::Command::new("fc-match")
            .args(["-f", "%{file}\n", "sans-serif:lang=ja"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let path = String::from_utf8(output.stdout).ok()?;
        path.lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .and_then(|path| std::fs::read(path).ok())
    })
}

#[cfg(target_os = "macos")]
pub(crate) fn japanese_font_data() -> Option<Vec<u8>> {
    std::fs::read("/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc").ok()
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn simplified_chinese_font_data() -> Option<Vec<u8>> {
    None // NotoSansCJK が全 CJK をカバーするため追加フォント不要
}

// ── コマンドライン引数 ────────────────────────────────────────────────────────

struct CliArgs {
    start_path:   Option<PathBuf>,
    /// キャッシュ合計（ページ+ファイル）の上限MB。
    cache_max_mb: Option<u64>,
    /// `--scan-layers`: 復帰先フォルダ直下のzipを別スレッドで走査し、層つきの中身を持つ最初の1件を標準出力に出す（テスト用）。
    scan_layers:  bool,
    /// `--clear-thumbs`: 起動時に開くフォルダ（位置引数があればその場所、無ければ前回の場所。前回のタブが仮想フォルダなら、そのノードの実パス）直下の
    /// 生成済みサムネを、起動前に破棄する（デバッグ用。再生成とビューアー同時起動の兼ね合いを見る）。
    clear_thumbs: bool,
}

impl CliArgs {
    /// `--cache-max-mb=N` / `--cache-max-mb N` 形式を手動パース。
    /// 不明なオプションは無視、位置引数は start_path として扱う。
    fn parse() -> Self {
        let mut start_path   = None::<PathBuf>;
        let mut cache_max_mb = None::<u64>;
        let mut scan_layers  = false;
        let mut clear_thumbs = false;

        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            if arg == "--scan-layers" {
                scan_layers = true;
            } else if arg == "--clear-thumbs" {
                clear_thumbs = true;
            } else if let Some(rest) = arg.strip_prefix("--cache-max-mb") {
                cache_max_mb = Self::take_value(rest, &mut it);
            } else if !arg.starts_with('-') {
                // 複数の位置引数（複数ファイル/複数DIR）が来ても先頭のみを対象とし、以降は無視する。
                if start_path.is_none() {
                    start_path = Some(PathBuf::from(&arg));
                }
            }
            // 未知の --xxx オプションは無視
        }

        Self { start_path, cache_max_mb, scan_layers, clear_thumbs }
    }

    fn take_value(rest: &str, it: &mut impl Iterator<Item = String>) -> Option<u64> {
        let s = if let Some(s) = rest.strip_prefix('=') {
            s.to_owned()
        } else {
            it.next().unwrap_or_default()
        };
        s.parse::<u64>().ok()
    }
}

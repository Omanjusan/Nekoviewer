use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc;

use crate::cache::{FileCache, FileCacheEntry, LoadRequest, LoadResult, ThumbResult, EntryThumbRequest};
use crate::decode_jobs::{DecodeJobKey, DecodeJobOutcome, DesiredDecodeJob, PagePriorityClass};
use crate::fs::archive;
use crate::view_reader::ViewerState;
use super::*;
use super::scan::spawn_summary_worker;

/// アニメ表示中にも「直後の1ページ」だけ先読みしてよい、デコードスレッド数の下限。
/// 再生パイプライン（1フレーム ≒ デコード12〜15ms＋縮小7〜9ms）に対し、別スレッドで先読みの
/// デコードを1本走らせても再生に影響しない余裕があるか、の目安（実測は32スレッド機。
/// `decode_threads` の既定はコア数の半分なので、4以上＝8コア相当）。足りない環境では従来どおり先読みを止める。
const MIN_DECODE_THREADS_FOR_ANIMATION_PREFETCH: usize = 4;

/// アニメ表示中に、直後の1ページの先読みを許すか。
fn animation_next_page_prefetch_allowed(decode_threads: usize) -> bool {
    decode_threads >= MIN_DECODE_THREADS_FOR_ANIMATION_PREFETCH
}

/// 通常表示では「可視 → 前方近順 → 後方近順」、可視アニメ中は可視ページだけを返す。
/// アニメのフレーム処理と無関係なページ先読みを、投入前の集合構築段階で除外する。
/// ただし `animation_next_page`（スレッドに余裕がある環境）なら、アニメ中も直後の1ページだけ残す。
/// アニメのページ送りごとに、次のページのデコード待ち（約50ms）が出ないようにするため。
/// 残さないと、先読みの途中だったジョブが「不要」として取り消され、完走した結果も捨てられる。
fn ordered_page_indices(
    visible_positions: &[usize],
    visible_lo: usize,
    visible_hi: usize,
    start: usize,
    end: usize,
    visible_animation_active: bool,
    animation_next_page: bool,
) -> Vec<usize> {
    let mut ordered = visible_positions.to_vec();
    if !visible_animation_active {
        ordered.extend((visible_hi + 1)..end);
        ordered.extend((start..visible_lo).rev());
    } else if animation_next_page && visible_hi + 1 < end {
        ordered.push(visible_hi + 1);
    }
    ordered
}

impl NekoviewApp {
    /// 毎フレーム、egui パス内で UI 描画より前に呼ぶ「常時走る処理」。
    /// （旧 eframe::App::logic 相当。winit ループ本体から各フレーム呼ぶ）
    pub fn logic(&mut self, ctx: &egui::Context) {
        // 旧 eframe::App::logic 相当の「常時走る処理」フック。winit ループ本体から
        // 各フレーム呼ばれる。現状は常時処理なし:
        // ・ビューア破棄は window_event の CloseRequested / ESC で直接行う（旧 viewer_closing
        //   フラグ経由の deferred callback 回避策は winit 化で不要になり撤去）。
        // ・ステータス窓（debug）は winit_app が独立 OS 窓として直接 render_status を駆動する。
        self.poll_resize_redecode(ctx);
    }

    /// フェーズ6: リサイズ/zoom_actual切替のデバウンス判定。
    /// viewer_cfg.redecode_trigger_seq の変化を検知してデバウンス期限を(再)セットし、
    /// 期限が過ぎたら発火する。
    /// フェーズ6-E: 待機中は `ctx.request_repaint_after()` で明示的に未来のフレームを
    /// 予約する。これが無いと、リサイズ後にアニメ等の継続的な再描画要因が無い窓では
    /// 「デッドラインは設定されたが、それを再評価するフレームが二度と来ない」ため
    /// デバウンスが体感上まったく発火しないバグがあった（実機確認で発覚）。
    /// また呼び出し元はエクスプローラー窓のlogic()だけでなくビューアー窓のrender_viewer()
    /// からも呼ぶ必要がある（ビューアー窓だけを操作している間はエクスプローラー窓が
    /// 再描画されないため）。
    pub(super) fn poll_resize_redecode(&mut self, ctx: &egui::Context) {
        self.poll_exif_toggle();
        self.poll_image_filter_change();
        self.poll_near_unity_skip_change();
        self.poll_tool_palette_visible_change();
        self.poll_magnifier_toggle();
        let (redecode_on, debounce_ms, seq) = {
            let cfg = self.viewer_cfg.lock().unwrap();
            (cfg.redecode_on_resize, cfg.resize_debounce_ms, cfg.redecode_trigger_seq)
        };
        if !redecode_on {
            self.resize_redecode_last_seq = seq;
            self.resize_redecode_deadline = None;
            // 「原寸」選択中は常にガードレール値（長辺 max_decode_edge、見開き中はその2倍）を使う。
            // fire_resize_redecode() 経由で decode_target が None（無制限）になったまま
            // 放置されると、一度でも「ウィンドウ追従」+ビューアー等倍ズームを使った後は
            // 「原寸」に戻してもガードレールが永続的に外れたままになるバグがあったため、
            // ここで毎フレーム復元する（実際に変化した時だけ再デコードを発火）。
            // 虫眼鏡の幅/高さフィット中は、溢れる軸をテクスチャ上限まで広げる（フィット基準軸の変化も
            // ここで毎フレーム拾われ、目標が変わったときだけ再デコードされる）。
            let fit_mode = Self::effective_fit_mode(&self.viewer_cfg.lock().unwrap());
            let guardrail = {
                let viewer = self.viewer.lock().unwrap();
                Some(match viewer.as_ref() {
                    Some(v) => v.guardrail_decode_target(self.config.max_decode_edge, fit_mode),
                    None => (self.config.max_decode_edge, self.config.max_decode_edge),
                })
            };
            if self.decode_target != guardrail {
                self.decode_target = guardrail;
                self.begin_lazy_decode_generation();
                self.redecode_visible_pages(guardrail);
                crate::log_common!("[resize-redecode] restored guardrail target={:?}", guardrail);
            }
            return;
        }
        if seq != self.resize_redecode_last_seq {
            self.resize_redecode_last_seq = seq;
            self.resize_redecode_deadline =
                Some(std::time::Instant::now() + std::time::Duration::from_millis(debounce_ms));
        }
        if let Some(deadline) = self.resize_redecode_deadline {
            let now = std::time::Instant::now();
            if now >= deadline {
                self.resize_redecode_deadline = None;
                self.fire_resize_redecode(seq);
            } else {
                ctx.request_repaint_after(deadline - now);
            }
        }
    }

    /// フェーズ6-C/6-D: デバウンス発火時に、表示中ページ(見開き時は2枚)を新しいターゲットサイズで
    /// 再デコードさせる。既存アニメは表示世代に依存しない単一インスタンスとして保持し、
    /// ここでは作り直さない（表示サイズの更新は後続フェーズで既存pipelineへ通知する）。
    fn fire_resize_redecode(&mut self, seq: u64) {
        let (zoom_actual, magnifier_on, fit_mode) = {
            let cfg = self.viewer_cfg.lock().unwrap();
            (cfg.zoom_actual, cfg.magnifier_on, Self::effective_fit_mode(&cfg))
        };
        let max_decode_edge = self.config.max_decode_edge;
        let target = {
            let viewer = self.viewer.lock().unwrap();
            match viewer.as_ref() {
                Some(v) => v.current_decode_target(zoom_actual, max_decode_edge, magnifier_on, fit_mode),
                None => return,
            }
        };
        self.decode_target = target;
        self.begin_lazy_decode_generation();
        let pages = self.redecode_visible_pages(target);

        crate::log_common!(
            "[resize-redecode] fired (generation={}, target={:?}, pages={})",
            seq, target, pages,
        );
    }

    /// デコード目標に使うフィット基準軸。虫眼鏡がOFFのとき、またはコマモード中は全体として扱う。
    fn effective_fit_mode(cfg: &crate::gui_config::ViewerConfig) -> crate::magnifier::FitMode {
        if cfg.magnifier_on && !cfg.koma_on { cfg.fit_mode } else { crate::magnifier::FitMode::Contain }
    }

    /// 虫眼鏡モードのON/OFFを検知したら、デバウンスせず即座に再デコードを発火する
    /// （ONで原寸デコードへ、OFFで表示サイズのデコードへ戻す）。「原寸」設定では常に上限まで
    /// デコード済みなので、切替に伴う再デコードは不要（毎フレームのガードレール復元に任せる）。
    fn poll_magnifier_toggle(&mut self) {
        let (now, fit_now, redecode_on, seq) = {
            let cfg = self.viewer_cfg.lock().unwrap();
            (cfg.magnifier_on, Self::effective_fit_mode(&cfg), cfg.redecode_on_resize, cfg.redecode_trigger_seq)
        };
        // ON/OFFに加え、虫眼鏡中のフィット基準軸（全体/幅/高さ）が変わってもデコード目標が変わるので再発火する。
        if now == self.magnifier_on_last_seen && fit_now == self.fit_mode_last_seen {
            return;
        }
        self.magnifier_on_last_seen = now;
        self.fit_mode_last_seen = fit_now;
        if redecode_on {
            self.resize_redecode_deadline = None;
            self.fire_resize_redecode(seq);
        }
    }

    /// LoadRequestを送出する。7zがFileCacheへの展開待ちの間は、要求を保留キューへ積んで
    /// 展開完了後にまとめて送る（デコードワーカー側でのスレッドごとの重複展開を避けるため）。
    fn dispatch_load_request(
        &mut self,
        mut req: LoadRequest,
        class: PagePriorityClass,
        distance: usize,
    ) {
        let key = DecodeJobKey {
            archive_path: req.archive_path.clone(),
            page_index: req.index,
            generation: req.generation,
        };
        let desired = |payload| DesiredDecodeJob {
            key: key.clone(),
            class,
            distance,
            payload,
        };
        let entry = self.file_cache.get(&req.archive_path);
        if entry.is_none()
            && !req.is_raw_file
            && archive::is_7z_path(&req.archive_path)
            && self.file_cache_pending.contains(&req.archive_path)
        {
            self.deferred_archive_requests
                .entry(req.archive_path.clone())
                .or_default()
                .push(DeferredArchiveRequest::Page(desired(req)));
            return;
        }
        req.file_cache_entry = entry;
        let _ = self.req_tx.submit(desired(req));
    }

    /// 現在ビューアーに表示中のページ(見開き時は2枚)を、指定ターゲットサイズで再デコードさせる。
    /// 静止画は新世代へ再デコードする。アニメは稼働中の RingAnimation を破棄し、同じく
    /// `target_size` 付きの再デコードへ回す（別 instance_id の新しい RingAnimation として
    /// 先頭フレームから再生し直す。再生位置は維持しない）。戻り値は要求したページ数（ログ用）。
    fn redecode_visible_pages(&mut self, target: Option<(u32, u32)>) -> usize {
        let (path, is_raw_file, pages) = {
            let viewer = self.viewer.lock().unwrap();
            let Some(v) = viewer.as_ref() else { return 0 };
            let path = v.archive_path().clone();
            let is_raw_file = v.is_raw_file();
            let entries = v.entries();
            let pages: Vec<(usize, String, usize)> = v
                .visible_original_indices()
                .into_iter()
                .filter_map(|orig_i| {
                    entries.iter()
                        .find(|e| e.original_index == orig_i)
                        .map(|e| (
                            orig_i,
                            e.entry_name.clone(),
                            v.animation_frame_index(orig_i),
                        ))
                })
                .collect();
            (path, is_raw_file, pages)
        };

        {
            let mut cache = self.page_cache.lock().unwrap();
            for (orig_i, _, _) in &pages {
                // アニメページは「その場リサイズ」せず、稼働中の RingAnimation を破棄する。
                // この直後に静止画と同じ経路で target_size 付き再デコードを投げ、別 instance_id の
                // RingAnimation として先頭フレームから再生し直させる（insert_animation の
                // contains_animation ガードに弾かれないよう、結果が届く前に席を空けておく）。
                // 静止画ページに対しては no-op。
                cache.drop_animation_for_redecode(&path, *orig_i);
            }
        }
        let (exif_enabled, image_filter) = {
            let cfg = self.viewer_cfg.lock().unwrap();
            (cfg.exif_orientation_enabled, cfg.image_filter)
        };
        let near_unity_skip = self.near_unity_skip_policy();
        let vector_fit = self.pdf_vector_fit_policy();
        for (visible_order, (orig_i, entry_name, _)) in pages.iter().enumerate() {
            let key = (path.clone(), *orig_i);
            self.pending_loads.lock().unwrap().insert(key);
            self.dispatch_load_request(
                LoadRequest {
                    archive_path: path.clone(),
                    index: *orig_i,
                    entry_name: entry_name.clone(),
                    is_raw_file,
                    file_cache_entry: None,
                    target_size: target,
                    exif_enabled,
                    image_filter,
                    near_unity_skip,
                    vector_fit,
                    generation: self.decode_generation,
                },
                PagePriorityClass::Visible,
                visible_order,
            );
        }

        pages.len()
    }

    /// デコード条件を即時変更し、旧世代の保留記録と表示用キャッシュを解放する。
    /// 処理中の要求自体は停止できないが、LoadResultのgeneration照合で投入前に破棄される。
    fn begin_new_decode_generation(&mut self) {
        self.decode_generation = self.decode_generation.wrapping_add(1);
        self.active_decode_generation = self.decode_generation;
        self.preparing_decode_generation = None;
        self.req_tx.set_generations(self.active_decode_generation, None);
        self.page_cache.lock().unwrap().retain_generations(
            self.active_decode_generation,
            None,
        );
        self.pending_loads.lock().unwrap().clear();
        self.failed_loads.clear();
    }

    /// リサイズ系の再デコードでは旧表示を残し、最新世代をpreparingとして追加する。
    /// さらにリサイズされた場合は直前のpreparingをactiveへ昇格し、3世代以上を保持しない。
    fn begin_lazy_decode_generation(&mut self) {
        if let Some(preparing) = self.preparing_decode_generation {
            self.active_decode_generation = preparing;
        }
        self.decode_generation = self.decode_generation.wrapping_add(1);
        self.preparing_decode_generation = Some(self.decode_generation);
        self.req_tx.set_generations(
            self.active_decode_generation,
            self.preparing_decode_generation,
        );
        self.page_cache.lock().unwrap().retain_generations(
            self.active_decode_generation,
            self.preparing_decode_generation,
        );
        self.pending_loads.lock().unwrap().clear();
        self.failed_loads.retain(|key| {
            key.generation == self.active_decode_generation
                || Some(key.generation) == self.preparing_decode_generation
        });
    }

    /// フェーズ6: ビューアー窓のリサイズを通知する（winit_app.rs の WindowEvent::Resized から呼ぶ）。
    /// viewer_cfg.redecode_trigger_seq を進め、poll_resize_redecode() 側の変化検知に拾わせる。
    pub fn notify_viewer_resized(&mut self) {
        self.viewer_cfg.lock().unwrap().redecode_trigger_seq += 1;
    }

    /// ビューアー窓の生成時に、最初のページ要求から実ウィンドウ寸法を使わせる。
    /// 初回の同一サイズ Resized は再デコード対象にしないため、ここでは世代を進めず
    /// decode_target だけをページワーカーが走り出す前に合わせる。
    pub fn initialize_viewer_decode_target(&mut self, physical_size: (u32, u32)) {
        let cfg = self.viewer_cfg.lock().unwrap();
        if cfg.redecode_on_resize && !cfg.zoom_actual {
            self.decode_target = if cfg.magnifier_on {
                // 虫眼鏡ON中に開いたビューアーは、最初から原寸デコードにする。
                Some(crate::view_reader::magnifier_decode_target(self.config.max_decode_edge, 8192, Self::effective_fit_mode(&cfg)))
            } else {
                Some((physical_size.0.max(1), physical_size.1.max(1)))
            };
        }
    }

    /// 項目(D): 設定ダイアログの[反映]・ビューアーツールバーのチェックボックス、
    /// どちらの経路で viewer_cfg.exif_orientation_enabled が変わっても毎フレーム拾えるように
    /// poll_resize_redecode() と同じ「変化検知」方式にする（zoom_actual切替のredecode_trigger_seq
    /// とは違いデバウンス不要なので専用のseqは持たず、値そのものを直接比較する）。
    fn poll_exif_toggle(&mut self) {
        let now = self.viewer_cfg.lock().unwrap().exif_orientation_enabled;
        if now != self.exif_orientation_enabled_last_seen {
            self.exif_orientation_enabled_last_seen = now;
            self.redecode_after_exif_toggle(now);
        }
    }

    /// 項目(D): Exif Orientation ON/OFF設定を切り替えた直後に呼ぶ。リサイズ再デコードと違い
    /// デバウンスせず即時発火する。開いているアーカイブのPageCacheエントリを全破棄し、
    /// ビューアー側のテクスチャ/アニメ状態も全ページぶん破棄する。以降は毎フレームの
    /// prefetch_pages()/update_textures() が通常フローで再デコード・再アップロードを拾う
    /// （アニメは新規RingAnimationとして作り直されるため再生位置は先頭に戻る）。
    /// `enabled_now`: 切替後の値。OFF→ONなら手動回転をEXIF値へ強制リセット、ON→OFFなら
    /// 見た目維持のためEXIF回転角度ぶんを手動回転へ加算補正する（Bとの確定仕様）。
    fn redecode_after_exif_toggle(&mut self, enabled_now: bool) {
        let (path, is_raw_file, reference) = {
            let viewer = self.viewer.lock().unwrap();
            let Some(v) = viewer.as_ref() else { return };
            (v.archive_path().clone(), v.is_raw_file(), v.rotation_correction_reference_page())
        };

        {
            let mut cfg = self.viewer_cfg.lock().unwrap();
            let mut viewer = self.viewer.lock().unwrap();
            if let Some(v) = viewer.as_mut() {
                if enabled_now {
                    v.on_exif_orientation_enabled(&mut cfg);
                } else {
                    // ON→OFFの角度補正はAVIFを除く（軽量なOrientation単体検出パスが無いため既知の制限）。
                    let exif_deg = reference
                        .and_then(|(_, entry_name)| self.read_entry_bytes_sync(&path, is_raw_file, &entry_name))
                        .map(|buf| crate::fs::archive::decode::detect_orientation_for_toggle(&buf))
                        .map(crate::rotation::orientation_rotation_degrees)
                        .unwrap_or(0);
                    v.on_exif_orientation_disabled(&mut cfg, exif_deg);
                }
            }
        }

        self.page_cache.lock().unwrap().remove_all_for_path(&path);
        self.begin_new_decode_generation();
        if let Some(v) = self.viewer.lock().unwrap().as_mut() {
            v.invalidate_all_pages();
        }
    }

    /// 設定ダイアログの[反映]・ツールバー等どの経路で viewer_cfg.image_filter が変わっても
    /// 毎フレーム拾えるように、EXIF Orientationと同じ「変化検知」方式にする。
    /// 比較は`normalize_for_change_detection`を通した値で行う。無効化されたステージの
    /// 値だけが動いても実際の描画には影響しない（apply_image_filtersがスキップする）ため、
    /// そのケースでは再デコードを発火させないガードレールになる。
    fn poll_image_filter_change(&mut self) {
        let now = crate::image_filter::normalize_for_change_detection(
            self.viewer_cfg.lock().unwrap().image_filter,
        );
        if now != self.image_filter_last_seen {
            self.image_filter_last_seen = now;
            self.redecode_after_image_filter_change();
        }
    }

    /// P8: 等倍に近い縮小のスキップ条件。設定がONで、かつ通常表示（基準解像度が「ウィンドウ追従」で、
    /// 原寸ズーム・虫眼鏡のどちらでもない）のときだけ Some。原寸・虫眼鏡の目標は上限幅の正方形で
    /// 「ウィンドウに合わせた縮小」ではないため対象外にする。元画像がテクスチャ上限を超えるときは必ず縮小する。
    /// PDFの描画で、デコード目標を「枠」として扱うか（`LoadRequest::vector_fit`）。
    /// 虫眼鏡中（拡大しても文字が鮮明なように）と、ウィンドウ追従中（原寸ボタンを除く）は枠に合わせて描く。
    /// 原寸ボタン・追従OFF（原寸固定）は、原寸（2倍＝144dpi相当）を基準に箱は上限として扱う。
    fn pdf_vector_fit_policy(&self) -> bool {
        let cfg = self.viewer_cfg.lock().unwrap();
        cfg.magnifier_on || (cfg.redecode_on_resize && !cfg.zoom_actual)
    }

    fn near_unity_skip_policy(&self) -> Option<crate::cache::NearUnitySkip> {
        let (enabled, follow_window, zoom_actual, magnifier_on) = {
            let cfg = self.viewer_cfg.lock().unwrap();
            (cfg.near_unity_skip_enabled, cfg.redecode_on_resize, cfg.zoom_actual, cfg.magnifier_on)
        };
        if !enabled || !follow_window || zoom_actual || magnifier_on {
            return None;
        }
        let max_side = self.viewer.lock().unwrap().as_ref().map_or(8192, |v| v.max_texture_side()).min(u32::MAX as usize) as u32;
        Some(crate::cache::NearUnitySkip { min_scale: crate::cache::NEAR_UNITY_SKIP_SCALE, max_side })
    }

    /// P8の設定（GUIのON/OFF）が変わったら、開いているアーカイブの静止画を新条件で再デコードする。
    /// 画像フィルター変更と同じ即時発火・静止画のみ（アニメは触らない）。
    fn poll_near_unity_skip_change(&mut self) {
        let now = self.viewer_cfg.lock().unwrap().near_unity_skip_enabled;
        if now != self.near_unity_skip_last_seen {
            self.near_unity_skip_last_seen = now;
            let Some(path) = self.viewer.lock().unwrap().as_ref().map(|v| v.archive_path().clone()) else { return };
            self.page_cache.lock().unwrap().remove_static_pages_for_path(&path);
            self.begin_new_decode_generation();
            if let Some(v) = self.viewer.lock().unwrap().as_mut() {
                v.invalidate_static_pages();
            }
        }
    }

    /// エクスプローラーメニューのツールボックストグルで viewer_cfg.tool_palette.visible が
    /// 変わっても、開きっぱなしのビューアー（ViewerStateはcfgを起動時に一度コピーして以後は
    /// 自分の変更をcfgへ書き戻すだけの片方向同期）へライブ反映されないため、他の変化検知と
    /// 同じ方式で毎フレーム拾ってViewerState側へ書き戻す。
    fn poll_tool_palette_visible_change(&mut self) {
        let now = self.viewer_cfg.lock().unwrap().tool_palette.visible;
        if now != self.tool_palette_visible_last_seen {
            self.tool_palette_visible_last_seen = now;
            if let Some(v) = self.viewer.lock().unwrap().as_mut() {
                v.sync_tool_palette_visible(now);
            }
        }
    }

    /// 画像処理フィルター設定を変更した直後に呼ぶ。EXIF Orientationトグルと同じく即時発火
    /// （ドラッグ中のデバウンスは別フェーズでスライダー側に実装する）。フィルターは
    /// PageContent::Staticにしか適用されないため、開いているアーカイブの静止画エントリのみ
    /// 破棄する。アニメページ（PageCache::animations・ViewerState::anim_states）は一切
    /// 触らないので、見開きで片方がアニメでも再生位置は維持されたまま静止画側だけ再デコードされる。
    fn redecode_after_image_filter_change(&mut self) {
        let Some(path) = self.viewer.lock().unwrap().as_ref().map(|v| v.archive_path().clone()) else { return };
        self.page_cache.lock().unwrap().remove_static_pages_for_path(&path);
        self.begin_new_decode_generation();
        if let Some(v) = self.viewer.lock().unwrap().as_mut() {
            v.invalidate_static_pages();
        }
    }

    /// 項目(D)ON→OFF切替の角度補正専用: 1エントリの生バイトを同期的に読む（FileCacheヒット
    /// 優先、ミス時は生画像ファイルのみディスクへフォールバック）。小さい単発読み込みのため
    /// メインスレッドで同期実行しても許容できる想定。取得できなければ補正無し(0度)として扱う。
    fn read_entry_bytes_sync(&self, path: &std::path::Path, is_raw_file: bool, entry_name: &str) -> Option<Vec<u8>> {
        if is_raw_file {
            return match self.file_cache.get(&path.to_path_buf()) {
                Some(crate::cache::FileCacheEntry::Raw(bytes)) => Some(bytes.to_vec()),
                _ => std::fs::read(path).ok(),
            };
        }
        match self.file_cache.get(&path.to_path_buf())? {
            crate::cache::FileCacheEntry::Extracted(map) => map.get(entry_name).cloned(),
            crate::cache::FileCacheEntry::Raw(bytes) => {
                let mut archive = ::zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).ok()?;
                crate::fs::archive::load_bytes_from_archive(&mut archive, entry_name).map(|(b, _)| b)
            }
        }
    }

    /// 終了時に状態を永続化する（旧 eframe::App::on_exit 相当）。
    pub fn on_exit(&mut self) {
        self.req_tx.shutdown();
        self.identity_worker.shutdown();
        self.marker_probe.shutdown();
        self.thumb_hash.shutdown();
        self.shutdown_marker_compare();
        // 編集モードONのまま終了しても、タグ選択を確定保存する。
        self.deactivate_tag_main_edit();
        self.flush_current_sort_if_changed();
        self.flush_current_bookmark_if_enabled();
        self.flush_seen_markers();
        self.persist_state();
    }

    /// タグパネル高画質プレビュー: ワーカー結果を受けてテクスチャ化する。
    /// 受信時点で選択中ファイルと一致しなければ（選択が変わった後の古い結果）破棄する。
    fn apply_tag_preview_result(&mut self, ctx: &egui::Context, result: ThumbResult) {
        if self.tag_preview_pending.as_deref() == Some(result.path.as_path()) {
            self.tag_preview_pending = None;
        }
        let Some(idx) = self.selected_archive_index else { return };
        let Some(current_path) = self.archives.get(idx) else { return };
        if *current_path != result.path {
            return;
        }
        let Some(rgba) = result.rgba else { return };
        let name = result.path.display().to_string();
        let tex = upload_texture(ctx, &name, &rgba);
        self.tag_preview_texture = Some((result.path, tex));
    }

    pub(super) fn poll_workers(&mut self, ctx: &egui::Context) {
        if self.thumb_generation_state.requested_edge != self.config.thumb_size
            || self.thumb_generation_state.requested_filter != self.config.thumb_filter.thumbnail_cache_id()
        {
            self.refresh_thumbnail_generation_state();
        }
        self.poll_mount_checks();
        self.poll_reveal();

        // バックグラウンドスキャン結果をポーリング
        self.poll_scan();
        self.poll_tree_scan();
        self.poll_tree_reload();
        self.poll_tree_mtimes();
        self.poll_tree_autofocus();
        self.poll_search();
        self.poll_tag_search();
        self.poll_tag_scan();
        self.poll_tag_apply();
        self.poll_tag_trial();
        self.poll_identity_results();
        self.poll_marker_probe();
        self.poll_thumb_hash();
        self.poll_sim_cross();
        self.apply_pending_similar_entry();
        self.poll_marker_compare();
        self.poll_similar_focus();

        // サムネイルワーカーからの結果を受信してGPUテクスチャへアップロード
        // 手すき生成の保留は数えない（1件ごとにハッシュ・サマリーの更新が走るのを避ける）。
        let was_pending = self.normal_thumb_pending() > 0;
        let thumb_results: Vec<ThumbResult> =
            std::iter::from_fn(|| self.thumb_res_rx.try_recv().ok()).collect();
        // 台帳由来の結果（検索・タグ検索）の表示中に「実体が無い」と分かったファイル（表示中の一覧から外す）。
        let mut missing_in_search: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
        for result in thumb_results {
            if result.session_id != self.thumb_session.load(std::sync::atomic::Ordering::Acquire) {
                continue;
            }
            // 検索結果・タグ検索の結果（台帳全件）には、消したがまだ台帳に「確認済」で残っているファイルが混ざる。
            // 実体が無いと分かったものは、赤Xを付けずに一覧から外す（DBは触らない）。
            // ネットワークマウント配下は、接続不調でstatに失敗しただけの可能性があるので外さない（従来どおり）。
            if result.missing
                && !result.is_tag_preview
                && self.in_ledger_result_view()
                && self.network_mount_root_cached(&result.path).is_none()
            {
                if result.stage == ThumbResultStage::Complete {
                    self.thumb_pending.remove(&result.path);
                    self.idle_thumb_completed(&result.path);
                }
                if self.archives.contains(&result.path) {
                    missing_in_search.insert(result.path);
                }
                continue;
            }
            if result.is_tag_preview {
                // タグパネル高画質プレビュー専用の結果。グリッド用の
                // current_dir/requested_edge一致フィルタは適用しない
                // （タグパネル専用の固定解像度で送っているため一致しない）。
                self.apply_tag_preview_result(ctx, result);
                continue;
            }
            if result.path.parent().is_some_and(|parent| parent == self.current_dir)
                && (result.requested_edge != self.thumb_generation_state.requested_edge
                    || result.requested_filter != self.thumb_generation_state.requested_filter)
            {
                continue;
            }
            let current_source_key = result.path.parent().and_then(|dir| {
                let filename = result.path.file_name()?.to_str()?;
                self.spread_db.as_ref().and_then(|db| {
                    crate::spread_state::read_thumbnail_selection(db, dir, filename)
                }).map(|selection| crate::cache::thumbnail_selection_cache_key(&selection))
            });
            // 設定変更前に投入済みだったワーカー結果は、GPU表示にもpending状態にも反映しない。
            if result.source_key != current_source_key {
                continue;
            }
            if result.stage == ThumbResultStage::Complete {
                self.trace_thumb_done(&result.path);
                self.thumb_pending.remove(&result.path);
                self.idle_thumb_completed(&result.path);
            }
            match result.rgba {
                Some(rgba) => {
                    // 「消した組」ウィンドウが開いている間は、一覧に無いファイル（別フォルダのもの）のサムネも受け取る。
                    if (self.archives.contains(&result.path) || self.dismissed_window.is_some())
                        && (self.thumb_display_requested.contains(&result.path)
                            || self.thumbnails.contains_key(&result.path))
                    {
                        let name = result.path.display().to_string();
                        let tex = upload_texture(ctx, &name, &rgba);
                        // 新形式（現設定の完成品）が届いたら、旧形式の印を外す。旧画像のプレビューでは外さない。
                        if result.stage == ThumbResultStage::Complete {
                            self.thumb_stale_textures.remove(&result.path);
                        }
                        self.thumbnails.insert(result.path, tex);
                    }
                }
                None => {
                    if result.stage == ThumbResultStage::Complete && result.failed {
                        self.maybe_check_mount_after_failure(&result.path);
                        self.thumb_failed.insert(result.path);
                    }
                }
            }
        }
        if !missing_in_search.is_empty() {
            self.drop_missing_from_search_view(&missing_in_search);
        }
        self.pump_perf_fixture_all_thumbs();
        self.pump_thumbnail_queue(ctx);
        self.pump_idle_thumbnails(ctx);
        // pending が空になった瞬間に最終カウントを更新する
        let idle_finished = self.take_idle_thumb_report();
        let just_finished = (was_pending && self.normal_thumb_pending() == 0) || idle_finished;
        if just_finished {
            self.trace_thumb_summary();
            // 後から生成されたサムネのハッシュを拾う。
            // 計測: 待ちのキューも空になった時が「サムネ生成の完了」。この完了を先に記録してから依頼する
            // （dHash側が「サムネ完了後の依頼」と判定できるように）。サムネのみモードでは依頼自体が抑止される。
            let thumb_only = crate::perf_fixture::is_thumb_only();
            // 未送信の本当の集合は thumb_queued（送信で外れる）。キュー本体には、優先キュー経由で送った後の
            // 古い要素が残りうる（通常は先読みの窓の絞り込みで捨てられる）ので、空かどうかの判定には使わない。
            if self.thumb_queued.is_empty() && self.perf_fixture_all_thumbs_sent() {
                crate::perf_fixture::stage_done(crate::perf_fixture::Stage::Thumb);
            }
            if !thumb_only {
                self.request_thumb_hash();
            }
        }

        // cd_summary バックグラウンド計算の結果をポーリング
        if let Some(ref rx) = self.cd_summary_rx {
            if let Ok((path, current, total, replacing_old)) = rx.try_recv() {
                // 現在の CD/LS ディレクトリに対応する結果のみ反映（古い結果を捨てる）
                let is_current = self.viewing_dir.as_ref() == Some(&path);
                if is_current {
                    self.cd_summary = Some((path, current, total, replacing_old));
                }
                self.cd_summary_rx = None;
                self.cd_summary_updated_at = Some(std::time::Instant::now());
            }
        }

        // サムネ処理中は2秒ごと、完了直後は即座にバックグラウンド再計算をスケジュール
        if self.cd_summary.is_some() && self.cd_summary_rx.is_none() && (just_finished || !self.thumb_pending.is_empty()) {
            let elapsed = self
                .cd_summary_updated_at
                .map_or(f32::MAX, |t| t.elapsed().as_secs_f32());
            if just_finished || elapsed >= 2.0 {
                // archives は current_dir のものなので、サマリー対象が一致する場合のみ再計算する
                let refresh_target = match self.cd_summary {
                    Some((ref cd_path, _, _, _)) if *cd_path == self.current_dir => Some(cd_path.clone()),
                    _ => None,
                };
                if let Some(path) = refresh_target {
                    self.cd_summary_rx = Some(spawn_summary_worker(
                        path,
                        self.archive_filenames(),
                        self.cache_db.clone(),
                        self.config.thumb_size,
                        self.config.thumb_filter.thumbnail_cache_id(),
                        self.thumb_failed.iter().filter_map(|path| {
                            path.file_name().and_then(|name| name.to_str()).map(str::to_owned)
                        }).collect(),
                        self.egui_ctx.clone(),
                    ));
                }
            }
        }

        // FileCache ワーカーからの結果を受信して横キャッシュへ投入。
        // None は「予算超過スキップ or 読み込み失敗」でキャッシュには入れないが、
        // pending解放と保留リクエストのフラッシュ（ディスク直読みフォールバック）は行う。
        let file_results: Vec<(PathBuf, Option<FileCacheEntry>)> =
            std::iter::from_fn(|| self.file_cache_res_rx.try_recv().ok()).collect();
        let cur_viewer_path = self.viewer.lock().unwrap().as_ref().map(|v| v.archive_path().clone());
        for (path, entry) in file_results {
            if let Some(tr) = self.open_trace.as_ref().filter(|t| t.path == path) {
                crate::log_perf!(
                    "[perf/open] {} FileCache到着 viewer開始から={} クリックから={:.1}ms 取得={}",
                    super::open_progress::trace_name(&path),
                    tr.t_viewer.map_or("-".to_string(), |t| format!("{:.1}ms", t.elapsed().as_secs_f64() * 1000.0)),
                    tr.t_click.elapsed().as_secs_f64() * 1000.0,
                    if entry.is_some() { "あり" } else { "なし(予算超過/失敗)" },
                );
            }
            self.file_cache_pending.remove(&path);
            if let Some(entry) = entry {
                let current = cur_viewer_path.clone().unwrap_or_else(|| path.clone());
                self.file_cache.insert(path.clone(), entry, &current, &self.archives);
                // ディスク直読み時の一時失敗なら、準備済みデータから再試行できる。
                self.failed_loads.retain(|key| key.archive_path != path);
            }
            // 7zの展開待ちで保留していたページ/サムネ要求をまとめてフラッシュする。
            if let Some(deferred) = self.deferred_archive_requests.remove(&path) {
                let file_cache_entry = self.file_cache.get(&path);
                for d in deferred {
                    match d {
                        DeferredArchiveRequest::Page(mut job) => {
                            job.payload.file_cache_entry = file_cache_entry.clone();
                            if job.key.generation == self.active_decode_generation
                                || Some(job.key.generation) == self.preparing_decode_generation
                            {
                                let _ = self.req_tx.submit(job);
                            }
                        }
                        DeferredArchiveRequest::Thumb(mut req) => {
                            req.file_cache_entry = file_cache_entry.clone();
                            let original_index = req.original_index;
                            let archive_path = req.archive_path.clone();
                            if self.entry_thumb_req_tx.send(req).is_ok() {
                                if let Some(v) = self.viewer.lock().unwrap().as_mut() {
                                    if *v.archive_path() == archive_path {
                                        v.mark_thumb_pending(original_index);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // ワーカーからの結果を PageCache へ投入
        let results: Vec<LoadResult> =
            std::iter::from_fn(|| self.res_rx.lock().unwrap().try_recv().ok()).collect();
        let (cur_path, cur_idx) = self
            .viewer
            .lock().unwrap()
            .as_ref()
            .map(|v| {
                let sorted_lo = v.spread_lo().max(0) as usize;
                let orig = if sorted_lo < v.entries().len() {
                    v.entries()[sorted_lo].original_index
                } else {
                    0
                };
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
            let failed_key = DecodeJobKey {
                archive_path: result.archive_path.clone(),
                page_index: result.index,
                generation: result.generation,
            };
            if let Some(tr) = self.open_trace.as_mut().filter(|t| t.path == result.archive_path && t.pages_logged < 3) {
                tr.pages_logged += 1;
                crate::log_perf!(
                    "[perf/open] {} ページ到着 index={} 表示中={} 結果={} viewer開始から={} クリックから={:.1}ms",
                    super::open_progress::trace_name(&result.archive_path),
                    result.index,
                    result.index == cur_idx,
                    if matches!(result.outcome, DecodeJobOutcome::Ready(_)) { "OK" } else { "失敗/取消" },
                    tr.t_viewer.map_or("-".to_string(), |t| format!("{:.1}ms", t.elapsed().as_secs_f64() * 1000.0)),
                    tr.t_click.elapsed().as_secs_f64() * 1000.0,
                );
            }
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

    pub(super) fn prefetch_pages(&mut self) {
        // スライディングウィンドウ: ビューア表示中に前後ページを先読み
        let viewer_prefetch = self.viewer.lock().unwrap().as_ref().map(|viewer| {
            let cur = viewer.spread_lo().max(0) as usize;
            (
                cur,
                viewer.archive_path().clone(),
                viewer.entries().to_vec(),
                viewer.is_raw_file(),
                viewer.visible_original_indices(),
            )
        });
        let visible_animation_active = viewer_prefetch.as_ref().is_some_and(
            |(_, path, _, _, visible_orig)| {
                let cache = self.page_cache.lock().unwrap();
                visible_orig.iter().any(|orig_i| {
                    matches!(
                        cache.get_best(
                            path,
                            *orig_i,
                            self.active_decode_generation,
                            self.preparing_decode_generation,
                        ),
                        Some((_, crate::cache::PageContent::Animated(_)))
                    )
                })
            },
        );
        // アニメ中は、新しいAhead/Behindを開始させない。ただしスレッドに余裕がある環境では、
        // 直後の1ページだけは先読みする（投機実行1本）。静止画またはビューアー終了時は
        // 通常の1並列へ必ず戻し、状態の戻し忘れを作らない。
        let animation_next_page = animation_next_page_prefetch_allowed(self.config.resolved_decode_threads());
        self.req_tx.set_max_speculative_running(if visible_animation_active && !animation_next_page { 0 } else { 1 });

        let mut desired_job_keys = HashSet::new();
        let mut desired_pending_keys = HashSet::new();
        if let Some((cur, path, entries, is_raw_file, visible_orig)) = viewer_prefetch {
            let total = entries.len();
            let visible_positions: Vec<usize> = entries.iter().enumerate()
                .filter_map(|(i, entry)| visible_orig.contains(&entry.original_index).then_some(i))
                .collect();
            let visible_lo = visible_positions.iter().copied().min().unwrap_or(cur);
            let visible_hi = visible_positions.iter().copied().max().unwrap_or(cur);
            let start = cur.saturating_sub(crate::cache::PREFETCH_BEHIND);
            let end = (cur + crate::cache::PREFETCH_AHEAD + 1).min(total);
            let (exif_enabled, image_filter) = {
                let cfg = self.viewer_cfg.lock().unwrap();
                (cfg.exif_orientation_enabled, cfg.image_filter)
            };
            let near_unity_skip = self.near_unity_skip_policy();
        let vector_fit = self.pdf_vector_fit_policy();
            let requested_generation = self.preparing_decode_generation
                .unwrap_or(self.active_decode_generation);
            // submit直後にワーカーが起床できるため、投入順自体も優先順に揃える。
            let ordered_indices = ordered_page_indices(
                &visible_positions,
                visible_lo,
                visible_hi,
                start,
                end,
                visible_animation_active,
                animation_next_page,
            );
            for i in ordered_indices {
                let orig_i = entries[i].original_index;
                // 予算超過(bypass)と判明済みのページは、現在表示中でない限り先読み対象から外す。
                // bypass はキャッシュに残らないため、先読みし続けると無限に再デコードされてしまう。
                if !visible_orig.contains(&orig_i)
                    && self.page_cache.lock().unwrap().is_known_bypass(&path, orig_i, requested_generation)
                {
                    continue;
                }
                let key = (path.clone(), orig_i);
                if !self.page_cache.lock().unwrap().contains(&path, orig_i, requested_generation) {
                    let job_key = DecodeJobKey {
                        archive_path: path.clone(),
                        page_index: orig_i,
                        generation: requested_generation,
                    };
                    if self.failed_loads.contains(&job_key) {
                        continue;
                    }
                    desired_job_keys.insert(job_key.clone());
                    desired_pending_keys.insert(key.clone());
                    let (class, distance) = if visible_orig.contains(&orig_i) {
                        (PagePriorityClass::Visible, i.saturating_sub(visible_lo))
                    } else if i > visible_hi {
                        (PagePriorityClass::Ahead, i - visible_hi)
                    } else {
                        (PagePriorityClass::Behind, visible_lo - i)
                    };
                    let already_pending = self.pending_loads.lock().unwrap().contains(&key);
                    // キュー内なら再投入で優先度だけ更新する。7zのFileCache待ちで
                    // deferred側にいる要求は重複追加しない。
                    if !already_pending || self.req_tx.contains(&job_key) {
                        self.pending_loads.lock().unwrap().insert(key);
                        self.dispatch_load_request(
                            LoadRequest {
                                archive_path: path.clone(),
                                index: orig_i,
                                entry_name: entries[i].entry_name.clone(),
                                is_raw_file,
                                file_cache_entry: None,
                                target_size: self.decode_target,
                                exif_enabled,
                                image_filter,
                                near_unity_skip,
                                vector_fit,
                                generation: requested_generation,
                            },
                            class,
                            distance,
                        );
                    }
                }
            }
        }
        self.req_tx.retain_desired_keys(&desired_job_keys);
        self.pending_loads.lock().unwrap().retain(|key| desired_pending_keys.contains(key));
        for requests in self.deferred_archive_requests.values_mut() {
            requests.retain(|request| match request {
                DeferredArchiveRequest::Page(job) => desired_job_keys.contains(&job.key),
                DeferredArchiveRequest::Thumb(_) => true,
            });
        }
        self.deferred_archive_requests.retain(|_, requests| !requests.is_empty());
    }

    /// ファイルが FileCache 未登録かつ未リクエストの場合にバックグラウンド読み込みを起動する。
    pub(super) fn ensure_file_cached(&mut self, path: PathBuf) {
        if !self.file_cache.contains(&path) && !self.file_cache_pending.contains(&path) {
            let _ = self.file_cache_req_tx.send(path.clone());
            self.file_cache_pending.insert(path);
        }
    }
}

#[cfg(test)]
mod animation_prefetch_tests {
    use super::{animation_next_page_prefetch_allowed, ordered_page_indices};

    #[test]
    fn static_page_keeps_visible_ahead_behind_order() {
        assert_eq!(
            ordered_page_indices(&[5], 5, 5, 2, 9, false, false),
            vec![5, 6, 7, 8, 4, 3, 2],
        );
        // 静止画では、アニメ用の指定は結果に影響しない
        assert_eq!(
            ordered_page_indices(&[5], 5, 5, 2, 9, false, true),
            vec![5, 6, 7, 8, 4, 3, 2],
        );
    }

    #[test]
    fn visible_animation_excludes_all_nonvisible_page_prefetch() {
        assert_eq!(
            ordered_page_indices(&[5], 5, 5, 2, 9, true, false),
            vec![5],
        );
    }

    #[test]
    fn spread_with_animation_keeps_both_visible_pages() {
        assert_eq!(
            ordered_page_indices(&[5, 6], 5, 6, 2, 10, true, false),
            vec![5, 6],
        );
    }

    #[test]
    fn visible_animation_with_headroom_keeps_only_the_next_page() {
        // 直後の1ページだけ（前方2ページ目以降・後方は含めない）
        assert_eq!(ordered_page_indices(&[5], 5, 5, 2, 9, true, true), vec![5, 6]);
        // 見開きは、表示中の2ページの次
        assert_eq!(ordered_page_indices(&[5, 6], 5, 6, 2, 10, true, true), vec![5, 6, 7]);
    }

    #[test]
    fn next_page_is_dropped_at_the_end_of_the_archive() {
        // 最終ページ（窓の終端）の次は無い
        assert_eq!(ordered_page_indices(&[8], 8, 8, 3, 9, true, true), vec![8]);
    }

    #[test]
    fn animation_prefetch_needs_enough_decode_threads() {
        assert!(!animation_next_page_prefetch_allowed(1));
        assert!(!animation_next_page_prefetch_allowed(3));
        assert!(animation_next_page_prefetch_allowed(4));
        assert!(animation_next_page_prefetch_allowed(16));
    }
}

/// RgbaImage を egui のテクスチャとして登録する
fn upload_texture(ctx: &egui::Context, name: &str, rgba: &image::RgbaImage) -> egui::TextureHandle {
    let (w, h) = rgba.dimensions();
    let color_image = egui::ColorImage::from_rgba_unmultiplied(
        [w as usize, h as usize],
        rgba.as_raw(),
    );
    ctx.load_texture(name, color_image, egui::TextureOptions::LINEAR)
}

/// EntryThumbRequestを送出する。7zがFileCacheへの展開待ちの間は保留キューへ積んで、
/// 展開完了後にまとめて送る（デコードワーカー側でのスレッドごとの重複展開を避けるため）。
/// フリー関数にしているのは、呼び出し元で`viewer: &mut ViewerState`（`self.viewer`の
/// MutexGuard経由）を同時に借用する必要があり、`&mut self`メソッドにすると
/// 呼び出し元で二重借用エラーになるため（個別フィールド借用なら共存できる）。
pub(super) fn dispatch_thumb_request(
    file_cache: &FileCache,
    file_cache_pending: &HashSet<PathBuf>,
    deferred_archive_requests: &mut HashMap<PathBuf, Vec<DeferredArchiveRequest>>,
    entry_thumb_req_tx: &mpsc::Sender<EntryThumbRequest>,
    mut req: EntryThumbRequest,
    viewer: &mut ViewerState,
) {
    let entry = file_cache.get(&req.archive_path);
    if entry.is_none()
        && !req.is_raw_file
        && archive::is_7z_path(&req.archive_path)
        && file_cache_pending.contains(&req.archive_path)
    {
        deferred_archive_requests
            .entry(req.archive_path.clone())
            .or_default()
            .push(DeferredArchiveRequest::Thumb(req));
        return;
    }
    req.file_cache_entry = entry;
    let original_index = req.original_index;
    if entry_thumb_req_tx.send(req).is_ok() {
        viewer.mark_thumb_pending(original_index);
    }
}

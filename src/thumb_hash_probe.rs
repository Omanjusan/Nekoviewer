//! 「似ている画像」の判定を見直すための計測ログ（低情報画像の誤検出対策の P1）。
//!
//! 環境変数 `NEKO_SIMHASH_LOG` に出力先のパスを入れて起動したときだけ動く。未設定なら何もしない（判定にも影響しない）。
//! ファイル名・パスは書かず、ファイルIDだけを書く。リリースビルドでも使える。
//!
//! 出力は TSV（追記）。行の種類は先頭の列で分ける。
//! - `IMG`: 画像（サムネ）ごとの指標。1プロセスにつき1IDで1回。ハッシュ計算の走査でサムネを読んだときに書く。
//!   距離が `PARTNER_MAX_DISTANCE` 以下の組の相手は、相手のフォルダのサムネDB（既存のものだけ・読み取り専用）から読んで書く
//! - `PAIR`: 照合で残った組（FP一致・消失・同じパスは除いた後）。1プロセスにつき1組で1回。
//!   `low_ok` が 0 の組は低情報の判定で落ちた組（「？」には出ない）
//!
//! 格子（9×8・17×16・中身の切り出し17×16）はセルの平均輝度をそのまま16進で書く。
//! マスクの基準などは、ログを読む側で後から自由に変えて試せるようにするため。

use std::collections::HashSet;
use std::fs::File;
use std::io::Write;
use std::sync::{Mutex, OnceLock};

use crate::thumb_hash;

/// 出力先を指定する環境変数。
pub const ENV_VAR: &str = "NEKO_SIMHASH_LOG";
/// ログの形式の世代。列を変えたら上げる。
const FORMAT_VERSION: u32 = 2;

/// 中身（背景でない画素）とみなす、背景輝度との差。
const CONTENT_DIFF: u8 = 32;
/// 背景を決めるときに見る、外周の幅（画素）。
const BORDER_PX: usize = 2;

struct Probe {
    file: Mutex<File>,
    seen_images: Mutex<HashSet<u64>>,
    seen_pairs: Mutex<HashSet<(u64, u64)>>,
}

fn probe() -> Option<&'static Probe> {
    static PROBE: OnceLock<Option<Probe>> = OnceLock::new();
    PROBE
        .get_or_init(|| {
            let path = std::env::var_os(ENV_VAR)?;
            let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path).ok()?;
            let _ = writeln!(file, "{}", header());
            Some(Probe { file: Mutex::new(file), seen_images: Mutex::new(HashSet::new()), seen_pairs: Mutex::new(HashSet::new()) })
        })
        .as_ref()
}

fn header() -> String {
    format!(
        "#simhash-probe v{FORMAT_VERSION}\n#IMG\tid\tw\th\tdhash\tcell_lo\tcell_hi\tluma_mean\tluma_std\tcb_std\tcr_std\
         \tdom_ratio\teff_bins\tbg_luma\tbg_border_ratio\tcontent_ratio\tbbox_x0\tbbox_y0\tbbox_x1\tbbox_y1\
         \tgrid9x8\tgrid17x16\tcrop17x16\n#PAIR\tid_a\tid_b\tdistance\tdismissed\tlow_ok"
    )
}

fn write_line(p: &Probe, line: &str) {
    if let Ok(mut f) = p.file.lock() {
        let _ = writeln!(f, "{line}");
    }
}

/// 記録済みか（ロックに失敗したら記録済みとみなす）。
fn image_seen(p: &Probe, id: u64) -> bool {
    p.seen_images.lock().map(|s| s.contains(&id)).unwrap_or(true)
}

/// サムネ（JPEG などの画像バイト列）の指標を `IMG` 行として書く。無効・記録済み・デコード不可なら何もしない。
pub fn log_image(id: u64, bytes: &[u8]) {
    let Some(p) = probe() else { return };
    if image_seen(p, id) {
        return;
    }
    let Ok(img) = image::load_from_memory(bytes) else { return };
    if !p.seen_images.lock().map(|mut s| s.insert(id)).unwrap_or(false) {
        return;
    }
    // dHash は本番の照合と同じ関数（同じ輝度変換）で出す。
    let dhash = thumb_hash::dhash_from_image_bytes(bytes);
    let rgb = img.to_rgb8();
    if let Some(line) = image_line(id, rgb.width() as usize, rgb.height() as usize, rgb.as_raw(), dhash) {
        write_line(p, &line);
    }
}

/// 組の相手など、表示中のフォルダ以外の画像の `IMG` 行を書く。無効・記録済みなら `read` を呼ばない。
/// `read` はサムネのバイト列を返す（読めなければ None。そのときは記録済みにしないので、後で再挑戦する）。
pub fn log_image_with(id: u64, read: impl FnOnce() -> Option<Vec<u8>>) {
    let Some(p) = probe() else { return };
    if image_seen(p, id) {
        return;
    }
    if let Some(bytes) = read() {
        log_image(id, &bytes);
    }
}

/// 組の相手の `IMG` 行も書く距離の上限。これより遠い組は分析に使わないので、相手のサムネを読まない。
pub const PARTNER_MAX_DISTANCE: u8 = 9;

/// 照合で残った組を `PAIR` 行として書く。無効・記録済みなら何もしない。
/// `low_ok` は低情報の判定（`thumb_low_info::pair_allowed`）を通ったか（false の組は「？」に出ない）。
pub fn log_pair(a: u64, b: u64, distance: u8, dismissed: bool, low_ok: bool) {
    let Some(p) = probe() else { return };
    let key = (a.min(b), a.max(b));
    if !p.seen_pairs.lock().map(|mut s| s.insert(key)).unwrap_or(false) {
        return;
    }
    write_line(p, &format!("PAIR\t{}\t{}\t{distance}\t{}\t{}", key.0, key.1, u8::from(dismissed), u8::from(low_ok)));
}

/// RGB（行優先、`w * h * 3` バイト）から `IMG` 行を作る。小さすぎれば None。
/// `dhash` は本番の照合で使う値（`thumb_hash::dhash_from_image_bytes`）。
fn image_line(id: u64, w: usize, h: usize, rgb: &[u8], dhash: Option<u64>) -> Option<String> {
    let m = measure(w, h, rgb)?;
    let hex = |v: &[u8]| v.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let dhash = dhash.map_or_else(|| "-".to_owned(), |h| format!("{h:016x}"));
    let (bx0, by0, bx1, by1) = m.bbox.unwrap_or((0, 0, 0, 0));
    Some(format!(
        "IMG\t{id}\t{w}\t{h}\t{dhash}\t{}\t{}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.4}\t{}\t{}\t{:.4}\t{:.4}\t{bx0}\t{by0}\t{bx1}\t{by1}\t{}\t{}\t{}",
        m.cell_lo,
        m.cell_hi,
        m.luma_mean,
        m.luma_std,
        m.cb_std,
        m.cr_std,
        m.dom_ratio,
        m.eff_bins,
        m.bg_luma,
        m.bg_border_ratio,
        m.content_ratio,
        hex(&m.grid9x8),
        hex(&m.grid17x16),
        m.crop17x16.as_deref().map_or_else(|| "-".to_owned(), hex),
    ))
}

#[derive(Debug)]
struct Metrics {
    cell_lo: u8,
    cell_hi: u8,
    luma_mean: f64,
    luma_std: f64,
    cb_std: f64,
    cr_std: f64,
    /// RGB を各4段階（計64ビン）にしたヒストグラムの最大ビンの占有率。
    dom_ratio: f64,
    /// 全体の1%以上を占めるビンの数。
    eff_bins: usize,
    /// 外周の多数決で決めた背景の輝度。
    bg_luma: u8,
    /// 外周のうち、背景と同じ輝度帯にある画素の割合（背景が一様かの目安）。
    bg_border_ratio: f64,
    /// 中身（背景との差が `CONTENT_DIFF` 超）の画素の割合。
    content_ratio: f64,
    /// 中身を囲む矩形（0〜255 に正規化。x1・y1 は含む端）。中身が無ければ None。
    bbox: Option<(u8, u8, u8, u8)>,
    grid9x8: Vec<u8>,
    grid17x16: Vec<u8>,
    crop17x16: Option<Vec<u8>>,
}

fn measure(w: usize, h: usize, rgb: &[u8]) -> Option<Metrics> {
    if w < 17 || h < 16 || rgb.len() < w * h * 3 {
        return None;
    }
    let n = w * h;
    let mut luma = Vec::with_capacity(n);
    let (mut sy, mut syy, mut scb, mut scbb, mut scr, mut scrr) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let mut bins = [0_u32; 64];
    for px in rgb[..n * 3].chunks_exact(3) {
        let (r, g, b) = (f64::from(px[0]), f64::from(px[1]), f64::from(px[2]));
        // BT.601
        let y = 0.299 * r + 0.587 * g + 0.114 * b;
        let cb = -0.168_736 * r - 0.331_264 * g + 0.5 * b;
        let cr = 0.5 * r - 0.418_688 * g - 0.081_312 * b;
        luma.push(y.round().clamp(0.0, 255.0) as u8);
        sy += y;
        syy += y * y;
        scb += cb;
        scbb += cb * cb;
        scr += cr;
        scrr += cr * cr;
        bins[usize::from(px[0] >> 6) << 4 | usize::from(px[1] >> 6) << 2 | usize::from(px[2] >> 6)] += 1;
    }
    let nf = n as f64;
    let std = |s: f64, ss: f64| (ss / nf - (s / nf).powi(2)).max(0.0).sqrt();
    let dom_ratio = f64::from(*bins.iter().max().unwrap_or(&0)) / nf;
    let eff_bins = bins.iter().filter(|&&c| f64::from(c) >= nf * 0.01).count();

    let grid9x8 = thumb_hash::grid_cells(w, &luma, (0, 0, w, h), 9, 8);
    let (cell_lo, cell_hi) = grid9x8.iter().fold((u8::MAX, u8::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    let grid17x16 = thumb_hash::grid_cells(w, &luma, (0, 0, w, h), 17, 16);

    // 背景: 外周の輝度を16段階に分けた多数決。
    let mut border_bins = [0_u32; 16];
    let mut border_sum = [0_u64; 16];
    let mut border_n = 0_u32;
    for y in 0..h {
        for x in 0..w {
            if x < BORDER_PX || y < BORDER_PX || x + BORDER_PX >= w || y + BORDER_PX >= h {
                let v = luma[y * w + x];
                border_bins[usize::from(v >> 4)] += 1;
                border_sum[usize::from(v >> 4)] += u64::from(v);
                border_n += 1;
            }
        }
    }
    let (bg_bin, bg_count) = border_bins.iter().enumerate().max_by_key(|(_, c)| **c).map(|(i, c)| (i, *c)).unwrap_or((0, 0));
    let bg_luma = if bg_count > 0 { (border_sum[bg_bin] / u64::from(bg_count)) as u8 } else { 0 };
    let bg_border_ratio = f64::from(bg_count) / f64::from(border_n.max(1));

    // 中身の画素と、それを囲む矩形。
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    let mut content = 0_usize;
    for y in 0..h {
        for x in 0..w {
            if luma[y * w + x].abs_diff(bg_luma) > CONTENT_DIFF {
                content += 1;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    let norm = |v: usize, len: usize| ((v * 255) / (len - 1).max(1)) as u8;
    let (bbox, crop17x16) = if content > 0 {
        let bbox = (norm(x0, w), norm(y0, h), norm(x1, w), norm(y1, h));
        (Some(bbox), Some(thumb_hash::grid_cells(w, &luma, (x0, y0, x1 + 1, y1 + 1), 17, 16)))
    } else {
        (None, None)
    };

    Some(Metrics {
        cell_lo,
        cell_hi,
        luma_mean: sy / nf,
        luma_std: std(sy, syy),
        cb_std: std(scb, scbb),
        cr_std: std(scr, scrr),
        dom_ratio,
        eff_bins,
        bg_luma,
        bg_border_ratio,
        content_ratio: content as f64 / nf,
        bbox,
        grid9x8,
        grid17x16,
        crop17x16,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb_fill(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        (0..w * h).flat_map(|i| f(i % w, i / w)).collect()
    }

    #[test]
    fn black_background_with_a_small_logo_is_found_and_cropped() {
        let (w, h) = (200, 150);
        // 黒地の中央付近に 20×10 の白い矩形。
        let rgb = rgb_fill(w, h, |x, y| if (90..110).contains(&x) && (70..80).contains(&y) { [255, 255, 255] } else { [0, 0, 0] });
        let m = measure(w, h, &rgb).unwrap();
        assert_eq!(m.bg_luma, 0);
        assert!((m.bg_border_ratio - 1.0).abs() < 1e-9);
        assert!((m.content_ratio - 200.0 / 30000.0).abs() < 1e-9);
        let (bx0, by0, bx1, by1) = m.bbox.unwrap();
        assert_eq!((bx0, bx1), (norm_ref(90, w), norm_ref(109, w)));
        assert_eq!((by0, by1), (norm_ref(70, h), norm_ref(79, h)));
        // 切り出した格子は中身だけなので、全セルが白。
        assert!(m.crop17x16.unwrap().iter().all(|&v| v == 255));
        assert!(m.dom_ratio > 0.99);
        assert_eq!(m.eff_bins, 1);
    }

    fn norm_ref(v: usize, len: usize) -> u8 {
        ((v * 255) / (len - 1)) as u8
    }

    #[test]
    fn gray_image_has_no_chroma_and_colour_image_has_some() {
        let (w, h) = (64, 48);
        let gray = measure(w, h, &rgb_fill(w, h, |x, _| [(x * 4) as u8; 3])).unwrap();
        assert!(gray.cb_std < 0.5 && gray.cr_std < 0.5);
        let colour = measure(w, h, &rgb_fill(w, h, |x, _| if x < 32 { [255, 0, 0] } else { [0, 0, 255] })).unwrap();
        assert!(colour.cb_std > 50.0 && colour.cr_std > 50.0);
    }

    #[test]
    fn flat_image_has_no_content() {
        let (w, h) = (64, 48);
        let m = measure(w, h, &rgb_fill(w, h, |_, _| [255, 255, 255])).unwrap();
        assert_eq!(m.bbox, None);
        assert_eq!(m.crop17x16, None);
        assert_eq!(m.luma_std, 0.0);
    }

    #[test]
    fn image_line_has_every_column_of_the_header() {
        let (w, h) = (64, 48);
        let line = image_line(7, w, h, &rgb_fill(w, h, |x, y| [(x * 4) as u8, (y * 5) as u8, 0]), Some(1)).unwrap();
        let img_header = header().lines().find(|l| l.starts_with("#IMG")).unwrap().to_owned();
        assert_eq!(line.split('\t').count(), img_header.split('\t').count());
        assert!(line.starts_with("IMG\t7\t64\t48\t0000000000000001\t"));
        assert!(measure(8, 8, &[0; 192]).is_none());
    }
}

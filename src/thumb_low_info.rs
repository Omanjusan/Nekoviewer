//! 「似ている画像」の低情報画像対策。dHash（`thumb_hash`）の照合で残った組のうち、低情報の画像を含む組だけを確かめ直す。
//!
//! 低情報の画像（白地・黒地に小さなロゴや文字だけ、白紙、黒塗りなど）は、9×8 に縮めるとほぼ一様になる。
//! そのため、セル間のわずかな差（ノイズ）で dHash が決まり、別の絵どうしが近い距離に出る。
//! 判定は輝度だけで行う（色を使うと、グレー化したコピーを取りこぼすため）。
//!
//! - **低情報の判定**: 背景（外周の多数決）と差がある画素の割合が小さい、または 9×8 のセルの明るさの幅が小さい
//! - **確かめ直し**: 中身を囲む矩形を切り出して 17×16 に縮め、信頼マスク付きの dHash（隣り合うセルの差が小さいビットは比べない）を取る
//! - **組の判定**（`pair_allowed`）:
//!   - どちらも通常 → 従来どおり（dHash の距離だけで決める）
//!   - 片方だけが低情報 → 別物
//!   - 両方とも中身が無い（白紙・黒塗りどうし） → 別物
//!   - 両方とも低情報 → 矩形が十分に重なり、切り出しハッシュが十分に一致したときだけ同じ
//!
//! 迷ったら別物にする（誤検出より取りこぼしのほうが害が小さい）。
//! しきい値の根拠は、実データの計測ログ（`thumb_hash_probe`）の分布。

use crate::thumb_hash;

/// 低情報の判定と確かめ直しのしきい値。後から調整できるように一か所にまとめる。
#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// 背景の輝度との差がこれを超える画素を「中身」とみなす。
    pub content_diff: u8,
    /// 中身の画素の割合がこれ未満なら低情報。
    pub content_ratio_max: f64,
    /// 9×8 のセルの明るさの幅がこれ未満なら低情報（ほぼ無地）。
    pub flat_range_max: u8,
    /// 信頼マスク: 隣り合うセルの差が「格子全体の明るさの幅 × これ」以上のビットだけを比べる。
    pub mask_rel: f64,
    /// 信頼マスク: 隣り合うセルの差の下限（幅が小さい画像でも、これ未満の差は比べない）。
    pub mask_min: u8,
    /// 両方で信頼できるビットがこれ未満なら、判定できないので別物。
    pub min_reliable_bits: u32,
    /// 信頼できるビットの一致率(0〜1)がこれ未満なら別物。
    pub min_similarity: f64,
    /// 中身を囲む矩形の重なり（IoU、0〜1）がこれ未満なら別物。
    pub min_bbox_iou: f64,
}

/// 現行のしきい値。
pub const PARAMS: Params = Params {
    content_diff: 32,
    content_ratio_max: 0.20,
    flat_range_max: 20,
    mask_rel: 0.06,
    mask_min: 2,
    min_reliable_bits: 32,
    min_similarity: 0.90,
    min_bbox_iou: 0.70,
};

/// 背景を決めるときに見る外周の幅（画素）。
const BORDER_PX: usize = 2;
/// 切り出しの格子。横は比較用に1つ多い（17×16 → 16×16 = 256 ビット）。
const CROP_W: usize = 17;
const CROP_H: usize = 16;
/// 切り出しハッシュのワード数（256 ビット）。
const WORDS: usize = 4;

/// 低情報の画像の特徴。通常の画像には持たせない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LowInfo {
    /// 中身を囲む矩形 `[x0, y0, x1, y1]`（0〜255 に正規化。x1・y1 は含む端）。中身が無い（白紙・黒塗り）なら None。
    pub bbox: Option<[u8; 4]>,
    /// 切り出しハッシュ（隣り合うセルで左が明るければ1）。中身が無ければ全0。
    pub bits: [u64; WORDS],
    /// 信頼マスク（比べてよいビットが1）。中身が無ければ全0。
    pub mask: [u64; WORDS],
}

/// 保存用のバイト数（旗1 + 矩形4 + ハッシュ32 + マスク32）。
pub const ENCODED_LEN: usize = 1 + 4 + WORDS * 8 * 2;

impl LowInfo {
    pub fn encode(&self) -> [u8; ENCODED_LEN] {
        let mut out = [0_u8; ENCODED_LEN];
        if let Some(b) = self.bbox {
            out[0] = 1;
            out[1..5].copy_from_slice(&b);
        }
        for (i, w) in self.bits.iter().chain(self.mask.iter()).enumerate() {
            out[5 + i * 8..13 + i * 8].copy_from_slice(&w.to_le_bytes());
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != ENCODED_LEN || bytes[0] > 1 {
            return None;
        }
        let bbox = (bytes[0] == 1).then(|| [bytes[1], bytes[2], bytes[3], bytes[4]]);
        let word = |i: usize| u64::from_le_bytes(bytes[5 + i * 8..13 + i * 8].try_into().unwrap_or([0; 8]));
        Some(Self { bbox, bits: std::array::from_fn(word), mask: std::array::from_fn(|i| word(WORDS + i)) })
    }
}

/// 8bitグレー画像（行優先、`width * height` バイト）を判定する。低情報なら Some、通常の画像・小さすぎる画像は None。
pub fn classify_gray(width: usize, height: usize, gray: &[u8], p: &Params) -> Option<LowInfo> {
    if width < CROP_W || height < CROP_H || gray.len() < width * height {
        return None;
    }
    let cells = thumb_hash::grid_cells(width, gray, (0, 0, width, height), 9, 8);
    let (lo, hi) = cells.iter().fold((u8::MAX, u8::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    let bg = background_luma(width, height, gray);

    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    let mut content = 0_usize;
    for y in 0..height {
        for (x, &v) in gray[y * width..(y + 1) * width].iter().enumerate() {
            if v.abs_diff(bg) > p.content_diff {
                content += 1;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    let content_ratio = content as f64 / (width * height) as f64;
    if content_ratio >= p.content_ratio_max && hi - lo >= p.flat_range_max {
        return None;
    }
    if content == 0 {
        return Some(LowInfo { bbox: None, bits: [0; WORDS], mask: [0; WORDS] });
    }
    let norm = |v: usize, len: usize| ((v * 255) / (len - 1).max(1)) as u8;
    let crop = thumb_hash::grid_cells(width, gray, (x0, y0, x1 + 1, y1 + 1), CROP_W, CROP_H);
    let (bits, mask) = masked_hash(&crop, p);
    Some(LowInfo { bbox: Some([norm(x0, width), norm(y0, height), norm(x1, width), norm(y1, height)]), bits, mask })
}

/// サムネ（JPEG などの画像バイト列）から、dHash と低情報の特徴をまとめて求める（デコードは1回）。
/// デコードできない・のっぺりしていれば dHash は None で、そのときは低情報の判定もしない（照合に出ないため）。
pub fn analyze_image_bytes(bytes: &[u8]) -> (Option<u64>, Option<Box<LowInfo>>) {
    let Ok(img) = image::load_from_memory(bytes) else { return (None, None) };
    let gray = img.into_luma8();
    let (w, h) = (gray.width() as usize, gray.height() as usize);
    let Some(hash) = thumb_hash::dhash_from_gray(w, h, gray.as_raw()) else { return (None, None) };
    (Some(hash), classify_gray(w, h, gray.as_raw(), &PARAMS).map(Box::new))
}

/// dHash の照合で残った組を、低情報の観点で通してよいか。`None` は通常の画像。
pub fn pair_allowed(a: Option<&LowInfo>, b: Option<&LowInfo>, p: &Params) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => low_info_pair_matches(a, b, p),
        _ => false,
    }
}

fn low_info_pair_matches(a: &LowInfo, b: &LowInfo, p: &Params) -> bool {
    let (Some(ba), Some(bb)) = (a.bbox, b.bbox) else { return false };
    if bbox_iou(ba, bb) < p.min_bbox_iou {
        return false;
    }
    let (mut reliable, mut differ) = (0_u32, 0_u32);
    for i in 0..WORDS {
        let m = a.mask[i] & b.mask[i];
        reliable += m.count_ones();
        differ += ((a.bits[i] ^ b.bits[i]) & m).count_ones();
    }
    reliable >= p.min_reliable_bits && f64::from(reliable - differ) / f64::from(reliable) >= p.min_similarity
}

/// 17×16 の格子から、信頼マスク付きのハッシュ（256 ビット）を作る。
fn masked_hash(cells: &[u8], p: &Params) -> ([u64; WORDS], [u64; WORDS]) {
    let (lo, hi) = cells.iter().fold((u8::MAX, u8::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    let margin = (f64::from(hi - lo) * p.mask_rel).max(f64::from(p.mask_min));
    let (mut bits, mut mask) = ([0_u64; WORDS], [0_u64; WORDS]);
    for y in 0..CROP_H {
        for x in 0..CROP_W - 1 {
            let (l, r) = (cells[y * CROP_W + x], cells[y * CROP_W + x + 1]);
            let i = y * (CROP_W - 1) + x;
            if l > r {
                bits[i / 64] |= 1 << (i % 64);
            }
            if f64::from(l.abs_diff(r)) >= margin {
                mask[i / 64] |= 1 << (i % 64);
            }
        }
    }
    (bits, mask)
}

/// 外周の輝度を16段階に分けた多数決で、背景の輝度を決める（多数派の段の平均）。
fn background_luma(width: usize, height: usize, gray: &[u8]) -> u8 {
    let (mut count, mut sum) = ([0_u32; 16], [0_u64; 16]);
    for y in 0..height {
        for x in 0..width {
            if x < BORDER_PX || y < BORDER_PX || x + BORDER_PX >= width || y + BORDER_PX >= height {
                let v = gray[y * width + x];
                count[usize::from(v >> 4)] += 1;
                sum[usize::from(v >> 4)] += u64::from(v);
            }
        }
    }
    let (bin, n) = count.iter().enumerate().max_by_key(|(_, c)| **c).map(|(i, c)| (i, *c)).unwrap_or((0, 0));
    if n == 0 { 0 } else { (sum[bin] / u64::from(n)) as u8 }
}

/// 2つの矩形（含む端）の IoU。
fn bbox_iou(a: [u8; 4], b: [u8; 4]) -> f64 {
    let area = |r: [u8; 4]| f64::from(u32::from(r[2] - r[0]) + 1) * f64::from(u32::from(r[3] - r[1]) + 1);
    let ix = (i32::from(a[2].min(b[2])) - i32::from(a[0].max(b[0])) + 1).max(0);
    let iy = (i32::from(a[3].min(b[3])) - i32::from(a[1].max(b[1])) + 1).max(0);
    let inter = f64::from(ix * iy);
    inter / (area(a) + area(b) - inter)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 205;
    const H: usize = 290;

    fn fill(w: usize, h: usize, f: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        (0..w * h).map(|i| f(i % w, i / w)).collect()
    }

    /// 背景 `bg` の上に、`(cx, cy)` を中心とする `rw × rh` の矩形を置き、中を `pattern` で塗る。
    fn logo(bg: u8, cx: usize, cy: usize, rw: usize, rh: usize, pattern: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        fill(W, H, |x, y| {
            let (x0, y0) = (cx - rw / 2, cy - rh / 2);
            if (x0..x0 + rw).contains(&x) && (y0..y0 + rh).contains(&y) { pattern(x - x0, y - y0) } else { bg }
        })
    }

    fn ring(x: usize, y: usize) -> u8 {
        let (dx, dy) = (x as i32 - 25, y as i32 - 25);
        let r2 = dx * dx + dy * dy;
        if (200..600).contains(&r2) { 230 } else { 20 }
    }

    fn bars(x: usize, _y: usize) -> u8 {
        if (x / 6) % 2 == 0 { 220 } else { 30 }
    }

    fn jpeg_roundtrip(gray: &[u8], w: usize, h: usize, quality: u8, nw: usize, nh: usize) -> (usize, usize, Vec<u8>) {
        let img = image::GrayImage::from_raw(w as u32, h as u32, gray.to_vec()).unwrap();
        let small = image::imageops::resize(&img, nw as u32, nh as u32, image::imageops::FilterType::Triangle);
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
            .encode(small.as_raw(), nw as u32, nh as u32, image::ExtendedColorType::L8)
            .unwrap();
        let back = image::load_from_memory(&out).unwrap().into_luma8();
        (nw, nh, back.into_raw())
    }

    /// 通常の画像（16×16 のブロックごとにランダムな明るさ）。
    fn busy(seed: u64) -> Vec<u8> {
        let mut s = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
        let levels: Vec<u8> = (0..256)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                (s % 256) as u8
            })
            .collect();
        fill(W, H, |x, y| levels[(y / 16 % 16) * 16 + x / 16 % 16])
    }

    #[test]
    fn busy_image_is_normal() {
        assert_eq!(classify_gray(W, H, &busy(1), &PARAMS), None);
    }

    #[test]
    fn small_logo_on_black_or_white_is_low_info_with_a_box() {
        for bg in [0, 255] {
            let li = classify_gray(W, H, &logo(bg, 100, 140, 50, 50, ring), &PARAMS).expect("low info");
            let b = li.bbox.expect("has content");
            assert!(b[0] > 90 && b[2] < 170 && b[1] > 90 && b[3] < 160, "bbox {b:?}");
            assert!(li.mask.iter().map(|m| m.count_ones()).sum::<u32>() >= PARAMS.min_reliable_bits);
        }
    }

    #[test]
    fn blank_and_black_pages_have_no_content() {
        // うっすら濃淡がある白紙と、ほぼ黒塗り。
        for page in [fill(W, H, |x, y| 245 + ((x + y) % 7) as u8), fill(W, H, |x, _| (x % 5) as u8)] {
            let li = classify_gray(W, H, &page, &PARAMS).expect("low info");
            assert_eq!(li.bbox, None);
        }
    }

    #[test]
    fn pair_rules() {
        let normal: Option<&LowInfo> = None;
        let logo_a = classify_gray(W, H, &logo(0, 100, 140, 50, 50, ring), &PARAMS).unwrap();
        let blank = classify_gray(W, H, &fill(W, H, |_, _| 250), &PARAMS).unwrap();
        let black = classify_gray(W, H, &fill(W, H, |_, _| 3), &PARAMS).unwrap();
        assert!(pair_allowed(normal, normal, &PARAMS), "normal pairs are left to dHash");
        assert!(!pair_allowed(Some(&logo_a), normal, &PARAMS), "low info vs normal");
        assert!(!pair_allowed(normal, Some(&logo_a), &PARAMS), "normal vs low info");
        assert!(!pair_allowed(Some(&blank), Some(&blank), &PARAMS), "blank pages never match");
        assert!(!pair_allowed(Some(&black), Some(&blank), &PARAMS), "black vs blank");
        assert!(pair_allowed(Some(&logo_a), Some(&logo_a), &PARAMS), "same logo");
    }

    #[test]
    fn same_logo_survives_recompression_and_resize() {
        let base = logo(0, 100, 140, 50, 50, ring);
        let a = classify_gray(W, H, &base, &PARAMS).unwrap();
        let (w, h, small) = jpeg_roundtrip(&base, W, H, 60, 160, 226);
        let b = classify_gray(w, h, &small, &PARAMS).unwrap();
        assert!(pair_allowed(Some(&a), Some(&b), &PARAMS), "a {a:?}\nb {b:?}");
    }

    #[test]
    fn different_logos_at_the_same_place_do_not_match() {
        let a = classify_gray(W, H, &logo(0, 100, 140, 50, 50, ring), &PARAMS).unwrap();
        let b = classify_gray(W, H, &logo(0, 100, 140, 50, 50, bars), &PARAMS).unwrap();
        assert!(!pair_allowed(Some(&a), Some(&b), &PARAMS));
    }

    #[test]
    fn same_logo_at_a_different_place_does_not_match() {
        let a = classify_gray(W, H, &logo(0, 60, 60, 50, 50, ring), &PARAMS).unwrap();
        let b = classify_gray(W, H, &logo(0, 140, 220, 50, 50, ring), &PARAMS).unwrap();
        assert!(!pair_allowed(Some(&a), Some(&b), &PARAMS));
    }

    #[test]
    fn encode_round_trips_and_rejects_bad_bytes() {
        let li = classify_gray(W, H, &logo(255, 100, 140, 50, 50, ring), &PARAMS).unwrap();
        assert_eq!(LowInfo::decode(&li.encode()), Some(li));
        let blank = classify_gray(W, H, &fill(W, H, |_, _| 250), &PARAMS).unwrap();
        assert_eq!(LowInfo::decode(&blank.encode()), Some(blank));
        assert_eq!(LowInfo::decode(&[0; 3]), None);
        let mut bad = li.encode();
        bad[0] = 7;
        assert_eq!(LowInfo::decode(&bad), None);
    }

    /// 実データの計測ログから取った、切り出し 17×16 の格子と矩形（ファイルIDのみ・画像そのものは含まない）。
    fn from_log(bbox: [u8; 4], hex: &str) -> LowInfo {
        let cells: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        assert_eq!(cells.len(), CROP_W * CROP_H);
        let (bits, mask) = masked_hash(&cells, &PARAMS);
        LowInfo { bbox: Some(bbox), bits, mask }
    }

    /// 暗い地に左上の絵と右下の小さな文字。2つは同じ絵（本物の重複、旧 dHash 距離4）。
    const LOG_18369: &str = "232540543969252d292725262525242423255ab188998734264534352c2626252425302861c35c264196435338302627272625b544b5443f64a740484429272626252525b3cb994248ab5a6b993e252528252424256d68575e8791af866639453f262525252526282e42a9ab4e35804e372b252524252424334a41525e544f86492b2626252523242425242739454f2c3a2d25252424242425242525242425282b25252425242424242523242525252525242624232425252425262424242424252424242425252525252425232424242424242425252526262626262623232323242424242626262727272525252325242424242424252526262844322f3c25252525242625242625262645aa7f9191";
    const LOG_29885: &str = "1e1f3c4f35621f2824201f20201f1f1e1e2257ad82957d2d213e2d3027212120202029235fbe55203c923e4d332b2121212120a741b13f3a61a139423d23212121202020afc7913b43aa51639337202023201f1f1f6c5c4f59808da9815f323f3a21202020202222293ca3a0472e7a4433262120201f1f1f2f453c4c584f4b7c42262121201f1e1f1f202021363e4926352720201f1f1f1f201f20201f1f20242720201f201f1f1f1f201e1f202020202020201f1f1f1f201f20211f1f1f1f1f1f1f1f1f1f20202020201f201e1f1f1f1f1f1f1f2020202121212120211f1e1f1e1f1f1f1f202121212121201f201f201f1f1f1f1f1f20202120233b2c283620201f2020211f1f2020212142a67a8a8e";
    /// 黒地。片方は中央に丸いロゴ、もう片方は縦長の絵。別物なのに旧 dHash で距離6（類似度90.6%）だった誤検出。
    const LOG_20720: &str = "01020000000003012301010000000002012408030f19266240523f5723150e0406204e2c2c5036527c6c2c738651304f2f30412630272a2c2f533d3739623e2a2b1e1d222c312829332f2e37313234322e2c2120273b323a2f33392b352a2f2d3a372d363234313e4a41424c3f4537393b4e4939493d2b2c49484a4747483c2c3d4a484d3d503324194f4e4443463b3a26393e48543d4c3516373a39373a343a261f273138373638312d3a5f5b525d495d4b404442554f4a4d39323d4f4f55545255584d4256524d40343439233334343434343433333334343334332131475664415553655651504f4a4237322e3e42404457445e84457d5a435a4643423416070105090e1f313a36280d0a05010314";
    const LOG_35650: &str = "00000000000000000000165471647a6803000000000000000000001e707a7b6c29010000000000000000000001022383745a3a0000000000000000000036897766884e02000000261d0000000000345d677d581f000d1517706a05010247351b0fbeddd2c92646b0807c8210023c7a715a0551758362032c8f54809e2d03749094841a6b474f4b0158b66c588c0f022258613b5bba82a8924f53a0607b99310325571d1573dde0ced85f356c4165940601224f4a35434e3b681e032c7533929620023d515852234d58481a00539e34100d00011f576639030754452f17608d6a00000000035658170200011b1d076e9b5800000000003643000000000000000279080000000000000000000000000000";

    #[test]
    fn real_duplicate_from_the_log_still_matches() {
        let a = from_log([0, 0, 233, 243], LOG_18369);
        let b = from_log([0, 0, 233, 242], LOG_29885);
        assert!(pair_allowed(Some(&a), Some(&b), &PARAMS));
    }

    #[test]
    fn real_false_positive_from_the_log_is_rejected() {
        let a = from_log([78, 76, 178, 174], LOG_20720);
        let b = from_log([82, 31, 178, 190], LOG_35650);
        assert!(!pair_allowed(Some(&a), Some(&b), &PARAMS));
        // 矩形の条件を外しても、切り出しハッシュだけで別物と判定できること。
        let loose = Params { min_bbox_iou: 0.0, ..PARAMS };
        assert!(!pair_allowed(Some(&a), Some(&b), &loose));
    }
}

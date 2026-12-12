//! 細工された画像（1KBなのに3万×3万と名乗るJPEGなど）の展開で、メモリを使い切らないための関門。
//!
//! 固定の画素数で切ると、正常な巨大画像（地図・高解像度スキャン）まで開けなくなるので、2段で判断する。
//! 1. 構造: 名乗っている寸法に対して、データ量が形式の仕様上ありえないほど少なければ、偽装として弾く
//! 2. メモリ: 構造が正しくても極端に縮む画像（単色の巨大PNGなど）は作れるので、展開に必要な量を今の空きメモリと比べる
//!
//! 展開に `FREE_PASS_BYTES` も使わない画像（ほとんど全部）は、2の判断を受けない（待ちも失敗もしない）。

use std::sync::{Condvar, Mutex};

/// 展開に使う量がここまでなら、空きメモリを見ずに通す。
const FREE_PASS_BYTES: u64 = 256 * 1024 * 1024;

// ---------------------------------------------------------------------------
// 1. 構造
// ---------------------------------------------------------------------------

/// JPEGの判定の余裕。途中で切れたファイルを今までどおり開けるよう、仕様上の最低量のこの分の1までは許す。
const JPEG_MARGIN: u64 = 4;
/// Deflate の最大の圧縮率。
const DEFLATE_MAX_RATIO: u64 = 1032;
/// TIFFの判定に使う倍率。対応する圧縮で最大の LZW（4096バイトが12ビット）に、1ビット画素を8ビットへ広げる分を掛けたもの。
const TIFF_MAX_RATIO: u64 = 4096 * 8;

/// データ量が、名乗っている寸法に見合うか。判断できない形式・壊れたヘッダは true（後段とデコーダに任せる）。
/// `decoded_bytes` はデコード後のサイズ（ヘッダから計算したもの）。
fn size_is_plausible(buf: &[u8], format: image::ImageFormat, decoded_bytes: u64) -> bool {
    use image::ImageFormat as F;
    let len = buf.len() as u64;
    match format {
        F::Jpeg => jpeg_first_component_blocks(buf).is_none_or(|blocks| len.saturating_mul(8 * JPEG_MARGIN) >= blocks),
        F::Png => png_raw_bytes(buf).is_none_or(|raw| len.saturating_mul(DEFLATE_MAX_RATIO) >= raw),
        F::Bmp => bmp_uncompressed_bytes(buf).is_none_or(|raw| len >= raw),
        F::Tiff => len.saturating_mul(TIFF_MAX_RATIO) >= decoded_bytes,
        _ => true,
    }
}

/// JPEGの1つ目の成分（輝度）の、8×8のブロックの数。どのブロックも最低1ビットは要る（ハフマン符号の最短が1ビット。
/// プログレッシブでも、直流成分の最初のスキャンは全ブロックを1つずつ持つ）。
/// 対応するのは SOF0〜2。ほか・読めないヘッダは None。
fn jpeg_first_component_blocks(buf: &[u8]) -> Option<u64> {
    let mut pos = 2usize;
    loop {
        // マーカーの前の詰め物（0xFF の連続）を飛ばす。
        while *buf.get(pos)? != 0xFF {
            pos += 1;
        }
        while *buf.get(pos)? == 0xFF {
            pos += 1;
        }
        let marker = buf[pos];
        pos += 1;
        match marker {
            // 長さを持たないマーカー。
            0x00 | 0x01 | 0xD0..=0xD8 => continue,
            // 画像データが始まった・終わった（SOFが無い）。
            0xD9 | 0xDA => return None,
            _ => {}
        }
        let len = u16::from_be_bytes([*buf.get(pos)?, *buf.get(pos + 1)?]) as usize;
        if !(0xC0..=0xC2).contains(&marker) {
            pos += len.max(2);
            continue;
        }
        let seg = buf.get(pos + 2..pos + len)?;
        let h = u16::from_be_bytes([*seg.get(1)?, *seg.get(2)?]) as u64;
        let w = u16::from_be_bytes([*seg.get(3)?, *seg.get(4)?]) as u64;
        let comps = seg.get(6..6 + 3 * *seg.get(5)? as usize)?;
        let sampling: Vec<(u64, u64)> = comps.chunks_exact(3).map(|c| ((c[1] >> 4) as u64, (c[1] & 15) as u64)).collect();
        let (hmax, vmax) = (sampling.iter().map(|s| s.0).max()?, sampling.iter().map(|s| s.1).max()?);
        let (h0, v0) = sampling[0];
        if h0 == 0 || v0 == 0 {
            return None;
        }
        return Some((w * h0).div_ceil(8 * hmax) * (h * v0).div_ceil(8 * vmax));
    }
}

/// PNGの、圧縮前（Deflate を展開した直後）のデータ量。
fn png_raw_bytes(buf: &[u8]) -> Option<u64> {
    if buf.get(12..16)? != b"IHDR" {
        return None;
    }
    let (w, h) = png_dimensions(buf)?;
    let channels = match *buf.get(25)? {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return None,
    };
    let row = (w as u64 * channels * *buf.get(24)? as u64).div_ceil(8) + 1;
    Some(row.saturating_mul(h as u64))
}

fn png_dimensions(buf: &[u8]) -> Option<(u32, u32)> {
    Some((u32::from_be_bytes(buf.get(16..20)?.try_into().ok()?), u32::from_be_bytes(buf.get(20..24)?.try_into().ok()?)))
}

/// 無圧縮のBMPの画素データ量。圧縮（RLEなど）・古い形式は None。
fn bmp_uncompressed_bytes(buf: &[u8]) -> Option<u64> {
    let u32_at = |p: usize| Some(u32::from_le_bytes(buf.get(p..p + 4)?.try_into().ok()?));
    if u32_at(14)? < 40 || !matches!(u32_at(30)?, 0 | 3) {
        return None;
    }
    let (w, h) = (u32_at(18)? as i32, u32_at(22)? as i32);
    let bits = u16::from_le_bytes(buf.get(28..30)?.try_into().ok()?) as u64;
    let row = (w.unsigned_abs() as u64 * bits).div_ceil(32) * 4;
    Some(row.saturating_mul(h.unsigned_abs() as u64))
}

// ---------------------------------------------------------------------------
// 2. メモリ
// ---------------------------------------------------------------------------

/// 大きい画像を展開している間の、使う予定の量の合計。
struct Gate {
    in_flight: Mutex<u64>,
    released: Condvar,
}

static GATE: Gate = Gate::new();

/// 展開の許可。持っている間、使う予定の量が合計に入る。展開が終わったら捨てる。
pub(crate) struct Permit<'a> {
    gate: &'a Gate,
    bytes: u64,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        if self.bytes > 0 {
            *self.gate.in_flight.lock().unwrap_or_else(|e| e.into_inner()) -= self.bytes;
            self.gate.released.notify_all();
        }
    }
}

impl Gate {
    const fn new() -> Self {
        Self { in_flight: Mutex::new(0), released: Condvar::new() }
    }

    /// `need` バイトを使う展開を始めてよいか。単独でも空きメモリの半分を超えるなら None。
    /// ほかの大きい展開と重なるせいで超えるだけなら、それが終わるのを待つ。`available` は今の空きメモリ（不明なら None）。
    fn acquire(&self, need: u64, available: impl Fn() -> Option<u64>) -> Option<Permit<'_>> {
        if need <= FREE_PASS_BYTES {
            return Some(Permit { gate: self, bytes: 0 });
        }
        let mut in_flight = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if fits(in_flight.saturating_add(need), available()) {
                *in_flight += need;
                return Some(Permit { gate: self, bytes: need });
            }
            if *in_flight == 0 {
                return None;
            }
            in_flight = self.released.wait(in_flight).unwrap_or_else(|e| e.into_inner());
        }
    }
}

fn fits(need: u64, available: Option<u64>) -> bool {
    // 空きが分からない環境では、判断せずに通す。
    need <= FREE_PASS_BYTES || available.is_none_or(|a| need <= a / 2)
}

/// 今の空きメモリ（キャッシュなど、すぐ空けられるぶんを含む）。取得できなければ None。
fn available_memory() -> Option<u64> {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    Some(sys.available_memory()).filter(|&a| a > 0)
}

fn admit(need: u64, kind: &str, w: u32, h: u32) -> Option<Permit<'static>> {
    let permit = GATE.acquire(need, available_memory);
    if permit.is_none() {
        crate::log_common!("[decode] 画像が大きすぎるので開かない: {kind} {w}x{h} 必要={}MB（空きメモリの半分を超える）", need >> 20);
    }
    permit
}

// ---------------------------------------------------------------------------
// 入口
// ---------------------------------------------------------------------------

fn pixels(w: u32, h: u32) -> u64 {
    w as u64 * h as u64
}

/// image crate で展開する画像（JPEG・PNG・GIF・BMP・TIFF など）。`decoded_bytes` はデコード後のサイズ。
pub(crate) fn admit_native(buf: &[u8], format: Option<image::ImageFormat>, (w, h): (u32, u32), decoded_bytes: u64) -> Option<Permit<'static>> {
    if let Some(f) = format
        && !size_is_plausible(buf, f, decoded_bytes)
    {
        crate::log_common!("[decode] 寸法を偽った画像なので開かない: {f:?} {w}x{h} データ={}バイト", buf.len());
        return None;
    }
    // 画素そのものと、向きの補正での写し（またはプログレッシブJPEGの係数）で2倍。実測でも最大で約2倍。
    admit(decoded_bytes.saturating_mul(2), "静止画", w, h)
}

/// 静止画のWebP。寸法が読めなければ、デコーダに任せる（デコーダも同じヘッダを読むので失敗する）。
pub(crate) fn admit_webp(buf: &[u8]) -> Option<Permit<'static>> {
    let (w, h) = webp_dimensions(buf).unwrap_or((0, 0));
    admit(pixels(w, h).saturating_mul(WEBP_BYTES_PER_PIXEL), "WebP", w, h)
}

/// AVIF。寸法は、コンテナを解析した後（画素を展開する前）のもの。
pub(crate) fn admit_avif(w: u32, h: u32) -> Option<Permit<'static>> {
    admit(pixels(w, h).saturating_mul(AVIF_BYTES_PER_PIXEL), "AVIF", w, h)
}

/// WebP: デコーダの出力と写しで、RGBA 2枚分（RGBの実測は1画素あたり約6バイト）。
const WEBP_BYTES_PER_PIXEL: u64 = 8;
/// AVIF: YUV（10bitで最大6バイト）と、RGBA 2枚分。
const AVIF_BYTES_PER_PIXEL: u64 = 14;
/// アニメ: 合成用の下地・1つ前・出力で、RGBA 3枚分。
const ANIM_BYTES_PER_PIXEL: u64 = 12;

/// アニメーションのデコーダを作ってよいか（AVIFは `admit_avif` を使う）。デコーダは再生中ずっと生きるので、許可は持ち続けない。
pub(crate) fn anim_is_affordable(buf: &[u8], format: crate::anim::AnimFormat) -> bool {
    use crate::anim::AnimFormat as A;
    let dims = match format {
        A::Gif => (|| Some((u16::from_le_bytes(buf.get(6..8)?.try_into().ok()?) as u32, u16::from_le_bytes(buf.get(8..10)?.try_into().ok()?) as u32)))(),
        A::Apng => {
            if !size_is_plausible(buf, image::ImageFormat::Png, 0) {
                return false;
            }
            png_dimensions(buf)
        }
        A::Webp => webp_dimensions(buf),
        A::Avif => None,
    };
    let Some((w, h)) = dims else { return true };
    admit(pixels(w, h).saturating_mul(ANIM_BYTES_PER_PIXEL), "アニメ", w, h).is_some()
}

fn webp_dimensions(buf: &[u8]) -> Option<(u32, u32)> {
    let (mut w, mut h) = (0, 0);
    // SAFETY: 渡すのは有効なスライスの先頭と長さで、書き込み先はこの関数の変数。
    let ok = unsafe { libwebp_sys::WebPGetInfo(buf.as_ptr(), buf.len(), &mut w, &mut h) };
    (ok != 0).then_some((w as u32, h as u32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn encode(img: &image::DynamicImage, format: image::ImageFormat) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    fn rgb(w: u32, h: u32) -> image::DynamicImage {
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(w, h, image::Rgb([255; 3])))
    }

    fn decodes(buf: &[u8]) -> bool {
        crate::fs::archive::decode_image_bytes(buf, true).is_some()
    }

    /// 小さいJPEGのヘッダの寸法だけを書き換える。
    fn forged_jpeg(side: u16) -> Vec<u8> {
        let mut buf = encode(&rgb(64, 64), image::ImageFormat::Jpeg);
        let sof = buf.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
        buf[sof + 5..sof + 7].copy_from_slice(&side.to_be_bytes());
        buf[sof + 7..sof + 9].copy_from_slice(&side.to_be_bytes());
        buf
    }

    #[test]
    fn forged_dimensions_are_rejected() {
        let jpeg = forged_jpeg(30_000);
        assert_eq!(jpeg_first_component_blocks(&jpeg), Some(3750 * 3750));
        assert!(!decodes(&jpeg));

        let mut png = encode(&rgb(64, 64), image::ImageFormat::Png);
        png[16..24].copy_from_slice(&[0, 0, 0xEA, 0x60, 0, 0, 0xEA, 0x60]); // 60000×60000
        assert_eq!(png_raw_bytes(&png), Some((60_000 * 3 + 1) * 60_000));
        assert!(!size_is_plausible(&png, image::ImageFormat::Png, 0));
        assert!(!anim_is_affordable(&png, crate::anim::AnimFormat::Apng));

        let mut bmp = encode(&rgb(64, 64), image::ImageFormat::Bmp);
        bmp[18..22].copy_from_slice(&30_000u32.to_le_bytes());
        bmp[22..26].copy_from_slice(&30_000u32.to_le_bytes());
        assert!(!size_is_plausible(&bmp, image::ImageFormat::Bmp, 0));
        assert!(!decodes(&bmp));

        let tiff = encode(&rgb(64, 64), image::ImageFormat::Tiff);
        assert!(!size_is_plausible(&tiff, image::ImageFormat::Tiff, 30_000 * 30_000 * 3));
    }

    /// 単色の大きい画像は極端に縮むが、正しい画像なので通す。
    #[test]
    fn blank_images_are_accepted() {
        use image::ImageFormat as F;
        for format in [F::Jpeg, F::Png, F::Bmp, F::Tiff, F::Gif] {
            let buf = encode(&rgb(3000, 2000), format);
            assert!(decodes(&buf), "{format:?} {}バイト", buf.len());
        }
        let gray = image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(4000, 4000, image::Luma([0])));
        for format in [F::Jpeg, F::Png] {
            assert!(decodes(&encode(&gray, format)), "{format:?}");
        }
    }

    /// 途中で切れたJPEGは、読めたところまで今までどおり表示する。
    #[test]
    fn truncated_jpeg_still_opens() {
        let buf = encode(&image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(800, 600, |x, y| image::Rgb([(x * 7) as u8, (y * 5) as u8, (x ^ y) as u8]))), image::ImageFormat::Jpeg);
        assert!(decodes(&buf[..buf.len() / 10]));
    }

    #[test]
    fn broken_headers_do_not_panic() {
        let good = [encode(&rgb(64, 64), image::ImageFormat::Jpeg), encode(&rgb(64, 64), image::ImageFormat::Png), encode(&rgb(64, 64), image::ImageFormat::Bmp)];
        for buf in &good {
            for n in 0..buf.len().min(700) {
                jpeg_first_component_blocks(&buf[..n]);
                png_raw_bytes(&buf[..n]);
                bmp_uncompressed_bytes(&buf[..n]);
                webp_dimensions(&buf[..n]);
            }
        }
        jpeg_first_component_blocks(&[0xFF; 100]);
    }

    const GB: u64 = 1 << 30;

    #[test]
    fn memory_gate_compares_with_half_of_the_free_memory() {
        let gate = Gate::new();
        assert!(gate.acquire(2 * GB, || Some(4 * GB)).is_some());
        assert!(gate.acquire(2 * GB + 1, || Some(4 * GB)).is_none());
        assert!(gate.acquire(FREE_PASS_BYTES, || Some(1)).is_some(), "小さいものは空きを見ない");
        assert!(gate.acquire(100 * GB, || None).is_some(), "空きが分からなければ通す");
        assert_eq!(*gate.in_flight.lock().unwrap(), 0, "許可を捨てたら合計に残らない");
    }

    #[test]
    fn memory_gate_waits_for_other_large_images_instead_of_failing() {
        let gate = Gate::new();
        let first_done = AtomicBool::new(false);
        let first = gate.acquire(2 * GB, || Some(4 * GB)).unwrap();
        std::thread::scope(|s| {
            let second = s.spawn(|| {
                let permit = gate.acquire(2 * GB, || Some(4 * GB));
                (permit.is_some(), first_done.load(Ordering::SeqCst))
            });
            // 小さいものは、大きいものの終わりを待たない。
            assert!(gate.acquire(FREE_PASS_BYTES, || Some(4 * GB)).is_some());
            std::thread::sleep(std::time::Duration::from_millis(100));
            first_done.store(true, Ordering::SeqCst);
            drop(first);
            assert_eq!(second.join().unwrap(), (true, true), "1つ目が終わってから許可される");
        });
    }
}

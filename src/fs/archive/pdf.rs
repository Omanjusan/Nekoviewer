//! 単体PDFを「ページ列を持つ仮想アーカイブ」として扱うためのファイルモデル。
//!
//! - 1ページ＝1エントリ。`entry_name` はページ番号（0始まりの10進）、`display_name` は桁をそろえた `P001` 形式
//!   （名前順に並べ替えてもページ順のまま）
//! - ファイルは丸ごと読み込んで保持する（PDFは末尾の xref から辿るため、部分読みでは開けない）。保持は zip と同じ
//!   `FileCacheEntry::Raw(Arc<[u8]>)` で、メモリ予算もファイルサイズで数える。hayro へはコピーせずに渡す
//! - パスワードが必要な暗号化PDFは非対応（一覧は空になり、開く側が専用のトーストを出す）。オーナーパスワードだけの
//!   暗号化（閲覧にパスワード不要）は、hayro が空パスワードで復号できるので普通に開ける
//! - ZIP/CBZ 内のPDFは対象外（画像拡張子に含めないので、アーカイブ内では列挙されない）

use std::path::Path;
use std::sync::Arc;

use hayro::hayro_syntax::limits::{self, Limits};
use hayro::hayro_syntax::{LoadPdfError, Pdf, PdfData};

use super::progress::{ArchiveOpenProgress, ProgressCallback};
use super::{ArchiveMemoryCheck, ArchiveMemoryEstimate, ImageEntry};

/// 見積もり用の描画倍率（PDFの1pt＝1/72インチに対する倍率。2.0＝144dpi相当）。実際の描画は表示サイズ基準で
/// 決まるので、ここは「一般的な画面に全体表示したときの大きさ」の目安。A4で約1190×1684px。
const ESTIMATE_SCALE: f32 = 2.0;

/// PDFのバイト列を hayro に渡すための薄い包み。`PdfData` は `Arc<T>`（T は Sized）からしか作れないので、
/// FileCache と共有している `Arc<[u8]>` をこの型に包んでコピーなしで渡す。
pub(crate) struct SharedBytes(Arc<[u8]>);

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// PDFを開けなかった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfOpenError {
    /// パスワードが必要な暗号化PDF（または非対応の暗号方式）。パスワード入力UIは持たないので非対応。
    Encrypted,
    /// 壊れている・PDFとして解析できない。
    Invalid,
}

/// 共有バイト列からPDFを開く。
pub(crate) fn open_pdf(bytes: Arc<[u8]>) -> Result<Pdf, PdfOpenError> {
    open_shared(Arc::new(SharedBytes(bytes)))
}

/// `read_shared` で読んだバイト列からPDFを開く。開いた文書が `SharedBytes` を保持する。
pub(crate) fn open_shared(bytes: Arc<SharedBytes>) -> Result<Pdf, PdfOpenError> {
    let data: PdfData = bytes.clone().into();
    // 上限（`Limits`）を超えたPDFは、一部のオブジェクトが欠けたまま開けてしまうことがあるので、開けなかった扱いにする。
    skip_known_over_limit(&bytes.0, OPEN_SLOT, || limits::scoped(Limits::default(), || guard_open(|| Pdf::new(data))))
        .unwrap_or(Err(PdfOpenError::Invalid))
}

// ---------------------------------------------------------------------------
// 上限を超えたPDFの記憶: 同じ危険なPDFに、毎回上限いっぱいの時間とメモリを使わない
// ---------------------------------------------------------------------------

/// `skip_known_over_limit` で、ページではなく「開く処理」を表す番号。
const OPEN_SLOT: usize = usize::MAX;

/// 中身の見分け用の値。長さと、等間隔の5か所（先頭と末尾を含む）の4KBから作る。
/// パスではなく中身で見分けるので、書き換えられたPDFは自動で再挑戦になる。
fn content_key(bytes: &[u8]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    const WINDOW: usize = 4096;
    let mut h = DefaultHasher::new();
    bytes.len().hash(&mut h);
    let last = bytes.len().saturating_sub(WINDOW);
    for i in 0..5 {
        let start = last / 4 * i + if i == 4 { last % 4 } else { 0 };
        bytes[start..(start + WINDOW).min(bytes.len())].hash(&mut h);
    }
    h.finish()
}

/// `f`（結果と「上限を超えたか」を返す）を実行する。上限を超えたら None を返し、アプリの起動中は覚えておいて、
/// 同じ中身の同じ `slot`（ページ番号か `OPEN_SLOT`）を次からは実行せずに None を返す。
/// 覚えるのは上限を超えたものだけ。ほかの失敗は、今までどおり呼び出し側の都合で再試行できる。
fn skip_known_over_limit<T>(bytes: &[u8], slot: usize, f: impl FnOnce() -> (T, bool)) -> Option<T> {
    use std::collections::BTreeSet;
    use std::sync::Mutex;
    static KNOWN: Mutex<BTreeSet<(u64, usize)>> = Mutex::new(BTreeSet::new());
    // ふつうは1件も無いので、そのときは中身の計算もしない。
    let any = !KNOWN.lock().unwrap().is_empty();
    if any && KNOWN.lock().unwrap().contains(&(content_key(bytes), slot)) {
        return None;
    }
    let (value, exceeded) = f();
    if exceeded {
        crate::log_perf!("[perf/open] PDF 展開サイズ・画像の画素数・時間のどれかの上限を超えた（失敗扱い。起動中は再試行しない）");
        KNOWN.lock().unwrap().insert((content_key(bytes), slot));
        return None;
    }
    Some(value)
}

/// PDFの解析を実行し、失敗理由に直す。解析中のパニックは、壊れたPDF（`Invalid`）として扱う。
///
/// `Pdf::new` は xref とページ一覧まで全部作るので、開いた後の `pages()` は参照を返すだけになる。
/// パニックで壊れうるのは作りかけの文書だけで、それは捨てるので `AssertUnwindSafe` で包んでよい。
/// メモリ確保の失敗はパニックではなくプロセスの異常終了なので、ここでは防げない（そちらは `Limits` で防ぐ）。
fn guard_open<T>(parse: impl FnOnce() -> Result<T, LoadPdfError>) -> Result<T, PdfOpenError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(parse)) {
        Ok(Ok(pdf)) => Ok(pdf),
        Ok(Err(LoadPdfError::Decryption(_))) => Err(PdfOpenError::Encrypted),
        Ok(Err(LoadPdfError::Invalid)) => Err(PdfOpenError::Invalid),
        Err(_) => {
            crate::log_perf!("[perf/open] PDF 解析でパニック（壊れたPDFとして扱う）");
            Err(PdfOpenError::Invalid)
        }
    }
}

/// ファイルを読んでPDFを開く。読めない場合も `Invalid`。
fn open_pdf_path(path: &Path) -> Result<(Arc<[u8]>, Pdf), PdfOpenError> {
    let bytes = read_shared(path).ok_or(PdfOpenError::Invalid)?;
    let pdf = open_shared(bytes.clone())?;
    Ok((bytes.0.clone(), pdf))
}

/// 開けなかったPDFの理由を調べ直す（一覧が空だったときのトースト用。失敗時だけ呼ぶので読み直しは許容）。
/// ファイルの読み込みと解析をするので、UIスレッドからは呼ばない。
/// 開ける・PDFでない場合は None。
pub fn open_failure(path: &Path) -> Option<PdfOpenError> {
    if super::detect::detect_format(path) != super::ArchiveFormat::Pdf {
        return None;
    }
    match open_pdf_path(path) {
        Ok((_, pdf)) if pdf.pages().is_empty() => Some(PdfOpenError::Invalid),
        Ok(_) => None,
        Err(e) => Some(e),
    }
}

/// ページ番号（0始まり）→ エントリ名。
pub(crate) fn page_entry_name(index: usize) -> String {
    index.to_string()
}

/// エントリ名 → ページ番号（0始まり）。PDFのエントリ名でなければ None。
pub(crate) fn parse_page_entry_name(entry_name: &str) -> Option<usize> {
    entry_name.parse().ok()
}

/// 表示名（`P001` 形式。桁はページ数に合わせて最低3桁）。
fn page_display_name(index: usize, total: usize) -> String {
    let width = total.to_string().len().max(3);
    format!("P{:0width$}", index + 1)
}

/// ファイルの更新日時を日付ソートキーにする（全ページ共通）。
fn file_date_key(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| super::unix_secs_to_date_key(d.as_secs()))
        .unwrap_or(0)
}

/// ページ一覧を作る。開けない（壊れている・暗号化）場合は空、キャンセル時は None。
pub(crate) fn list_images_pdf_with_progress(path: &Path, on_progress: &mut ProgressCallback) -> Option<Vec<ImageEntry>> {
    let t = std::time::Instant::now();
    let pdf = match open_pdf_path(path) {
        Ok((_, pdf)) => pdf,
        Err(e) => {
            crate::log_perf!("[perf/open] PDF 開けない {:?} {:.1}ms", e, t.elapsed().as_secs_f64() * 1000.0);
            return Some(Vec::new());
        }
    };
    let total = pdf.pages().len();
    let date_key = file_date_key(path);
    let mut entries = Vec::with_capacity(total);
    for i in 0..total {
        if !on_progress(ArchiveOpenProgress::Determinate { current: i, total }) {
            return None;
        }
        entries.push(ImageEntry {
            display_name: page_display_name(i, total),
            entry_name: page_entry_name(i),
            date_key,
            stored_index: i,
        });
    }
    crate::log_perf!("[perf/open] PDF 一覧 pages={} {:.1}ms", total, t.elapsed().as_secs_f64() * 1000.0);
    Some(entries)
}

/// 1ページの描画サイズ（見積もり用）。表示リサイズのガードレール `max_decode_edge` の箱に収める。
fn estimate_page_pixels(dims: (f32, f32), max_decode_edge: u32) -> (u32, u32) {
    let w = (dims.0 * ESTIMATE_SCALE).max(1.0) as u32;
    let h = (dims.1 * ESTIMATE_SCALE).max(1.0) as u32;
    crate::anim::fit_within(w, h, max_decode_edge, max_decode_edge)
}

/// メモリ見積もり。全ページのサイズは解析だけで分かる（デコード不要）ので、7z/tar と同じく
/// 先読みウィンドウ幅で最悪の連続区間を数える。読み込んだバイト列は、FileCache 予算に収まるときだけ
/// `prepared` で持ち帰り、FileCache の読み直しを省く。
pub(crate) fn estimate_archive_memory_pdf(
    path: &Path,
    entries: &[ImageEntry],
    budget_bytes: usize,
    max_decode_edge: u32,
    file_budget_bytes: usize,
) -> ArchiveMemoryCheck {
    let Ok((bytes, pdf)) = open_pdf_path(path) else {
        // 判定不能は通常のオープンを妨げない（他形式と同じ）。
        return ArchiveMemoryCheck::without_payload(ArchiveMemoryEstimate::Ok);
    };
    let pages = pdf.pages();
    let per_page: Vec<usize> = entries
        .iter()
        .map(|e| {
            parse_page_entry_name(&e.entry_name)
                .and_then(|i| pages.get(i))
                .map(|p| {
                    let (w, h) = estimate_page_pixels(p.render_dimensions(), max_decode_edge);
                    (w as usize) * (h as usize) * 4
                })
                .unwrap_or(0)
        })
        .collect();
    let worst = super::worst_window_total(&per_page, crate::cache::PREFETCH_WINDOW);
    let estimate = if per_page.iter().any(|&n| n > budget_bytes) || worst > budget_bytes {
        ArchiveMemoryEstimate::OverBudget
    } else {
        ArchiveMemoryEstimate::Ok
    };
    let prepared = (estimate == ArchiveMemoryEstimate::Ok && bytes.len() <= file_budget_bytes)
        .then(|| crate::cache::FileCacheEntry::Raw(bytes));
    ArchiveMemoryCheck { estimate, prepared }
}

// ---------------------------------------------------------------------------
// 高速経路: ページ全面を覆う埋め込み画像1枚を、描画せずに取り出す
// ---------------------------------------------------------------------------

/// 高速経路で取り出したページ画像。
pub(crate) enum FastPageImage {
    /// DCT（JPEG）のストリームそのもの。無変換で既存のデコーダへ渡す。
    Jpeg(Vec<u8>),
    /// Flate 等を展開した 8bit の Gray/RGB 画素。
    Pixels(image::DynamicImage),
}

/// 画像がページを覆っているとみなす許容差（ページの幅・高さに対する割合）。スキャナの丸め誤差を吸収する。
const COVER_TOLERANCE: f64 = 0.01;

/// 2次元アフィン変換 [a b c d e f]（PDFの行ベクトル規約: p' = p × M）。
type Affine = [f64; 6];

/// `first` を適用してから `then` を適用する変換。PDFの `cm` は「新CTM = M × 旧CTM」なので compose(M, 旧CTM)。
fn compose(first: &Affine, then: &Affine) -> Affine {
    let [a, b, c, d, e, f] = *first;
    let [a2, b2, c2, d2, e2, f2] = *then;
    [
        a * a2 + b * c2,
        a * b2 + b * d2,
        c * a2 + d * c2,
        c * b2 + d * d2,
        e * a2 + f * c2 + e2,
        e * b2 + f * d2 + f2,
    ]
}

/// ページの内容ストリームが「画像を1枚描くだけ」なら、その画像の名前と描画時の変換を返す。
///
/// 許す演算子は `q` `Q` `cm` `Do` だけ（文字・図形・色設定などが1つでもあれば描画経路へ）。
/// `Do` が2回以上ある（複数画像・同じ画像の重ね描き）場合も描画経路へ。
fn single_image_draw(page: &hayro::hayro_syntax::page::Page<'_>) -> Option<(Vec<u8>, Affine)> {
    use hayro::hayro_syntax::object::{Name, Object};
    const IDENTITY: Affine = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut ctm = IDENTITY;
    let mut stack: Vec<Affine> = Vec::new();
    let mut found: Option<(Vec<u8>, Affine)> = None;
    let mut ops = page.operations();
    while let Some(op) = ops.next() {
        match &**op.operator {
            b"q" => stack.push(ctm),
            b"Q" => ctm = stack.pop()?,
            b"cm" => {
                let nums: Vec<f64> = op
                    .operands()
                    .map(|o| match o {
                        Object::Number(n) => Some(n.as_f64()),
                        _ => None,
                    })
                    .collect::<Option<_>>()?;
                let m: Affine = nums.try_into().ok()?;
                ctm = compose(&m, &ctm);
            }
            b"Do" => {
                if found.is_some() {
                    return None;
                }
                let mut it = op.operands();
                let Some(Object::Name(name)) = it.next() else { return None };
                let name: &Name<'_> = name;
                found = Some((name.to_vec(), ctm));
            }
            _ => return None,
        }
    }
    found
}

/// 画像の色成分数（1=Gray / 3=RGB）。Indexed・CMYK・DeviceN・Separation・Lab などは None（描画経路へ）。
/// ICCBased は成分数だけを見て、色プロファイルは適用しない（sRGB とみなす。厳密な色は描画経路が出す）。
fn color_components(
    cs: Option<hayro::hayro_syntax::object::Object<'_>>,
    page: &hayro::hayro_syntax::page::Page<'_>,
    depth: u8,
) -> Option<u8> {
    use hayro::hayro_syntax::object::{Array, Object, Stream};
    match cs? {
        Object::Name(n) => match &*n {
            b"DeviceRGB" | b"CalRGB" => Some(3),
            b"DeviceGray" | b"CalGray" => Some(1),
            // ページの ColorSpace 資源に登録された名前（/CS0 など）は1段だけ辿る。
            _ if depth == 0 => color_components(page.resources().get_color_space(&n), page, 1),
            _ => None,
        },
        Object::Array(arr) => {
            let arr: Array<'_> = arr;
            let mut it = arr.iter::<Object<'_>>();
            let Some(Object::Name(kind)) = it.next() else { return None };
            match &*kind {
                b"CalRGB" => Some(3),
                b"CalGray" => Some(1),
                b"ICCBased" => {
                    let Some(Object::Stream(icc)) = it.next() else { return None };
                    let icc: Stream<'_> = icc;
                    match icc.dict().get::<i64>(b"N") {
                        Some(1) => Some(1),
                        Some(3) => Some(3),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// ページ全面を覆う埋め込み画像1枚を取り出す。取り出せない場合は None（呼び出し側が hayro の描画へ回す）。
///
/// 描画経路へ回す条件（どれか1つでも当てはまれば None）:
/// - ページに /Rotate がある
/// - 内容ストリームに `q` `Q` `cm` `Do` 以外の演算子がある、`Do` が1回でない（`single_image_draw` 参照）
/// - `Do` の対象が画像でない（フォームXObject経由の画像も、まずは描画経路）
/// - 変換が回転・反転・傾きを含む、または画像がページ（クロップボックス）を覆っていない
/// - /ImageMask・/SMask・/Mask・/Decode がある（透過・色反転は描画経路でないと正しく出ない）
/// - フィルタが [DCTDecode] でも、[FlateDecode]/[LZWDecode]/なし でもない
///   （JBIG2・JPX・CCITT・RunLength・多段フィルタなどは描画経路）
/// - 色空間が Gray/RGB 系でない（CMYK・Indexed など）。Flate 等は 8bit/成分 のみ
pub(crate) fn extract_full_page_image(page: &hayro::hayro_syntax::page::Page<'_>) -> Option<FastPageImage> {
    use hayro::hayro_syntax::Filter;
    use hayro::hayro_syntax::object::{Name, Object};
    use hayro::hayro_syntax::page::Rotation;

    if !matches!(page.rotation(), Rotation::None) {
        return None;
    }
    let (name, ctm) = single_image_draw(page)?;
    let [a, b, c, d, e, f] = ctm;
    if b != 0.0 || c != 0.0 || a <= 0.0 || d <= 0.0 {
        return None;
    }
    // 単位正方形の行き先とクロップボックスを比べる。
    let crop = page.intersected_crop_box();
    let (pw, ph) = (crop.x1 - crop.x0, crop.y1 - crop.y0);
    let (tx, ty) = ((pw * COVER_TOLERANCE).max(1.0), (ph * COVER_TOLERANCE).max(1.0));
    let covers = e <= crop.x0 + tx && f <= crop.y0 + ty && e + a >= crop.x1 - tx && f + d >= crop.y1 - ty;
    if !covers {
        return None;
    }

    // `Do` の対象名は、読み取り時にエスケープ解除済みのバイト列で持っている。
    let name = Name::new_unescaped(&name);
    let stream = page.resources().get_x_object(&name)?;
    let dict = stream.dict();
    if dict.get::<Name<'_>>(b"Subtype").as_deref() != Some(&b"Image"[..]) {
        return None;
    }
    if dict.get::<bool>(b"ImageMask") == Some(true)
        || dict.contains_key(b"SMask")
        || dict.contains_key(b"Mask")
        || dict.contains_key(b"Decode")
    {
        return None;
    }
    let w = u32::try_from(dict.get::<i64>(b"Width")?).ok().filter(|&v| v > 0)?;
    let h = u32::try_from(dict.get::<i64>(b"Height")?).ok().filter(|&v| v > 0)?;
    let comps = color_components(dict.get::<Object<'_>>(b"ColorSpace"), page, 0)?;

    let filters = stream.filters();
    match filters.as_slice() {
        [Filter::DctDecode] => Some(FastPageImage::Jpeg(stream.raw_data().into_owned())),
        [] | [Filter::FlateDecode] | [Filter::LzwDecode] => {
            if dict.get::<i64>(b"BitsPerComponent") != Some(8) {
                return None;
            }
            if u64::from(w) * u64::from(h) > Limits::default().max_image_pixels {
                return None;
            }
            let data = stream.decoded().ok()?;
            let need = (w as usize).checked_mul(h as usize)?.checked_mul(comps as usize)?;
            if data.len() < need {
                return None;
            }
            let px = data[..need].to_vec();
            let img = match comps {
                1 => image::DynamicImage::ImageLuma8(image::GrayImage::from_raw(w, h, px)?),
                _ => image::DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, px)?),
            };
            Some(FastPageImage::Pixels(img))
        }
        _ => None,
    }
}

/// JPEGのヘッダの寸法が画素数の上限以内か。JPEGとして読めないものも false（既存のデコーダは中身の形式を
/// 見分けるので、JPEG以外のデータを渡さない）。
/// 上限を超えても描画経路へ回す: ヘッダの寸法だけが壊れたJPEGは、hayro が画像辞書の寸法に直して読める。
/// 本当に大きい画像は、描画経路の同じ上限で失敗になる。
fn jpeg_within_limits(buf: &[u8]) -> bool {
    use image::ImageDecoder;
    image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(buf)).is_ok_and(|d| {
        let (w, h) = d.dimensions();
        u64::from(w) * u64::from(h) <= Limits::default().max_image_pixels
    })
}

/// 高速経路でページ画像をデコードする（JPEGは既存のデコーダ、画素はそのまま）。取り出し・デコードの
/// どちらかに失敗したら None。Exif の向きは適用しない（PDFビューアーはPDF内のJPEGのExifを見ないため）。
pub(crate) fn decode_fast_page(page: &hayro::hayro_syntax::page::Page<'_>) -> Option<image::DynamicImage> {
    match extract_full_page_image(page)? {
        FastPageImage::Jpeg(buf) => {
            if !jpeg_within_limits(&buf) {
                return None;
            }
            super::decode::decode_image_bytes(&buf, false)
        }
        FastPageImage::Pixels(img) => Some(img),
    }
}

// ---------------------------------------------------------------------------
// 描画経路（hayro）: 高速経路で取れないページを表示サイズでラスタライズする
// ---------------------------------------------------------------------------

/// 描画ピクセル数の上限の既定値（百万画素）。MediaBox が巨大なPDFや原寸表示で、1ページの RGBA が
/// 際限なく大きくならないようにする。32MP ≒ RGBA 128MB。state の `app_pdf_max_megapixels` で変更できる。
pub const DEFAULT_MAX_MEGAPIXELS: u32 = 32;
/// 設定で受け付ける上限の範囲（百万画素）。
pub const MAX_MEGAPIXELS_RANGE: std::ops::RangeInclusive<u32> = 1..=256;
/// 原寸表示（表示サイズの指定なし）のときの描画倍率（1pt に対する倍率。2.0＝144dpi相当）。
pub const NATIVE_SCALE: f32 = ESTIMATE_SCALE;
/// hayro の描画面の1辺の上限（内部で u16）。
const MAX_SIDE: f32 = u16::MAX as f32;

static MAX_PIXELS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(DEFAULT_MAX_MEGAPIXELS as u64 * 1_000_000);

/// 描画ピクセル数の上限を設定する（百万画素。範囲外は丸める）。起動時に state から反映する。
pub fn set_max_megapixels(mp: u32) {
    let mp = mp.clamp(*MAX_MEGAPIXELS_RANGE.start(), *MAX_MEGAPIXELS_RANGE.end());
    MAX_PIXELS.store(mp as u64 * 1_000_000, std::sync::atomic::Ordering::Relaxed);
}

fn max_pixels() -> f64 {
    MAX_PIXELS.load(std::sync::atomic::Ordering::Relaxed) as f64
}

/// ページの原寸（`NATIVE_SCALE` で描画したときのピクセル寸法）。情報表示の「元の解像度」に使う。
pub(crate) fn native_size(page: &hayro::hayro_syntax::page::Page<'_>) -> (u32, u32) {
    let (w, h) = page.render_dimensions();
    (((w * NATIVE_SCALE).round() as u32).max(1), ((h * NATIVE_SCALE).round() as u32).max(1))
}

/// 描画倍率を決める。
/// - `fit`（ウィンドウ追従・虫眼鏡）: 表示サイズの枠にページ全体が収まる倍率（ベクターなので拡大もする）
/// - `fit` でない（原寸ボタン・追従OFF・サムネ等）: 原寸 `NATIVE_SCALE`。表示サイズの指定は上限としてだけ使う
/// - 表示サイズの指定なしは原寸
///
/// どれもピクセル数の上限と1辺の上限で頭打ちにする（縮小して描画）。
fn render_scale(dims: (f32, f32), target: Option<(u32, u32)>, fit: bool, max_pixels: f64) -> f32 {
    let (w, h) = (dims.0.max(1e-3) as f64, dims.1.max(1e-3) as f64);
    let native = NATIVE_SCALE as f64;
    let mut s = match target {
        Some((tw, th)) => {
            let box_scale = (tw.max(1) as f64 / w).min(th.max(1) as f64 / h);
            if fit { box_scale } else { box_scale.min(native) }
        }
        None => native,
    };
    if w * h * s * s > max_pixels {
        s = (max_pixels / (w * h)).sqrt();
    }
    // 1px の余裕は浮動小数の丸めで上限を超えないため。
    let side = MAX_SIDE as f64 - 1.0;
    s = s.min(side / w).min(side / h);
    // 1px 未満にならないように（極端に細長いページ）。
    // hayro は寸法を切り捨てる（`(幅×倍率) as u16`）ので、丸め誤差で1px欠けないよう、ごくわずかに上乗せする。
    (s.max(1.0 / w.min(h)) * (1.0 + 1e-5)) as f32
}

/// 埋め込みなしのCJKフォントの代わりに使う、システムのフォント（初回に必要になったときだけ読む）。
/// 日本語・韓国語は日本語フォント（Linux の NotoSansCJK は全CJKを含む）、中国語は簡体字フォントを優先する。
fn cjk_fallback_font(family: &hayro::hayro_interpret::hayro_cmap::CidFamily) -> Option<hayro::hayro_interpret::font::FontData> {
    use hayro::hayro_interpret::font::FontData;
    use hayro::hayro_interpret::hayro_cmap::CidFamily;
    use std::sync::OnceLock;
    static JA: OnceLock<Option<FontData>> = OnceLock::new();
    static ZH: OnceLock<Option<FontData>> = OnceLock::new();
    let ja = || JA.get_or_init(|| crate::japanese_font_data().map(|v| Arc::new(v) as FontData)).clone();
    match family {
        CidFamily::AdobeGB1 | CidFamily::AdobeCNS1 => ZH
            .get_or_init(|| crate::simplified_chinese_font_data().map(|v| Arc::new(v) as FontData))
            .clone()
            .or_else(ja),
        _ => ja(),
    }
}

/// hayro の解釈設定。欧文の非埋め込みフォントは同梱の標準14書体の代わり（embed-fonts）、
/// 非埋め込みのCIDフォント（Adobe-Japan1 など。実質CJK）はシステムのCJKフォントで置き換える。
fn interpreter_settings() -> hayro::hayro_interpret::InterpreterSettings {
    use hayro::hayro_interpret::font::FontQuery;
    use hayro::hayro_interpret::hayro_cmap::CidFamily;
    hayro::hayro_interpret::InterpreterSettings {
        font_resolver: Arc::new(|query| match query {
            FontQuery::Standard(s) => Some(s.get_font_data()),
            FontQuery::Fallback(f) => {
                let cjk = f
                    .character_collection
                    .as_ref()
                    .filter(|cc| !matches!(cc.family, CidFamily::Custom { .. }))
                    .and_then(|cc| cjk_fallback_font(&cc.family));
                // TTC の先頭（NotoSansCJK は JP、meiryo は Meiryo）を使う。
                cjk.map(|d| (d, 0)).or_else(|| Some(f.pick_standard_font().get_font_data()))
            }
        }),
        ..Default::default()
    }
}

/// ページを hayro で描画する（白背景）。大きさは `render_scale`（`fit` と表示サイズ `target`）で決める。
///
/// 壊れたPDFで hayro がパニックしても、アプリ全体を落とさずこのページだけ失敗（None）にする。
/// hayro は unsafe を禁止しており、パニックで壊れうる共有状態は描画ごとに作る `RenderCache` だけなので、
/// `AssertUnwindSafe` で包んでよい。
pub(crate) fn render_page(page: &hayro::hayro_syntax::page::Page<'_>, target: Option<(u32, u32)>, fit: bool) -> Option<image::RgbaImage> {
    let scale = render_scale(page.render_dimensions(), target, fit, max_pixels());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let cache = hayro::RenderCache::new();
        let pixmap = hayro::render(
            page,
            &cache,
            &interpreter_settings(),
            &hayro::RenderSettings::default(),
            &hayro::PixmapSettings { x_scale: scale, y_scale: scale, bg_color: hayro::vello_cpu::color::palette::css::WHITE },
        );
        let (w, h) = (pixmap.width() as u32, pixmap.height() as u32);
        // 白の不透明背景に描くので、乗算済みアルファのままでも値は同じ（変換を省く）。
        let raw = pixmap.take_rgba8(hayro::vello_cpu::peniko::ImageAlphaType::AlphaPremultiplied);
        image::RgbaImage::from_raw(w, h, raw)
    }));
    match result {
        Ok(img) => img.filter(|i| i.width() > 0 && i.height() > 0),
        Err(_) => {
            crate::log_perf!("[perf/open] PDF 描画でパニック（このページは失敗扱い）");
            None
        }
    }
}

/// 1ページを画像にする（高速経路→描画経路）。高速経路の結果は呼び出し側で表示サイズへ縮小するので
/// `Fast`、描画結果は既に表示サイズなので `Rendered` で返す。
pub(crate) enum PageRaster {
    Fast(image::DynamicImage),
    Rendered(image::RgbaImage),
}

/// `index` ページ目（0始まり）を画像にする。前に上限を超えたページは、描かずに失敗を返す。
pub(crate) fn rasterize_pdf_page(pdf: &Pdf, index: usize, target: Option<(u32, u32)>, fit: bool) -> Option<PageRaster> {
    let page = pdf.pages().get(index)?;
    skip_known_over_limit(pdf.data().as_ref(), index, || rasterize_page_with(page, target, fit, Limits::default()))?
}

/// 1ページを画像にする。2つ目の値は、上限を超えたか。展開サイズ・画像の画素数・時間が上限（`Limits`）を超えたら、ページごと失敗にする
/// （hayro は超えた画像だけを飛ばして描くので、欠けたページを成功として見せないため。呼び出し側は、2つ目の値が
/// true なら1つ目を使わない）。
/// 時間切れは巻き戻しで抜けてくるので、`scoped` の中の `catch_unwind` で受ける。高速経路で時間切れになった場合も
/// 描画経路へ進むが、期限は共通なので、最初の確認ですぐ抜ける。
fn rasterize_page_with(page: &hayro::hayro_syntax::page::Page<'_>, target: Option<(u32, u32)>, fit: bool, max: Limits) -> (Option<PageRaster>, bool) {
    limits::scoped(max, || {
        let fast = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode_fast_page(page))).ok().flatten();
        if let Some(img) = fast {
            return Some(PageRaster::Fast(img));
        }
        render_page(page, target, fit).map(PageRaster::Rendered)
    })
}

/// サムネイル元画像の長辺の上限（px）。サムネは最大でも見開き表紙の片側切り出し（長辺768）程度なので、
/// これを超えて描く意味がない。原寸（2倍）基準で、箱は上限としてだけ使う。
const THUMB_SOURCE_EDGE: u32 = 1024;

/// サムネイル用に1ページ目を画像にする（高速経路→描画経路）。開けない・描けない場合は None。
pub(crate) fn load_first_page_image(path: &Path) -> Option<image::DynamicImage> {
    let t = std::time::Instant::now();
    let (_, pdf) = open_pdf_path(path).ok()?;
    let img = match rasterize_pdf_page(&pdf, 0, Some((THUMB_SOURCE_EDGE, THUMB_SOURCE_EDGE)), false)? {
        PageRaster::Fast(img) => img,
        PageRaster::Rendered(rgba) => image::DynamicImage::ImageRgba8(rgba),
    };
    crate::log_perf!("[perf/thumb] PDF 1ページ目 {}x{} {:.1}ms", img.width(), img.height(), t.elapsed().as_secs_f64() * 1000.0);
    Some(img)
}

// ---------------------------------------------------------------------------
// 文書情報（Info辞書）: 詳細モードのメタ表示用。XMP は読まない
// ---------------------------------------------------------------------------

/// 文書情報の項目（表示順）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfInfoField {
    Title,
    Author,
    Subject,
    Keywords,
    Creator,
    Producer,
    Created,
    Modified,
}

/// PDFの文書情報。値は表示用に安全化済み。空の項目は持たない。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PdfInfo {
    pub fields: Vec<(PdfInfoField, String)>,
    pub page_count: usize,
    /// ヘッダ（または Catalog の /Version）の版。`1.7` など。
    pub version: String,
}

impl PdfInfo {
    pub fn get(&self, field: PdfInfoField) -> Option<&str> {
        self.fields.iter().find(|(f, _)| *f == field).map(|(_, v)| v.as_str())
    }
}

/// PDFDocEncoding（PDFの文字列の既定の符号化）の、Latin-1 と違う所。0x18〜0x1F と 0x80〜0xA0。
fn pdf_doc_char(b: u8) -> char {
    const LOW: [char; 8] = ['\u{02D8}', '\u{02C7}', '\u{02C6}', '\u{02D9}', '\u{02DD}', '\u{02DB}', '\u{02DA}', '\u{02DC}'];
    const HIGH: [char; 33] = [
        '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{0192}', '\u{2044}', '\u{2039}', '\u{203A}',
        '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}', '\u{201D}', '\u{2018}', '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}',
        '\u{FB02}', '\u{0141}', '\u{0152}', '\u{0160}', '\u{0178}', '\u{017D}', '\u{0131}', '\u{0142}', '\u{0153}', '\u{0161}',
        '\u{017E}', '\u{FFFD}', '\u{20AC}',
    ];
    match b {
        0x18..=0x1F => LOW[(b - 0x18) as usize],
        0x80..=0xA0 => HIGH[(b - 0x80) as usize],
        0xAD => '\u{FFFD}',
        _ => b as char,
    }
}

/// PDFの文字列（テキスト文字列）を読める文字にする。
/// - 先頭が FE FF → UTF-16BE（仕様どおり）、FF FE → UTF-16LE（仕様外だが実在する）、EF BB BF → UTF-8（PDF 2.0）
/// - BOMなしで非ASCIIを含み、UTF-8 として正しければ UTF-8（仕様外だが日本語のPDFで多い）
/// - それ以外は PDFDocEncoding
///
/// 最後に表示用の安全化（制御文字・BiDi・過剰な結合文字の除去）をして、前後の空白を落とす。
pub(crate) fn decode_pdf_text(b: &[u8]) -> String {
    let utf16 = |rest: &[u8], be: bool| {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
            .collect();
        String::from_utf16_lossy(&units)
    };
    let raw = if let Some(rest) = b.strip_prefix(&[0xFE, 0xFF]) {
        utf16(rest, true)
    } else if let Some(rest) = b.strip_prefix(&[0xFF, 0xFE]) {
        utf16(rest, false)
    } else if let Some(rest) = b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(rest).into_owned()
    } else if !b.is_ascii() && let Ok(s) = std::str::from_utf8(b) {
        s.to_owned()
    } else {
        b.iter().map(|&c| pdf_doc_char(c)).collect()
    };
    super::meta::sanitize_text(&raw).trim().to_owned()
}

fn format_pdf_date(d: &hayro::hayro_syntax::object::DateTime) -> String {
    let base = format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", d.year, d.month, d.day, d.hour, d.minute, d.second);
    if d.utc_offset_hour == 0 && d.utc_offset_minute == 0 {
        base
    } else {
        let sign = if d.utc_offset_hour < 0 { '-' } else { '+' };
        format!("{base} ({sign}{:02}:{:02})", d.utc_offset_hour.unsigned_abs(), d.utc_offset_minute)
    }
}

fn version_text(v: hayro::hayro_syntax::PdfVersion) -> &'static str {
    use hayro::hayro_syntax::PdfVersion as V;
    match v {
        V::Pdf10 => "1.0",
        V::Pdf11 => "1.1",
        V::Pdf12 => "1.2",
        V::Pdf13 => "1.3",
        V::Pdf14 => "1.4",
        V::Pdf15 => "1.5",
        V::Pdf16 => "1.6",
        V::Pdf17 => "1.7",
        V::Pdf20 => "2.0",
    }
}

/// 文書情報（Info辞書）とページ数・版を読む。開けなければその理由。
pub fn read_info(path: &Path) -> Result<PdfInfo, PdfOpenError> {
    let (_, pdf) = open_pdf_path(path)?;
    let m = pdf.metadata();
    let text = |v: &Option<Box<[u8]>>| v.as_deref().map(decode_pdf_text).filter(|s| !s.is_empty());
    let candidates = [
        (PdfInfoField::Title, text(&m.title)),
        (PdfInfoField::Author, text(&m.author)),
        (PdfInfoField::Subject, text(&m.subject)),
        (PdfInfoField::Keywords, text(&m.keywords)),
        (PdfInfoField::Creator, text(&m.creator)),
        (PdfInfoField::Producer, text(&m.producer)),
        (PdfInfoField::Created, m.creation_date.as_ref().map(format_pdf_date)),
        (PdfInfoField::Modified, m.modification_date.as_ref().map(format_pdf_date)),
    ];
    Ok(PdfInfo {
        fields: candidates.into_iter().filter_map(|(f, v)| v.map(|v| (f, v))).collect(),
        page_count: pdf.pages().len(),
        version: version_text(pdf.version()).to_owned(),
    })
}

// ---------------------------------------------------------------------------
// バイト列の共有: FileCache に載らない大きなPDFでも、ワーカースレッドごとに丸ごと読まない
// ---------------------------------------------------------------------------

struct SharedFile {
    path: std::path::PathBuf,
    len: u64,
    mtime: Option<std::time::SystemTime>,
    /// `Weak<[u8]>` にしてはいけない。`Arc<[u8]>` は本体と参照数が1つの確保なので、弱参照が残っている間は
    /// ファイル全体のメモリが解放されない。小さい `SharedBytes` への弱参照なら、残るのはその殻だけで済む。
    bytes: std::sync::Weak<SharedBytes>,
}

/// PDFのバイト列を読む。直前に読んだ同じファイル（サイズ・更新日時が同じ）が誰かに保持されていれば、
/// それを共有する。保持者（ワーカーの開いた文書）がいなくなれば解放される。
pub(crate) fn read_shared(path: &Path) -> Option<Arc<SharedBytes>> {
    use std::sync::Mutex;
    static LAST: Mutex<Option<SharedFile>> = Mutex::new(None);
    let meta = std::fs::metadata(path).ok()?;
    let (len, mtime) = (meta.len(), meta.modified().ok());
    {
        let last = LAST.lock().unwrap();
        if let Some(f) = last.as_ref().filter(|f| f.path == path && f.len == len && f.mtime == mtime) {
            if let Some(b) = f.bytes.upgrade() {
                return Some(b);
            }
        }
    }
    let bytes = Arc::new(SharedBytes(std::fs::read(path).ok()?.into()));
    *LAST.lock().unwrap() = Some(SharedFile { path: path.to_path_buf(), len, mtime, bytes: Arc::downgrade(&bytes) });
    Some(bytes)
}

#[cfg(test)]
pub(crate) mod test_pdf {
    //! テスト用の最小PDFを組み立てる（外部ツール不要）。xref のオフセットは正しく計算する。

    /// オブジェクト本体（`N 0 obj` 〜 `endobj` の中身）の列から、xref・trailer 付きのPDFを作る。
    /// 1番目のオブジェクトを Catalog（/Root）とする。
    pub(crate) fn build(objects: &[Vec<u8>]) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref_at = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for off in offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n", objects.len() + 1).as_bytes(),
        );
        out
    }

    /// 画像XObject 1つを持つ1ページのPDF。`image_dict` は画像辞書の中身（/Length は自動で付ける）、
    /// `content` はページの内容ストリーム、`page_extra` はページ辞書への追加（/Rotate など）。
    pub(crate) fn image_page(image_dict: &str, image_data: &[u8], content: &str, media: (u32, u32), page_extra: &str) -> Vec<u8> {
        let stream = |dict: &str, data: &[u8]| {
            let mut s = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
            s.extend_from_slice(data);
            s.extend_from_slice(b"\nendstream");
            s
        };
        build(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Contents 4 0 R /Resources << /XObject << /Im0 5 0 R >> >> {page_extra} >>",
                media.0, media.1
            )
            .into_bytes(),
            stream("", content.as_bytes()),
            stream(&format!("/Type /XObject /Subtype /Image {image_dict}"), image_data),
        ])
    }

    /// テスト用のJPEG（左半分が赤・右半分が青）。
    pub(crate) fn jpeg_bytes(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, _| if x < w / 2 { image::Rgb([220, 20, 20]) } else { image::Rgb([20, 20, 220]) });
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&img).unwrap();
        out
    }

    /// zlib 圧縮（FlateDecode 用）。
    pub(crate) fn flate(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    /// 1行の文字を描くページ。`fonts` はフォント辞書群（/F1 から順に）、`content` は内容ストリーム。
    pub(crate) fn text_page(font_objs: &[&str], content: &str) -> Vec<u8> {
        // 1: Catalog, 2: Pages, 3: Page, 4: Contents, 5..: フォント関連（呼び出し側がオブジェクト番号を決める）
        let mut objs = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 100] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).into_bytes(),
        ];
        objs.extend(font_objs.iter().map(|o| o.as_bytes().to_vec()));
        build(&objs)
    }

    /// ベクター図形だけのページを `pages` 枚持つPDF（各ページ `w`×`h` pt、塗りつぶし矩形1つ）。
    pub(crate) fn vector_pages(pages: usize, w: u32, h: u32) -> Vec<u8> {
        // 1: Catalog, 2: Pages, 3: 共有コンテンツ, 4..: Page
        let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", i + 4)).collect();
        let content = b"0.2 0.4 0.8 rg 10 10 100 100 re f".to_vec();
        let mut objs = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages).into_bytes(),
            {
                let mut s = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
                s.extend_from_slice(&content);
                s.extend_from_slice(b"\nendstream");
                s
            },
        ];
        for _ in 0..pages {
            objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Contents 3 0 R /Resources << >> >>").into_bytes());
        }
        build(&objs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestPage<'a> = hayro::hayro_syntax::page::Page<'a>;

    /// 上限を超えたら None にして、1ページを画像にする（記憶は使わない）。
    fn rasterize_limited(page: &TestPage<'_>, target: Option<(u32, u32)>, fit: bool, max: Limits) -> Option<PageRaster> {
        let (raster, exceeded) = rasterize_page_with(page, target, fit, max);
        raster.filter(|_| !exceeded)
    }

    fn rasterize_page(page: &TestPage<'_>, target: Option<(u32, u32)>, fit: bool) -> Option<PageRaster> {
        rasterize_limited(page, target, fit, Limits::default())
    }

    fn write_temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("neko_pdf_test_{}_{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn detects_pdf_by_magic_and_extension() {
        let pdf = write_temp("magic.bin", &test_pdf::vector_pages(1, 100, 100));
        assert_eq!(super::super::detect_format(&pdf), super::super::ArchiveFormat::Pdf, "中身が %PDF- ならPDF");
        let by_ext = write_temp("no_magic.pdf", b"garbage");
        assert_eq!(super::super::detect_format(&by_ext), super::super::ArchiveFormat::Pdf, "マジック不明でも .pdf はPDF");
        assert!(crate::fs::dir::is_archive_path(std::path::Path::new("/x/A.PDF")));
    }

    #[test]
    fn lists_pages_in_order_with_padded_names() {
        let path = write_temp("pages.pdf", &test_pdf::vector_pages(12, 200, 300));
        let entries = super::super::list_images(&path);
        assert_eq!(entries.len(), 12);
        assert_eq!(entries[0].display_name, "P001");
        assert_eq!(entries[11].display_name, "P012");
        assert_eq!(entries[3].entry_name, "3");
        assert_eq!(entries[3].stored_index, 3);
        assert_eq!(parse_page_entry_name(&entries[11].entry_name), Some(11));
        assert_eq!(open_failure(&path), None);
    }

    #[test]
    fn padded_name_width_follows_page_count() {
        assert_eq!(page_display_name(0, 5), "P001");
        assert_eq!(page_display_name(41, 1234), "P0042");
    }

    #[test]
    fn broken_pdf_lists_empty_and_reports_invalid() {
        let path = write_temp("broken.pdf", b"%PDF-1.7\nthis is not a pdf body\n");
        assert!(super::super::list_images(&path).is_empty());
        assert_eq!(open_failure(&path), Some(PdfOpenError::Invalid));
    }

    /// 画像XObjectを1枚描くページを、上限 `max` でラスタライズできるか。
    fn rasterizes(dict: &str, data: &[u8], content: &str, max: Limits) -> bool {
        let pdf = open_pdf(test_pdf::image_page(dict, data, content, (100, 100), "").into()).unwrap();
        let first = rasterize_limited(&pdf.pages()[0], Some((100, 100)), true, max).is_some();
        // 同じ文書でもう一度描いても結果は同じ（失敗したページが、次に白紙の成功にならない）。
        assert_eq!(rasterize_limited(&pdf.pages()[0], Some((100, 100)), true, max).is_some(), first);
        first
    }

    const DRAW: &str = "100 0 0 100 0 0 cm /Im0 Do";
    /// 高速経路に乗らない内容（色指定が付く）。
    const DRAW_SLOW: &str = "1 0 0 rg 100 0 0 100 0 0 cm /Im0 Do";

    fn small_limits() -> Limits {
        Limits { max_stream_bytes: 100_000, max_total_bytes: 1_000_000, max_image_pixels: 1_000_000, ..Limits::default() }
    }

    #[test]
    fn decompression_bombs_fail_the_page() {
        let dict = |f: &str| format!("/Width 10 /Height 10 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter {f}");
        let once = |n: usize| test_pdf::flate(&vec![0; n]);
        for draw in [DRAW, DRAW_SLOW] {
            // ちょうど上限までは通り、1バイトでも超えたら失敗。
            assert!(rasterizes(&dict("/FlateDecode"), &once(100_000), draw, small_limits()));
            assert!(!rasterizes(&dict("/FlateDecode"), &once(100_001), draw, small_limits()));
            assert!(!rasterizes(&dict("/FlateDecode"), &once(5_000_000), draw, small_limits()));
            // 多段の圧縮・ランレングス。
            assert!(!rasterizes(&dict("[/FlateDecode /FlateDecode]"), &test_pdf::flate(&once(5_000_000)), draw, small_limits()));
            assert!(!rasterizes(&dict("/RunLengthDecode"), &[129u8, 0].repeat(1000), draw, small_limits()));
        }
    }

    #[test]
    fn oversized_content_stream_fails_every_time() {
        let mut content = b"0 0 10 10 re f ".to_vec();
        content.resize(200_000, b' ');
        let body = test_pdf::flate(&content);
        let mut stream = format!("<< /Filter /FlateDecode /Length {} >>\nstream\n", body.len()).into_bytes();
        stream.extend_from_slice(&body);
        stream.extend_from_slice(b"\nendstream");
        let pdf = open_pdf(test_pdf::build(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>".to_vec(),
            stream,
        ]).into()).unwrap();
        let page = &pdf.pages()[0];
        for _ in 0..2 {
            assert!(rasterize_limited(page, None, false, small_limits()).is_none(), "2回目も白紙の成功にならない");
        }
        assert!(rasterize_page(page, None, false).is_some(), "上限内なら同じ文書で描ける");
    }

    /// ストリームのオブジェクト本体。
    fn stream_obj(dict: &str, data: &[u8]) -> Vec<u8> {
        let mut v = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
        v.extend_from_slice(data);
        v.extend_from_slice(b"\nendstream");
        v
    }

    /// 終わらない描画が、期限で打ち切られて失敗になること。同じスレッド・同じ文書でその後も使えること。
    fn assert_times_out(resources: &str, content: &[u8], extra: Vec<Vec<u8>>) {
        let mut objs = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_vec(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << {resources} >> >>").into_bytes(),
            stream_obj("", content),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 6 0 R >>".to_vec(),
            stream_obj("", b"0 0 10 10 re f"),
        ];
        objs.extend(extra);
        let pdf = open_pdf(test_pdf::build(&objs).into()).unwrap();
        let max = Limits { max_time: std::time::Duration::from_millis(200), ..Limits::default() };
        for _ in 0..2 {
            let t = std::time::Instant::now();
            assert!(rasterize_limited(&pdf.pages()[0], None, false, max).is_none());
            // 遅い環境でも落ちないよう、余裕を大きく取る。
            assert!(t.elapsed() < std::time::Duration::from_secs(10), "期限で打ち切られる: {:?}", t.elapsed());
            assert!(rasterize_page(&pdf.pages()[1], None, false).is_some(), "同じ文書の普通のページは描ける");
        }
    }

    #[test]
    fn exponentially_nested_forms_time_out() {
        // 各段が次の段を2回呼ぶ。40段で 2^40 回。
        let mut forms: Vec<Vec<u8>> = (0..40)
            .map(|i| stream_obj(
                &format!("/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << /XObject << /X {} 0 R >> >>", 8 + i),
                b"/X Do /X Do",
            ))
            .collect();
        forms.push(stream_obj("/Type /XObject /Subtype /Form /BBox [0 0 100 100]", b"0 0 1 1 re f"));
        assert_times_out("/XObject << /X 7 0 R >>", b"/X Do", forms);
    }

    #[test]
    fn tiling_pattern_with_endless_copies_times_out() {
        // 1枚が巨大で間隔が狭い模様は、重なりを描くために膨大な回数の繰り返しになる。
        let pattern = stream_obj(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 1000000000 1000000000] /XStep 1 /YStep 1 /Resources << >>",
            b"0 0 1 1 re f",
        );
        assert_times_out("/Pattern << /P 7 0 R >>", b"/Pattern cs /P scn 0 0 100 100 re f", vec![pattern]);
    }

    #[test]
    fn over_limit_pdf_is_not_tried_again_until_it_changes() {
        let mut bytes = b"over_limit_pdf_is_not_tried_again".repeat(1000);
        let runs = std::cell::Cell::new(0);
        let run = |bytes: &[u8], slot, exceeded| {
            skip_known_over_limit(bytes, slot, || {
                runs.set(runs.get() + 1);
                ((), exceeded)
            })
        };
        assert!(run(&bytes, 0, true).is_none());
        assert!(run(&bytes, 0, false).is_none(), "覚えているので実行しない");
        assert_eq!(runs.get(), 1);
        assert!(run(&bytes, 1, false).is_some(), "別のページは影響を受けない");
        assert!(run(&bytes, OPEN_SLOT, false).is_some(), "開く処理も影響を受けない");
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert!(run(&bytes, 0, false).is_some(), "中身が変わったら再挑戦する");
        assert!(run(&bytes, 0, false).is_some(), "上限内のものは毎回実行する");
        assert_eq!(runs.get(), 5);
        // 短いファイルでも範囲外にならない。
        for n in [0, 1, 4095, 4096, 4097, 5000] {
            content_key(&vec![0; n]);
        }
    }

    #[test]
    fn bomb_page_is_remembered_but_other_pages_still_work() {
        let dict = "/Width 60000 /Height 60000 /ColorSpace /DeviceRGB /BitsPerComponent 8";
        let path = write_temp("remembered.pdf", &test_pdf::image_page(dict, &[0; 100], DRAW_SLOW, (100, 100), ""));
        for _ in 0..2 {
            assert!(load_first_page_image(&path).is_none());
        }
        // 同じパスに正常なPDFを置き直したら、すぐサムネが出る。
        std::fs::write(&path, test_pdf::vector_pages(1, 100, 100)).unwrap();
        assert!(load_first_page_image(&path).is_some());
    }

    #[test]
    fn total_counts_each_stream_once() {
        let dict = "/Width 100 /Height 100 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode";
        let data = test_pdf::flate(&[0; 10_000]);
        let max = Limits { max_total_bytes: 15_000, ..small_limits() };
        // 同じ画像を何度描いても1回ぶん。
        assert!(rasterizes(dict, &data, &"q 10 0 0 10 0 0 cm /Im0 Do Q ".repeat(20), max));
        assert!(!rasterizes(dict, &data, DRAW_SLOW, Limits { max_total_bytes: 9_999, ..max }));
    }

    #[test]
    fn images_with_too_many_pixels_fail_the_page() {
        // 中身はほとんど無いのに、寸法だけが巨大な画像。
        let raw = "/Width 60000 /Height 60000 /ColorSpace /DeviceRGB /BitsPerComponent 8";
        for draw in [DRAW, DRAW_SLOW] {
            assert!(!rasterizes(raw, &[0; 100], draw, Limits::default()));
            for (filter, parms) in [("/CCITTFaxDecode", "/DecodeParms << /K -1 /Columns 60000 >>"), ("/FlateDecode", "")] {
                let dict = format!("/Width 60000 /Height 60000 /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter {filter} {parms}");
                assert!(!rasterizes(&dict, &test_pdf::flate(&[0; 100]), draw, Limits::default()));
            }
        }
    }

    #[test]
    fn jpeg_with_huge_header_dimensions() {
        let mut jpeg = test_pdf::jpeg_bytes(64, 64);
        let sof = jpeg.windows(2).position(|w| w == [0xFF, 0xC0] || w == [0xFF, 0xC2]).unwrap();
        jpeg[sof + 5..sof + 9].copy_from_slice(&[0x75, 0x30, 0x75, 0x30]); // 30000×30000
        assert!(!jpeg_within_limits(&jpeg));
        assert!(jpeg_within_limits(&test_pdf::jpeg_bytes(64, 64)));
        assert!(!jpeg_within_limits(b"RIFF....WEBP"), "JPEG以外は既存のデコーダへ渡さない");
        let dict = |n: u32| format!("/Width {n} /Height {n} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode");
        for draw in [DRAW, DRAW_SLOW] {
            assert!(!rasterizes(&dict(30000), &jpeg, draw, Limits::default()));
            // 画像辞書の寸法が正しければ、hayro がヘッダを直して読む。
            assert!(rasterizes(&dict(64), &jpeg, draw, Limits::default()));
        }
    }

    #[test]
    fn panic_while_parsing_is_reported_as_invalid() {
        // resume_unwind はパニックの表示を出さずに巻き戻す（テスト出力を汚さない）。
        let r: Result<(), _> = guard_open(|| std::panic::resume_unwind(Box::new("壊れたPDF")));
        assert_eq!(r, Err(PdfOpenError::Invalid));
        assert_eq!(guard_open(|| Ok(1)), Ok(1));
    }

    fn fixture(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/pdf").join(name)
    }

    #[test]
    fn password_protected_pdf_is_reported_as_encrypted() {
        // ユーザーパスワード付き（Ghostscript で作成、RC4 128bit）。
        let path = fixture("enc_user.pdf");
        assert!(super::super::list_images(&path).is_empty());
        assert_eq!(open_failure(&path), Some(PdfOpenError::Encrypted));
    }

    #[test]
    fn owner_password_only_pdf_opens_normally() {
        // オーナーパスワードだけ（閲覧にパスワード不要）。空パスワードで復号できるので普通に開ける。
        let path = fixture("enc_owner.pdf");
        assert_eq!(super::super::list_images(&path).len(), 1);
        assert_eq!(open_failure(&path), None);
    }

    #[test]
    fn list_can_be_cancelled() {
        let path = write_temp("cancel.pdf", &test_pdf::vector_pages(3, 100, 100));
        let r = super::super::list_images_with_progress(&path, &mut |_| false);
        assert!(r.is_none());
    }

    #[test]
    fn estimate_uses_page_sizes_and_returns_bytes_for_file_cache() {
        let path = write_temp("est.pdf", &test_pdf::vector_pages(4, 595, 842));
        let entries = super::super::list_images(&path);
        // A4 を2倍 → 1190×1684×4 ≒ 8MB/ページ。4ページで約32MB。
        let ok = super::super::estimate_archive_memory(&path, &entries, 64 << 20, (2, 8), 8192, 64 << 20);
        assert_eq!(ok.estimate, ArchiveMemoryEstimate::Ok);
        assert!(matches!(ok.prepared, Some(crate::cache::FileCacheEntry::Raw(_))));
        let over = super::super::estimate_archive_memory(&path, &entries, 16 << 20, (2, 8), 8192, 64 << 20);
        assert_eq!(over.estimate, ArchiveMemoryEstimate::OverBudget);
        // FileCache 予算を超えるファイルはバイト列を持ち帰らない。
        let no_payload = super::super::estimate_archive_memory(&path, &entries, 64 << 20, (2, 8), 8192, 16);
        assert!(no_payload.prepared.is_none());
        assert_eq!(super::super::estimate_file_cache_bytes(&path), std::fs::metadata(&path).unwrap().len());
    }

    // --- 高速経路 ---

    fn page_of(bytes: Vec<u8>) -> Pdf {
        open_pdf(bytes.into()).expect("テスト用PDFが開ける")
    }

    const FULL: &str = "q 200 0 0 300 0 0 cm /Im0 Do Q";

    #[test]
    fn fast_path_returns_jpeg_stream_unchanged() {
        let jpeg = test_pdf::jpeg_bytes(40, 60);
        let pdf = page_of(test_pdf::image_page(
            "/Width 40 /Height 60 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode",
            &jpeg, FULL, (200, 300), ""));
        match extract_full_page_image(&pdf.pages()[0]) {
            Some(FastPageImage::Jpeg(b)) => assert_eq!(b, jpeg, "JPEGは無変換"),
            _ => panic!("JPEGで取れるはず"),
        }
        let img = decode_fast_page(&pdf.pages()[0]).unwrap().to_rgb8();
        assert_eq!((img.width(), img.height()), (40, 60));
        assert!(img.get_pixel(5, 30)[0] > 150 && img.get_pixel(35, 30)[2] > 150, "左が赤・右が青のまま");
    }

    #[test]
    fn fast_path_decodes_flate_rgb_and_gray() {
        let rgb: Vec<u8> = (0..4 * 2).flat_map(|i| [i as u8 * 10, 100, 200]).collect();
        let pdf = page_of(test_pdf::image_page(
            "/Width 4 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode",
            &test_pdf::flate(&rgb), FULL, (200, 300), ""));
        let img = decode_fast_page(&pdf.pages()[0]).unwrap();
        assert_eq!(img.to_rgb8().into_raw(), rgb);

        let gray: Vec<u8> = (0..6).map(|i| i * 40).collect();
        let pdf = page_of(test_pdf::image_page(
            "/Width 3 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &gray, FULL, (200, 300), ""));
        let img = decode_fast_page(&pdf.pages()[0]).unwrap();
        assert!(matches!(img, image::DynamicImage::ImageLuma8(_)));
        assert_eq!(img.to_luma8().into_raw(), gray);
    }

    #[test]
    fn fast_path_accepts_small_scanner_rounding_and_nested_transforms() {
        let jpeg = test_pdf::jpeg_bytes(8, 8);
        let dict = "/Width 8 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /DCTDecode";
        // 1%以内のはみ出し・不足は覆っているとみなす。cm は重ねがけでもよい。
        let content = "q 2 0 0 3 0 0 cm q 100.5 0 0 99.6 -0.3 0 cm /Im0 Do Q Q";
        let pdf = page_of(test_pdf::image_page(dict, &jpeg, content, (200, 300), ""));
        assert!(extract_full_page_image(&pdf.pages()[0]).is_some());
    }

    #[test]
    fn fast_path_falls_back_for_unsupported_pages() {
        let jpeg = test_pdf::jpeg_bytes(8, 8);
        let rgb_dct = "/Width 8 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode";
        let cases: &[(&str, &str, &str, &str)] = &[
            ("画像が半分しか覆わない", rgb_dct, "q 100 0 0 300 0 0 cm /Im0 Do Q", ""),
            ("文字などの演算子がある", rgb_dct, "q 200 0 0 300 0 0 cm /Im0 Do Q BT ET", ""),
            ("同じ画像を2回描く", rgb_dct, "q 200 0 0 300 0 0 cm /Im0 Do /Im0 Do Q", ""),
            ("上下反転", rgb_dct, "q 200 0 0 -300 0 300 cm /Im0 Do Q", ""),
            ("回転", rgb_dct, "q 0 300 -200 0 200 0 cm /Im0 Do Q", ""),
            ("ページに /Rotate", rgb_dct, FULL, "/Rotate 90"),
            ("CMYK", "/Width 8 /Height 8 /ColorSpace /DeviceCMYK /BitsPerComponent 8 /Filter /DCTDecode", FULL, ""),
            ("SMask つき", "/Width 8 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /SMask 5 0 R", FULL, ""),
            ("Decode 配列", "/Width 8 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Decode [1 0 1 0 1 0]", FULL, ""),
            ("JPX", "/Width 8 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /JPXDecode", FULL, ""),
            ("多段フィルタ", "/Width 8 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter [/FlateDecode /DCTDecode]", FULL, ""),
            ("Indexed", "/Width 8 /Height 8 /ColorSpace [/Indexed /DeviceRGB 1 <000000FFFFFF>] /BitsPerComponent 8 /Filter /DCTDecode", FULL, ""),
            ("ImageMask", "/Width 8 /Height 8 /ImageMask true /BitsPerComponent 1 /Filter /DCTDecode", FULL, ""),
        ];
        for (label, dict, content, extra) in cases {
            let pdf = page_of(test_pdf::image_page(dict, &jpeg, content, (200, 300), extra));
            assert!(extract_full_page_image(&pdf.pages()[0]).is_none(), "描画経路へ回すべき: {label}");
        }
        // Flate で 8bit 以外・データ不足も描画経路。
        let one_bit = page_of(test_pdf::image_page(
            "/Width 8 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /FlateDecode",
            &test_pdf::flate(&[0u8; 8]), FULL, (200, 300), ""));
        assert!(extract_full_page_image(&one_bit.pages()[0]).is_none(), "1bit は描画経路");
        let short = page_of(test_pdf::image_page(
            "/Width 8 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode",
            &test_pdf::flate(&[0u8; 10]), FULL, (200, 300), ""));
        assert!(extract_full_page_image(&short.pages()[0]).is_none(), "データ不足は描画経路");
        // ベクターだけのページも描画経路。
        let vector = page_of(test_pdf::vector_pages(1, 200, 300));
        assert!(extract_full_page_image(&vector.pages()[0]).is_none());
    }

    #[test]
    fn fast_path_resolves_icc_and_named_color_spaces() {
        let jpeg = test_pdf::jpeg_bytes(8, 8);
        // ICCBased は /N で成分数を見る。ICC ストリームは中身を使わないのでダミー。
        let icc_pdf = test_pdf::build(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 4 0 R /Resources << /XObject << /Im0 5 0 R >> /ColorSpace << /CS0 [/ICCBased 6 0 R] >> >> >>".to_vec(),
            format!("<< /Length {} >>\nstream\n{FULL}\nendstream", FULL.len()).into_bytes(),
            {
                let mut v = format!("<< /Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /CS0 /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n", jpeg.len()).into_bytes();
                v.extend_from_slice(&jpeg);
                v.extend_from_slice(b"\nendstream");
                v
            },
            b"<< /N 3 /Length 4 >>\nstream\nICC!\nendstream".to_vec(),
        ]);
        let pdf = page_of(icc_pdf);
        assert!(matches!(extract_full_page_image(&pdf.pages()[0]), Some(FastPageImage::Jpeg(_))), "資源名→ICCBased(N=3)は高速経路");
    }

    #[test]
    fn worker_loads_image_pdf_page_through_fast_path() {
        // ワーカーと同じ経路（ディスクから開く→ページ取得→表示用リサイズ）。
        let jpeg = test_pdf::jpeg_bytes(40, 60);
        let path = write_temp("worker.pdf", &test_pdf::image_page(
            "/Width 40 /Height 60 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode",
            &jpeg, FULL, (200, 300), ""));
        let img = crate::cache::decode_full_res_static_page(&path, "0", image::imageops::FilterType::Triangle, 64 << 20, (2, 8), 64 << 20, true)
            .expect("高速経路でページが取れる");
        assert_eq!((img.width(), img.height()), (40, 60));
        assert!(crate::cache::decode_full_res_static_page(&path, "1", image::imageops::FilterType::Triangle, 64 << 20, (2, 8), 64 << 20, true).is_none(), "範囲外のページ");
    }

    /// 手元のPDFの時間を測る（開発用。release で動かす）。
    /// `NEKO_PDF_PROBE=/path/a.pdf cargo test --release pdf_probe -- --ignored --nocapture`
    /// 枠は `NEKO_PDF_PROBE_TARGET=2560x1440`（既定）、ページ数の上限は `NEKO_PDF_PROBE_PAGES`（既定30）。
    /// 「表示まで」は、ワーカーがする仕事（取り出し・デコードか描画。縮小は含まない）。「描画(共有)」は、hayro の
    /// グリフ等のキャッシュをページ間で使い回した場合（今の実装はページごとに作り直す。比較用）。
    #[test]
    #[ignore]
    fn pdf_probe() {
        let Ok(path) = std::env::var("NEKO_PDF_PROBE") else { return };
        let target = std::env::var("NEKO_PDF_PROBE_TARGET").ok()
            .and_then(|v| v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))))
            .unwrap_or((2560u32, 1440u32));
        let limit = std::env::var("NEKO_PDF_PROBE_PAGES").ok().and_then(|v| v.parse().ok()).unwrap_or(30usize);
        let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
        let bytes: Arc<[u8]> = std::fs::read(&path).unwrap().into();
        let t = std::time::Instant::now();
        let pdf = open_pdf(bytes).expect("開ける");
        let pages = pdf.pages();
        println!("開く={:.2}ms ページ数={} 枠={target:?}", ms(t), pages.len());
        let settings = interpreter_settings();
        let shared = hayro::RenderCache::new();
        let (mut fast, mut render, mut render_shared) = (Vec::new(), Vec::new(), Vec::new());
        for page in pages.iter().take(limit) {
            let t = std::time::Instant::now();
            match rasterize_page(page, Some(target), true).expect("ページが取れる") {
                PageRaster::Fast(_) => {
                    fast.push(ms(t));
                    continue;
                }
                PageRaster::Rendered(_) => render.push(ms(t)),
            }
            let scale = render_scale(page.render_dimensions(), Some(target), true, max_pixels());
            let t = std::time::Instant::now();
            let _ = hayro::render(page, &shared, &settings, &hayro::RenderSettings::default(),
                &hayro::PixmapSettings { x_scale: scale, y_scale: scale, bg_color: hayro::vello_cpu::color::palette::css::WHITE });
            render_shared.push(ms(t));
        }
        for (label, mut v) in [("高速経路", fast), ("描画", render), ("描画(共有)", render_shared)] {
            if v.is_empty() { continue; }
            let first = v[0];
            v.sort_by(f64::total_cmp);
            println!("{label}: {}ページ 1枚目={first:.1}ms 中央={:.1}ms 最大={:.1}ms", v.len(), v[v.len() / 2], v[v.len() - 1]);
        }
    }

    // --- 描画経路 ---

    #[test]
    fn render_scale_fits_target_and_respects_caps() {
        // 枠に収まる倍率（拡大もする）。A4(595×842) を 1190×1684 の枠へ → 2倍。
        let s = render_scale((595.0, 842.0), Some((1190, 1684)), true, 1e12);
        assert!((s - 2.0).abs() < 1e-3);
        // 横長の枠では高さで決まる。
        let s = render_scale((100.0, 200.0), Some((1000, 400)), true, 1e12);
        assert!((s - 2.0).abs() < 1e-3);
        // 原寸は NATIVE_SCALE。
        assert!((render_scale((100.0, 100.0), None, true, 1e12) - NATIVE_SCALE).abs() < 1e-4);
        // ピクセル数の上限で縮小（1万pt四方を原寸 → 上限 1MP なら 1000×1000 程度）。
        let s = render_scale((10_000.0, 10_000.0), None, false, 1e6);
        assert!(((10_000.0 * s) - 1000.0).abs() < 1.0);
        // 1辺は u16 に収める（細長いページ）。
        let s = render_scale((100.0, 100_000.0), Some((100_000, 10_000_000)), true, 1e18);
        assert!(100_000.0 * s <= MAX_SIDE);
    }

    #[test]
    fn render_scale_without_fit_uses_native_and_box_as_cap() {
        // 原寸ボタン・追従OFF: 長辺4000の箱でも原寸(2倍)まで。A4 → 1190×1684。
        let s = render_scale((595.0, 842.0), Some((4000, 4000)), false, 1e12);
        assert!((s - NATIVE_SCALE).abs() < 1e-4);
        // 箱が原寸より小さければ箱に収める（サムネ等）。
        let s = render_scale((595.0, 842.0), Some((200, 200)), false, 1e12);
        assert!((842.0 * s - 200.0).abs() < 0.5);
        // 枠に合わせる指定なら箱いっぱいまで拡大する（虫眼鏡）。
        let s = render_scale((595.0, 842.0), Some((4000, 4000)), true, 1e12);
        assert!((842.0 * s - 4000.0).abs() < 0.5);
    }

    #[test]
    fn renders_vector_page_with_white_background() {
        // 200×300pt、(10,10)-(110,110) に青系の矩形。2倍で描くと 400×600px。
        let pdf = page_of(test_pdf::vector_pages(1, 200, 300));
        let img = render_page(&pdf.pages()[0], Some((400, 600)), true).expect("描画できる");
        assert_eq!((img.width(), img.height()), (400, 600));
        assert_eq!(img.get_pixel(390, 10).0, [255, 255, 255, 255], "背景は白・不透明");
        // PDFは下が原点。矩形は画像の下側 (20..220, 380..580) に来る。
        let p = img.get_pixel(100, 500).0;
        assert!(p[2] > 150 && p[0] < 100 && p[3] == 255, "矩形の色 {p:?}");
        assert!(matches!(rasterize_page(&pdf.pages()[0], Some((400, 600)), true), Some(PageRaster::Rendered(_))));
    }

    #[test]
    fn render_downscales_when_over_pixel_cap() {
        let pdf = page_of(test_pdf::vector_pages(1, 1000, 1000));
        let scale = render_scale(pdf.pages()[0].render_dimensions(), Some((20_000, 20_000)), true, 4e6);
        let img = render_page(&pdf.pages()[0], None, true).unwrap();
        // 既定の上限（32MP）以内。
        assert!((img.width() as u64 * img.height() as u64) <= DEFAULT_MAX_MEGAPIXELS as u64 * 1_000_000);
        assert!((1000.0 * scale - 2000.0).abs() < 1.0, "上限 4MP なら 2000px 四方");
    }

    #[test]
    fn page_with_garbage_content_still_renders_without_panic() {
        // 演算子として解釈できない中身。hayro は読み飛ばして白紙を描く（パニックしない）。
        let content = "q 1 0 0 cm ) ( ] [ /Nope Do BT ET Q 99999999999999999999 w";
        let jpeg = test_pdf::jpeg_bytes(8, 8);
        let pdf = page_of(test_pdf::image_page("/Width 8 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode", &jpeg, content, (100, 100), ""));
        assert!(rasterize_page(&pdf.pages()[0], Some((100, 100)), true).is_some());
    }

    #[test]
    fn corrupt_jpeg_in_fast_path_falls_back_to_render() {
        // 条件は高速経路だが JPEG が壊れている → デコード失敗で描画経路へ（hayro も描けなければ白紙）。
        let pdf = page_of(test_pdf::image_page(
            "/Width 8 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode",
            b"not a jpeg", FULL, (200, 300), ""));
        assert!(matches!(rasterize_page(&pdf.pages()[0], Some((200, 300)), true), Some(PageRaster::Rendered(_))));
    }

    #[test]
    fn worker_renders_vector_pdf_page() {
        let path = write_temp("worker_vec.pdf", &test_pdf::vector_pages(2, 200, 300));
        let img = crate::cache::decode_full_res_static_page(&path, "1", image::imageops::FilterType::Triangle, 64 << 20, (2, 8), 64 << 20, true)
            .expect("描画経路でページが取れる");
        // 原寸（表示サイズ指定なし）は NATIVE_SCALE 倍。
        assert_eq!((img.width(), img.height()), (400, 600));
    }

    #[test]
    fn shared_read_reuses_live_bytes() {
        let path = write_temp("shared.pdf", &test_pdf::vector_pages(1, 100, 100));
        let a = read_shared(&path).unwrap();
        let b = read_shared(&path).unwrap();
        assert!(Arc::ptr_eq(&a, &b), "保持者がいる間は同じバイト列を共有");
        // 使い終わったら本体を手放す（控えの弱参照がファイル全体のメモリを引き止めない）。
        let body = a.0.clone();
        let shell = Arc::downgrade(&a);
        drop((a, b));
        assert!(shell.upgrade().is_none());
        assert_eq!((Arc::strong_count(&body), Arc::weak_count(&body)), (1, 0), "本体への参照が残っていない");
    }

    /// 黒っぽい画素（文字が描かれた印）の数。
    fn dark_pixels(img: &image::RgbaImage) -> usize {
        img.pixels().filter(|p| p[0] < 128 && p[1] < 128 && p[2] < 128).count()
    }

    #[test]
    fn renders_non_embedded_standard_font_text() {
        let pdf = page_of(test_pdf::text_page(
            &["<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"],
            "BT /F1 48 Tf 10 30 Td (Hello) Tj ET"));
        let img = render_page(&pdf.pages()[0], Some((600, 200)), true).unwrap();
        assert!(dark_pixels(&img) > 500, "欧文の非埋め込みフォントは同梱の代替書体で描ける");
    }

    /// 埋め込みなしの日本語CIDフォント（Adobe-Japan1 / UniJIS-UCS2-H）。システムのCJKフォントで描く。
    /// CJKフォントの無い環境（CI等）では描けないので、フォントが見つかるときだけ検査する。
    #[test]
    fn renders_non_embedded_japanese_cid_font_with_system_font() {
        if crate::japanese_font_data().is_none() {
            eprintln!("システムのCJKフォントが無いので省略");
            return;
        }
        let fonts = [
            "<< /Type /Font /Subtype /Type0 /BaseFont /KozMinPr6N-Regular /Encoding /UniJIS-UCS2-H /DescendantFonts [6 0 R] >>",
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /KozMinPr6N-Regular /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 6 >> /FontDescriptor 7 0 R /DW 1000 >>",
            "<< /Type /FontDescriptor /FontName /KozMinPr6N-Regular /Flags 6 /FontBBox [0 -200 1000 900] /ItalicAngle 0 /Ascent 880 /Descent -120 /CapHeight 700 /StemV 80 >>",
        ];
        // 「日本語」(U+65E5 U+672C U+8A9E) を UCS-2 で。
        let pdf = page_of(test_pdf::text_page(&fonts, "BT /F1 60 Tf 10 25 Td <65E5672C8A9E> Tj ET"));
        let img = render_page(&pdf.pages()[0], Some((600, 200)), true).unwrap();
        assert!(dark_pixels(&img) > 1000, "日本語の文字が描かれている（黒画素 {}）", dark_pixels(&img));
        // 比較: hayro の既定設定（CJKの代替なし＝欧文書体に置き換わる）では、ほとんど描けない。
        let page = &pdf.pages()[0];
        let cache = hayro::RenderCache::new();
        let px = hayro::render(page, &cache, &hayro::hayro_interpret::InterpreterSettings::default(), &hayro::RenderSettings::default(),
            &hayro::PixmapSettings { x_scale: 2.0, y_scale: 2.0, bg_color: hayro::vello_cpu::color::palette::css::WHITE });
        let (w, h) = (px.width() as u32, px.height() as u32);
        let plain = image::RgbaImage::from_raw(w, h, px.take_rgba8(hayro::vello_cpu::peniko::ImageAlphaType::AlphaPremultiplied)).unwrap();
        assert!(dark_pixels(&plain) * 3 < dark_pixels(&img), "代替なし {} / 代替あり {}", dark_pixels(&plain), dark_pixels(&img));
        if let Ok(dir) = std::env::var("NEKO_PDF_DUMP") {
            img.save(std::path::Path::new(&dir).join("ja_cid_with_system_font.png")).unwrap();
            plain.save(std::path::Path::new(&dir).join("ja_cid_default.png")).unwrap();
        }
    }

    // --- サムネイル・フィンガープリント ---

    #[test]
    fn thumbnail_uses_first_page_via_fast_path_or_render() {
        // 1ページ目が全面JPEG → 高速経路（JPEGの寸法そのまま）。
        let jpeg = test_pdf::jpeg_bytes(40, 60);
        let img_pdf = write_temp("thumb_img.pdf", &test_pdf::image_page(
            "/Width 40 /Height 60 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode",
            &jpeg, FULL, (200, 300), ""));
        let t = super::super::load_first_image(&img_pdf).expect("サムネ元が取れる");
        assert_eq!((t.width(), t.height()), (40, 60));
        // ベクター → 描画。原寸(2倍)基準で長辺 THUMB_SOURCE_EDGE まで。
        let vec_small = write_temp("thumb_vec_small.pdf", &test_pdf::vector_pages(3, 200, 300));
        let t = super::super::load_first_image(&vec_small).unwrap();
        assert_eq!((t.width(), t.height()), (400, 600));
        let vec_a4 = write_temp("thumb_vec_a4.pdf", &test_pdf::vector_pages(1, 595, 842));
        let t = super::super::load_first_image(&vec_a4).unwrap();
        assert_eq!(t.height(), THUMB_SOURCE_EDGE);
        // 壊れた・暗号化PDFはサムネなし。
        let broken = write_temp("thumb_broken.pdf", b"%PDF-1.7 broken");
        assert!(super::super::load_first_image(&broken).is_none());
        assert!(super::super::load_first_image(&fixture("enc_user.pdf")).is_none());
    }

    #[test]
    fn fingerprint_works_for_pdf_unchanged() {
        // FP は形式に依存しない（サイズ＋5か所の窓のSHA-256）。PDFでもそのまま使え、中身が変われば変わる。
        let a = write_temp("fp_a.pdf", &test_pdf::vector_pages(2, 200, 300));
        let b = write_temp("fp_b.pdf", &test_pdf::vector_pages(2, 200, 300));
        let c = write_temp("fp_c.pdf", &test_pdf::vector_pages(3, 200, 300));
        let fa = crate::file_identity::compute_fp(&a).unwrap().unwrap();
        assert_eq!(fa, crate::file_identity::compute_fp(&b).unwrap().unwrap(), "同じ内容は同じFP（パスに依らない）");
        assert_ne!(fa, crate::file_identity::compute_fp(&c).unwrap().unwrap(), "内容が違えば別FP");
    }

    // --- 文書情報 ---

    #[test]
    fn decodes_pdf_text_strings() {
        assert_eq!(decode_pdf_text(b"Hello"), "Hello");
        // UTF-16BE（BOM付き）: 「日本語」
        assert_eq!(decode_pdf_text(&[0xFE, 0xFF, 0x65, 0xE5, 0x67, 0x2C, 0x8A, 0x9E]), "日本語");
        // UTF-16LE（BOM付き・仕様外）
        assert_eq!(decode_pdf_text(&[0xFF, 0xFE, 0xE5, 0x65]), "日");
        // UTF-8（BOM付き・BOMなし）
        assert_eq!(decode_pdf_text("\u{FEFF}題名".as_bytes()), "題名");
        assert_eq!(decode_pdf_text("題名".as_bytes()), "題名");
        // PDFDocEncoding: 0x84=em dash, 0x92=™, 0xE9=é(Latin-1と同じ)
        assert_eq!(decode_pdf_text(&[b'A', 0x84, b'B', 0x92, 0xE9]), "A\u{2014}B\u{2122}\u{e9}");
        // 制御文字は落とし、前後の空白も落とす。
        assert_eq!(decode_pdf_text(b"  a\x07b  "), "ab");
    }

    #[test]
    fn reads_info_dictionary() {
        // Info辞書を6番目のオブジェクトとして持つPDF。
        let objs: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [4 0 R 5 0 R] /Count 2 >>".to_vec(),
            b"<< /Length 0 >>\nstream\n\nendstream".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 3 0 R >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 3 0 R >>".to_vec(),
            b"<< /Title <FEFF65E5672C8A9E> /Author (Neko) /Keywords () /CreationDate (D:20260102030405+09'00') /Producer (gen\\(x\\)) >>".to_vec(),
        ];
        let bytes = test_pdf::build(&objs);
        // build は /Info を付けないので trailer を書き換える。
        let s = String::from_utf8_lossy(&bytes).replace("/Root 1 0 R >>", "/Root 1 0 R /Info 6 0 R >>");
        let path = write_temp("info.pdf", s.as_bytes());
        let info = read_info(&path).unwrap();
        assert_eq!(info.page_count, 2);
        assert_eq!(info.version, "1.7");
        assert_eq!(info.get(PdfInfoField::Title), Some("日本語"));
        assert_eq!(info.get(PdfInfoField::Author), Some("Neko"));
        assert_eq!(info.get(PdfInfoField::Keywords), None, "空の項目は持たない");
        assert_eq!(info.get(PdfInfoField::Producer), Some("gen(x)"));
        assert_eq!(info.get(PdfInfoField::Created), Some("2026-01-02 03:04:05 (+09:00)"));
        // Info辞書なし・暗号化
        assert!(read_info(&write_temp("noinfo.pdf", &test_pdf::vector_pages(1, 100, 100))).unwrap().fields.is_empty());
        assert_eq!(read_info(&fixture("enc_user.pdf")), Err(PdfOpenError::Encrypted));
    }

    /// フォントを埋め込んだ日本語PDF（pango/cairo で作成。Noto Sans CJK JP のサブセット）。
    /// システムのフォントに頼らず描けることを、代替なしの既定設定で確かめる。
    #[test]
    fn renders_embedded_japanese_font_without_system_font() {
        let bytes: Arc<[u8]> = std::fs::read(fixture("ja_embedded.pdf")).unwrap().into();
        let pdf = open_pdf(bytes).unwrap();
        let page = &pdf.pages()[0];
        let cache = hayro::RenderCache::new();
        let scale = render_scale(page.render_dimensions(), None, false, max_pixels());
        let px = hayro::render(page, &cache, &hayro::hayro_interpret::InterpreterSettings::default(), &hayro::RenderSettings::default(),
            &hayro::PixmapSettings { x_scale: scale, y_scale: scale, bg_color: hayro::vello_cpu::color::palette::css::WHITE });
        let (w, h) = (px.width() as u32, px.height() as u32);
        let plain = image::RgbaImage::from_raw(w, h, px.take_rgba8(hayro::vello_cpu::peniko::ImageAlphaType::AlphaPremultiplied)).unwrap();
        let ours = render_page(page, None, false).unwrap();
        assert!(dark_pixels(&plain) > 1000, "埋め込みフォントで描けている（黒画素 {}）", dark_pixels(&plain));
        assert!(ours == plain, "埋め込みがあれば、代替フォントの設定は結果に影響しない");
        if let Ok(dir) = std::env::var("NEKO_PDF_DUMP") {
            ours.save(std::path::Path::new(&dir).join("ja_embedded.png")).unwrap();
        }
    }
}

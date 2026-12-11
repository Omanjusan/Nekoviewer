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

use hayro::hayro_syntax::{LoadPdfError, Pdf, PdfData};

use super::progress::{ArchiveOpenProgress, ProgressCallback};
use super::{ArchiveMemoryCheck, ArchiveMemoryEstimate, ImageEntry};

/// 見積もり用の描画倍率（PDFの1pt＝1/72インチに対する倍率。2.0＝144dpi相当）。実際の描画は表示サイズ基準で
/// 決まるので、ここは「一般的な画面に全体表示したときの大きさ」の目安。A4で約1190×1684px。
const ESTIMATE_SCALE: f32 = 2.0;

/// PDFのバイト列を hayro に渡すための薄い包み。`PdfData` は `Arc<T>`（T は Sized）からしか作れないので、
/// FileCache と共有している `Arc<[u8]>` をこの型に包んでコピーなしで渡す。
struct SharedBytes(Arc<[u8]>);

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
    let data: PdfData = Arc::new(SharedBytes(bytes)).into();
    match Pdf::new(data) {
        Ok(pdf) => Ok(pdf),
        Err(LoadPdfError::Decryption(_)) => Err(PdfOpenError::Encrypted),
        Err(LoadPdfError::Invalid) => Err(PdfOpenError::Invalid),
    }
}

/// ファイルを読んでPDFを開く。読めない場合も `Invalid`。
fn open_pdf_path(path: &Path) -> Result<(Arc<[u8]>, Pdf), PdfOpenError> {
    let bytes: Arc<[u8]> = std::fs::read(path).map_err(|_| PdfOpenError::Invalid)?.into();
    let pdf = open_pdf(bytes.clone())?;
    Ok((bytes, pdf))
}

/// 開けなかったPDFの理由を調べ直す（一覧が空だったときのトースト用。失敗時だけ呼ぶので読み直しは許容）。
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
}

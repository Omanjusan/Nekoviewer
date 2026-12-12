//! TAR/CBT バックエンド。raw tar と gzip 圧縮(tar.gz/tgz)に対応する。
//! tar は中央ディレクトリを持たない逐次ストリームでランダムアクセスできないため、
//! 7z と同じく「開いた時点で全画像を一括展開してマップに保持する」ソリッド扱いとする。

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use super::decode::decode_image;
use super::detect::is_image_entry_raw;
use super::{ArchiveMemoryEstimate, ArchiveOpenProgress, EntryEstimate, ImageEntry, ProgressCallback};

/// tar ファイルを開き、圧縮されていれば透過的に解凍したリーダを返す。
/// 先頭マジックで gzip(tar.gz/tgz) / zstd(tar.zst/tzst) を判定し、raw tar はそのまま返す。
///
/// zstd は純 Rust の `ruzstd`（C 依存なし）で解凍するため単一 musl 配布と両立する。
/// 未実装の追加圧縮:
///   - `tar-xz`  : 先頭 `FD 37 7A 58 5A 00` を見て liblzma デコーダで包む
///     （liblzma は C 依存を引き込むため、対応 dep とデコード経路は feature 有効時のみ追加する）。
fn open_reader(path: &Path) -> Option<Box<dyn Read>> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut magic = [0u8; 4];
    let n = file.read(&mut magic).ok()?;
    file.seek(SeekFrom::Start(0)).ok()?;
    if n >= 2 && magic[..2] == [0x1F, 0x8B] {
        return Some(Box::new(flate2::read::GzDecoder::new(file)));
    }
    #[cfg(feature = "tar-zstd")]
    if n >= 4 && magic == [0x28, 0xB5, 0x2F, 0xFD] {
        let decoder = ruzstd::decoding::StreamingDecoder::new(file).ok()?;
        return Some(Box::new(decoder));
    }
    Some(Box::new(file))
}

/// tar のヘッダを順に読み、画像エントリを一覧化する。進捗通知版。
/// tar は中央ディレクトリを持たないため全体を走査する（gzip の場合は解凍を伴う）。
/// 全件数を事前に確定できない（圧縮tarを二度読みするのも高コスト）ため、
/// 常に`ArchiveOpenProgress::Indeterminate`を通知する（キャンセル判定のみ利用）。
pub(crate) fn list_images_tar_with_progress(path: &Path, on_progress: &mut ProgressCallback) -> Option<Vec<ImageEntry>> {
    let Some(reader) = open_reader(path) else {
        return Some(Vec::new());
    };
    let mut archive = tar::Archive::new(reader);
    let Ok(entries) = archive.entries() else {
        return Some(Vec::new());
    };

    let mut pairs: Vec<(String, String, u64)> = Vec::new();
    for entry in entries {
        if !on_progress(ArchiveOpenProgress::Indeterminate) {
            return None;
        }
        let Ok(entry) = entry else { continue };
        if entry.header().entry_type().is_dir() {
            continue;
        }
        let name_bytes = entry.path_bytes().into_owned();
        if !is_image_entry_raw(&name_bytes) {
            continue;
        }
        let name = String::from_utf8_lossy(&name_bytes).into_owned();
        let date_key = entry.header().mtime().map_or(0, super::unix_secs_to_date_key);
        pairs.push((name.clone(), name, date_key));
    }

    Some(super::finalize_entries(pairs))
}

/// 画像エントリの展開後合計サイズをtarヘッダのみから求める。
/// エントリのデータ本体は読み込まない（イテレータが読み飛ばす）ため省メモリ。
/// 圧縮tar(gz/zst)はストリーム解凍を伴うがバッファは使い捨てで、メモリは膨らまない。
/// FileCache(Extracted)に載る量の事前見積もりに使う。読めない場合は0。
pub(crate) fn sum_image_entry_sizes_tar(path: &Path) -> u64 {
    let Some(reader) = open_reader(path) else {
        return 0;
    };
    let mut archive = tar::Archive::new(reader);
    let Ok(entries) = archive.entries() else {
        return 0;
    };
    entries
        .filter_map(|e| e.ok())
        .filter(|e| {
            !e.header().entry_type().is_dir() && is_image_entry_raw(&e.path_bytes())
        })
        .map(|e| e.size())
        // 偽装された巨大なサイズで桁があふれて、小さい合計に化けないようにする。
        .fold(0, u64::saturating_add)
}

/// tar(raw/gzip)を開き、画像エントリを一括展開して `entry_name -> 生バイト列` の対応表を返す。
/// 以降のページ送りはこの表を引くだけで済み、再展開は発生しない（7z と同じ方式）。
pub fn extract_all_images_tar<R: Read>(source: R) -> HashMap<String, Vec<u8>> {
    let mut archive = tar::Archive::new(source);
    let mut out = HashMap::new();
    let Ok(entries) = archive.entries() else {
        return out;
    };
    for entry in entries {
        let Ok(mut entry) = entry else { continue };
        if entry.header().entry_type().is_dir() {
            continue;
        }
        let name_bytes = entry.path_bytes().into_owned();
        if !is_image_entry_raw(&name_bytes) {
            continue;
        }
        let name = String::from_utf8_lossy(&name_bytes).into_owned();
        let declared = entry.size();
        if let Some(buf) = super::read_entry_capped(&mut entry, declared) {
            out.insert(name, buf);
        }
    }
    out
}

/// tar（raw/gzip ほか）の全ファイル（ディレクトリを除く）を、格納順に1回だけ読む。`f(名前, 中身)`。
/// 名前は `extract_all_images_tar` の表のキーと同じ。開けなければ false。
/// 詳細モードが、画像の表とメタを同時に拾うのに使う（`meta::read_solid_bundle`）。
pub(crate) fn for_each_file_tar(path: &Path, f: &mut dyn FnMut(&str, &mut dyn Read)) -> bool {
    let Some(reader) = open_reader(path) else {
        return false;
    };
    let mut archive = tar::Archive::new(reader);
    let Ok(entries) = archive.entries() else {
        return false;
    };
    for entry in entries {
        let Ok(mut entry) = entry else { continue };
        if entry.header().entry_type().is_dir() {
            continue;
        }
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        f(&name, &mut entry);
    }
    true
}

/// ディスク上の tar ファイル(raw/gzip)を開いて `extract_all_images_tar` を実行する
pub fn extract_all_images_tar_path(path: &Path) -> HashMap<String, Vec<u8>> {
    let Some(reader) = open_reader(path) else {
        return HashMap::new();
    };
    extract_all_images_tar(reader)
}

/// tar の先頭画像1枚をデコードして返す（サムネイル用）。
/// 逐次ストリームを走査し、最初にデコード成功した画像を採用する。
pub(crate) fn load_first_image_tar(path: &Path) -> Option<image::DynamicImage> {
    let reader = open_reader(path)?;
    let mut archive = tar::Archive::new(reader);
    let entries = archive.entries().ok()?;
    for entry in entries {
        let Ok(mut entry) = entry else { continue };
        if entry.header().entry_type().is_dir() {
            continue;
        }
        let name_bytes = entry.path_bytes().into_owned();
        if !is_image_entry_raw(&name_bytes) {
            continue;
        }
        let declared = entry.size();
        if let Some(buf) = super::read_entry_capped(&mut entry, declared) {
            if let Some(img) = decode_image(&buf) {
                return Some(img);
            }
        }
    }
    None
}

/// tar版のメモリ見積もり。7z同様、まずヘッダのみの軽量チェックとして「画像エントリの
/// 展開後合計 > FileCache予算」なら展開せずに即OverBudget。通過したら一括展開して
/// 「最悪の連続先読みウィンドウ合計」で同時常駐を判定する。
/// 判定Okなら展開結果を `prepared` で持ち帰り、FileCacheに流用して二重展開を避ける。
pub(crate) fn estimate_archive_memory_tar(
    path: &Path,
    entries: &[ImageEntry],
    budget_bytes: usize,
    ring_bounds: (usize, usize),
    max_decode_edge: u32,
    file_budget_bytes: usize,
) -> super::ArchiveMemoryCheck {
    if sum_image_entry_sizes_tar(path) > file_budget_bytes as u64 {
        return super::ArchiveMemoryCheck::without_payload(ArchiveMemoryEstimate::OverBudget);
    }

    let map = extract_all_images_tar_path(path);
    if map.is_empty() {
        return super::ArchiveMemoryCheck::without_payload(ArchiveMemoryEstimate::Ok);
    }

    let mut per_entry: Vec<usize> = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(buf) = map.get(&entry.entry_name) else { per_entry.push(0); continue };
        match super::estimate_bytes_for_entry(buf, &entry.display_name, budget_bytes, ring_bounds, max_decode_edge) {
            Some(EntryEstimate::OverBudget) => {
                return super::ArchiveMemoryCheck::without_payload(ArchiveMemoryEstimate::OverBudget);
            }
            Some(EntryEstimate::Bytes(n)) => per_entry.push(n),
            None => per_entry.push(0), // 読み込み/デコード失敗エントリは合計から除外
        }
    }
    let worst = super::worst_window_total(&per_entry, crate::cache::PREFETCH_WINDOW);
    if worst > budget_bytes {
        super::ArchiveMemoryCheck::without_payload(ArchiveMemoryEstimate::OverBudget)
    } else {
        super::ArchiveMemoryCheck {
            estimate: ArchiveMemoryEstimate::Ok,
            prepared: Some(crate::cache::FileCacheEntry::Extracted(std::sync::Arc::new(map))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const MB: usize = 1024 * 1024;
    const TEST_RING_BOUNDS: (usize, usize) = (4, 32);

    fn encode_png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::new(w, h);
        let mut buf = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .unwrap();
        buf
    }

    /// 指定寸法のPNGエントリを tar ストリームとして `w` に書き出す。
    fn write_tar_entries(w: &mut dyn Write, dims: &[(u32, u32)]) {
        let mut builder = tar::Builder::new(w);
        for (i, (width, height)) in dims.iter().enumerate() {
            let data = encode_png(*width, *height);
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, format!("page{:03}.png", i + 1), data.as_slice())
                .unwrap();
        }
        builder.finish().unwrap();
    }

    /// テスト用の一意な temp パスを組み立てる。
    fn temp_path(ext: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        std::env::temp_dir().join(format!("nekoviewer_test_tar_{}_{n}.{ext}", std::process::id()))
    }

    /// 指定寸法のPNGを格納した tar を組み立てる（gzip=true なら tar.gz）。
    fn build_tar(dims: &[(u32, u32)], gzip: bool) -> std::path::PathBuf {
        let ext = if gzip { "tar.gz" } else { "tar" };
        let path = temp_path(ext);
        let file = std::fs::File::create(&path).unwrap();
        if gzip {
            let mut enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            write_tar_entries(&mut enc, dims);
            enc.finish().unwrap();
        } else {
            let mut file = file;
            write_tar_entries(&mut file, dims);
        }
        path
    }

    /// 指定寸法のPNGを格納した tar.zst を組み立てる（ruzstd で純Rust圧縮）。
    #[cfg(feature = "tar-zstd")]
    fn build_tar_zst(dims: &[(u32, u32)]) -> std::path::PathBuf {
        let path = temp_path("tar.zst");
        let mut raw = Vec::new();
        write_tar_entries(&mut raw, dims);
        let compressed = ruzstd::encoding::compress_to_vec(
            raw.as_slice(),
            ruzstd::encoding::CompressionLevel::Fastest,
        );
        std::fs::write(&path, compressed).unwrap();
        path
    }

    /// ヘッダに書かれたサイズだけが巨大で、中身がほとんど無い tar。
    fn build_forged_tar(sizes: &[u64]) -> std::path::PathBuf {
        let path = temp_path("tar");
        let mut out = Vec::new();
        for (i, size) in sizes.iter().enumerate() {
            let mut header = tar::Header::new_gnu();
            header.set_path(format!("page{i}.png")).unwrap();
            header.set_size(*size);
            header.set_cksum();
            out.extend_from_slice(header.as_bytes());
        }
        out.extend_from_slice(&[0; 1024]);
        std::fs::write(&path, out).unwrap();
        path
    }

    #[test]
    fn forged_sizes_do_not_allocate_memory() {
        // 以前は自称サイズのままメモリを確保しようとして、プロセスごと異常終了していた。
        for size in [1 << 45, 1 << 62, super::super::MAX_ENTRY_BYTES + 1, super::super::MAX_ENTRY_BYTES] {
            let path = build_forged_tar(&[size]);
            assert!(load_first_image_tar(&path).is_none());
            // 途中で切れた tar なので短い中身が返ることはあるが、実際にある分（末尾の1024バイト）しか持たない。
            let held = |m: std::collections::HashMap<String, Vec<u8>>| m.values().map(Vec::len).sum::<usize>();
            assert!(held(extract_all_images_tar_path(&path)) <= 1024);
            assert!(super::super::meta::read_solid_bundle(&path, u64::MAX).is_none_or(|(_, m)| m.is_none_or(|m| held(m) <= 1024)));
            assert_eq!(sum_image_entry_sizes_tar(&path), size);
            std::fs::remove_file(&path).unwrap();
        }
        // 合計が桁あふれして、予算内に見えることもない。
        let path = build_forged_tar(&[u64::MAX - 1023]);
        assert!(sum_image_entry_sizes_tar(&path) > 1 << 40);
        std::fs::remove_file(&path).unwrap();
    }

    /// 60KBほどの1ブロックが数GBに膨らむ zstd（RUSTSEC-2026-0344。ruzstd 0.9.1 で修正）。古い版に戻すと、
    /// 4GB近いメモリと10秒以上の時間を使う。
    #[cfg(feature = "tar-zstd")]
    #[test]
    fn zstd_block_bomb_is_rejected() {
        const SEQUENCES: usize = 30_000;
        let block = |last: u32, kind: u32, len: usize| (last | kind << 1 | (len as u32) << 3).to_le_bytes()[..3].to_vec();
        // 1バイトのリテラルと、「約13万バイトのコピー」の繰り返し。
        let mut body = vec![0x09, 0x41, 0x80 + (SEQUENCES >> 8) as u8, SEQUENCES as u8, 0x54, 0, 0, 52];
        body.resize(body.len() + SEQUENCES * 2, 0xFF);
        body.push(0x01);
        let mut zst = vec![0x28, 0xB5, 0x2F, 0xFD, 0x00, 0x58];
        zst.extend(block(0, 0, 16));
        zst.extend_from_slice(b"001.png\0\0\0\0\0\0\0\0\0");
        zst.extend(block(1, 2, body.len()));
        zst.extend(body);

        let mut decoder = ruzstd::decoding::StreamingDecoder::new(zst.as_slice()).unwrap();
        let read = std::io::copy(&mut (&mut decoder).take(1 << 20), &mut std::io::sink());
        assert!(read.is_err(), "ブロックの上限を超えるデータはエラーになる: {read:?}");
        let path = temp_path("tar.zst");
        std::fs::write(&path, zst).unwrap();
        assert!(load_first_image_tar(&path).is_none());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn tar_raw_list_and_extract() {
        let path = build_tar(&[(10, 10), (12, 12), (8, 8)], false);
        assert_eq!(super::super::detect_format(&path), super::super::ArchiveFormat::Tar);

        let entries = list_images_tar_with_progress(&path, &mut |_| true).unwrap();
        assert_eq!(entries.len(), 3, "tarの画像エントリ数が想定と異なる");
        let names: Vec<&str> = entries.iter().map(|e| e.display_name.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted, "display_name がソートされていない");

        let map = extract_all_images_tar_path(&path);
        assert_eq!(map.len(), 3, "一括展開後のエントリ数が一覧と一致しない");
        for e in &entries {
            let buf = map.get(&e.entry_name).expect("展開済みマップにエントリが無い");
            assert!(decode_image(buf).is_some(), "{} のデコードに失敗", e.display_name);
        }
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn tar_gzip_list_extract_and_first_image() {
        let path = build_tar(&[(16, 16), (10, 10)], true);
        assert_eq!(super::super::detect_format(&path), super::super::ArchiveFormat::Tar);

        let entries = list_images_tar_with_progress(&path, &mut |_| true).unwrap();
        assert_eq!(entries.len(), 2, "tar.gzの画像エントリ数が想定と異なる");

        let map = extract_all_images_tar_path(&path);
        assert_eq!(map.len(), 2);

        assert!(load_first_image_tar(&path).is_some(), "tar.gzの先頭画像の読み込みに失敗");
        std::fs::remove_file(&path).ok();
    }

    #[cfg(feature = "tar-zstd")]
    #[test]
    fn tar_zst_list_extract_and_first_image() {
        let path = build_tar_zst(&[(16, 16), (10, 10), (8, 8)]);
        assert_eq!(super::super::detect_format(&path), super::super::ArchiveFormat::Tar);

        let entries = list_images_tar_with_progress(&path, &mut |_| true).unwrap();
        assert_eq!(entries.len(), 3, "tar.zstの画像エントリ数が想定と異なる");

        let map = extract_all_images_tar_path(&path);
        assert_eq!(map.len(), 3, "tar.zst一括展開後のエントリ数が一覧と一致しない");
        for e in &entries {
            let buf = map.get(&e.entry_name).expect("展開済みマップにエントリが無い");
            assert!(decode_image(buf).is_some(), "{} のデコードに失敗", e.display_name);
        }

        assert!(load_first_image_tar(&path).is_some(), "tar.zstの先頭画像の読み込みに失敗");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn tar_estimate_within_and_over_budget() {
        // 10x10 RGBA = 400byte/枚 × 3 = 1200byte。10MB予算なら収まる。
        let path = build_tar(&[(10, 10), (10, 10), (10, 10)], false);
        let entries = list_images_tar_with_progress(&path, &mut |_| true).unwrap();
        let check = estimate_archive_memory_tar(&path, &entries, 10 * MB, TEST_RING_BOUNDS, 1920, 100 * MB);
        assert_eq!(check.estimate, ArchiveMemoryEstimate::Ok);
        assert!(check.prepared.is_some(), "判定Okなら展開結果をFileCache流用向けに持ち帰るべき");
        // 1枚(400byte)未満の予算 → 単体超過で OverBudget
        let check = estimate_archive_memory_tar(&path, &entries, 100, TEST_RING_BOUNDS, 1920, 100 * MB);
        assert_eq!(check.estimate, ArchiveMemoryEstimate::OverBudget);
        assert!(check.prepared.is_none());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn tar_file_budget_gate_blocks_without_extraction() {
        // 画像エントリの展開後合計(PNGファイルサイズ合計)がFileCache予算を超えるなら
        // ページ判定に関係なく即OverBudget。
        let path = build_tar(&[(10, 10), (10, 10), (10, 10)], false);
        let entries = list_images_tar_with_progress(&path, &mut |_| true).unwrap();
        let sum = sum_image_entry_sizes_tar(&path);
        assert!(sum > 0, "メタデータから展開後合計が取れるはず");
        let check = estimate_archive_memory_tar(&path, &entries, 10 * MB, TEST_RING_BOUNDS, 1920, (sum - 1) as usize);
        assert_eq!(check.estimate, ArchiveMemoryEstimate::OverBudget);
        assert!(check.prepared.is_none());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn tar_sum_image_entry_sizes_matches_extracted() {
        // ヘッダのみの合計が、実際に展開したバイト数合計と一致することを確認する。
        let path = build_tar(&[(16, 16), (10, 10)], false);
        let sum = sum_image_entry_sizes_tar(&path);
        let map = extract_all_images_tar_path(&path);
        let extracted: u64 = map.values().map(|v| v.len() as u64).sum();
        assert_eq!(sum, extracted);
        std::fs::remove_file(&path).ok();
    }
}

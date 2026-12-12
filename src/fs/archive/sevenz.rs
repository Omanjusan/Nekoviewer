//! 7z/CB7 バックエンド。ソリッド圧縮のため一括展開してエントリマップを返す方式を採る。

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::Path;

use super::decode::decode_image;
use super::detect::is_image_entry_raw;
use super::{ArchiveMemoryEstimate, ArchiveOpenProgress, EntryEstimate, ImageEntry, ProgressCallback};

/// 7z のヘッダ(ファイル一覧・メタデータ)のみを読み、画像エントリを一覧化する。進捗通知版。
/// データストリームの展開は行わない。エントリ数はヘッダ読み込み時点(`archive.files.len()`)で
/// 確定するため`ArchiveOpenProgress::Determinate`で件数ベースの進捗を通知できる。
pub(crate) fn list_images_7z_with_progress(path: &Path, on_progress: &mut ProgressCallback) -> Option<Vec<ImageEntry>> {
    let Ok(archive) = sevenz_rust2::Archive::open(path) else {
        return Some(Vec::new());
    };

    let total = archive.files.len();
    let mut pairs: Vec<(String, String, u64)> = Vec::new();
    for (i, entry) in archive.files.iter().enumerate() {
        if !on_progress(ArchiveOpenProgress::Determinate { current: i, total }) {
            return None;
        }
        if entry.is_directory || !entry.has_stream {
            continue;
        }
        if !is_image_entry_raw(entry.name.as_bytes()) {
            continue;
        }
        let date_key = if entry.has_last_modified_date {
            nt_time_to_date_key(entry.last_modified_date)
        } else {
            0
        };
        pairs.push((entry.name.clone(), entry.name.clone(), date_key));
    }

    Some(super::finalize_entries(pairs))
}

/// 7zの`NtTime`(Windows FILETIME)をZIP版と同じ形式(年月日時分秒を1桁ずつパックしたu64)に変換する。
/// 変換不能(エポック未満・オーバーフロー等)なら0を返す。
fn nt_time_to_date_key(t: sevenz_rust2::NtTime) -> u64 {
    let st: std::time::SystemTime = t.into();
    let Ok(dur) = st.duration_since(std::time::SystemTime::UNIX_EPOCH) else {
        return 0;
    };
    super::unix_secs_to_date_key(dur.as_secs())
}

/// 画像エントリの展開後合計サイズをヘッダ(メタデータ)のみから求める。
/// データストリームの展開は一切行わないため、巨大アーカイブでも軽量・省メモリ。
/// FileCache(Extracted)に載る量の事前見積もりに使う。ヘッダが読めない場合は0。
pub(crate) fn sum_image_entry_sizes_7z(path: &Path) -> u64 {
    let Ok(archive) = sevenz_rust2::Archive::open(path) else {
        return 0;
    };
    archive
        .files
        .iter()
        .filter(|e| !e.is_directory && e.has_stream && is_image_entry_raw(e.name.as_bytes()))
        .map(|e| e.size)
        // 偽装された巨大なサイズで桁があふれて、小さい合計に化けないようにする。
        .fold(0, u64::saturating_add)
}

/// エントリの残りを読み捨てる。ソリッドのブロックは1本のストリームなので、読み残すと次のエントリの位置がずれる。
fn skip_rest(r: &mut dyn Read) {
    let _ = std::io::copy(r, &mut std::io::sink());
}

/// 7z(ソリッド圧縮)は1エントリだけの取り出しがブロック先頭からの再展開になり非効率なため、
/// 開いた時点で画像エントリを一括デコードし `entry_name -> 生バイト列` の対応表にまとめて返す。
/// 以降のページ送りはこの表を引くだけで済み、再展開は発生しない。
pub fn extract_all_images_7z<R: Read + Seek>(source: R) -> HashMap<String, Vec<u8>> {
    let Ok(mut reader) = sevenz_rust2::ArchiveReader::new(source, sevenz_rust2::Password::empty()) else {
        return HashMap::new();
    };

    let mut out = HashMap::new();
    let _ = reader.for_each_entries(&mut |entry: &sevenz_rust2::ArchiveEntry, r: &mut dyn Read| {
        if !entry.is_directory && entry.has_stream && is_image_entry_raw(entry.name.as_bytes()) {
            if let Some(buf) = super::read_entry_capped(&mut *r, entry.size) {
                out.insert(entry.name.clone(), buf);
            }
        }
        skip_rest(r);
        Ok(true) // 全エントリを処理する
    });
    out
}

/// 7z の全ファイル（ディレクトリ・中身の無いものを除く）を、格納順に1回だけ読む（ソリッドなので、1件ずつ
/// 取り出すより安い）。`f(名前, 中身)`。名前は `extract_all_images_7z` の表のキーと同じ。開けなければ false。
/// 詳細モードが、画像の表とメタ（ComicInfo・meta.json・付属テキスト）を同時に拾うのに使う（`meta::read_solid_bundle`）。
pub(crate) fn for_each_file_7z(path: &Path, f: &mut dyn FnMut(&str, &mut dyn Read)) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(mut reader) = sevenz_rust2::ArchiveReader::new(file, sevenz_rust2::Password::empty()) else {
        return false;
    };
    let _ = reader.for_each_entries(&mut |entry: &sevenz_rust2::ArchiveEntry, r: &mut dyn Read| {
        if !entry.is_directory && entry.has_stream {
            f(&entry.name, r);
        }
        Ok(true)
    });
    true
}

/// ディスク上の7zファイルを開いて `extract_all_images_7z` を実行する
pub fn extract_all_images_7z_path(path: &Path) -> HashMap<String, Vec<u8>> {
    let Ok(file) = std::fs::File::open(path) else {
        return HashMap::new();
    };
    extract_all_images_7z(file)
}

/// 7zの先頭画像1枚をデコードして返す（サムネイル用）。
/// 7zはヘッダがアーカイブ末尾に集約されるためZIP版のような先頭シーケンシャル最適化は
/// 使えないが、目的の画像が見つかった時点でブロック展開を打ち切ることで、
/// アーカイブ全体を一括展開する`extract_all_images_7z`より軽量に済ませる。
pub(crate) fn load_first_image_7z(path: &Path) -> Option<image::DynamicImage> {
    let file = std::fs::File::open(path).ok()?;
    let mut reader = sevenz_rust2::ArchiveReader::new(file, sevenz_rust2::Password::empty()).ok()?;

    let mut result: Option<image::DynamicImage> = None;
    let _ = reader.for_each_entries(|entry: &sevenz_rust2::ArchiveEntry, r: &mut dyn Read| {
        if !entry.is_directory && entry.has_stream && is_image_entry_raw(entry.name.as_bytes()) {
            if let Some(img) = super::read_entry_capped(&mut *r, entry.size).and_then(|buf| decode_image(&buf)) {
                result = Some(img);
                return Ok(false); // 見つかった時点でこのブロックの展開を打ち切る
            }
        }
        skip_rest(r);
        Ok(true)
    });
    result
}

/// 7z版の見積もり。まずヘッダのみの軽量チェックとして「画像エントリの展開後合計 >
/// FileCache予算(file_budget_bytes)」なら展開せずに即OverBudget（7zは開くと全量が
/// FileCacheに常駐するため。判定のためのメモリスパイクもこれで防がれる）。
///
/// 通過したら一括展開して全エントリの計上額を計算する。全数が手に入るため、ZIP版の
/// 「平均×窓幅」より精度の高い「最悪の連続先読みウィンドウ合計」で同時常駐を判定する。
/// 判定Okなら展開結果を `prepared` で持ち帰り、呼び出し側がFileCacheへ流用する
/// （オープン時の再展開を回避）。
pub(crate) fn estimate_archive_memory_7z(
    path: &Path,
    entries: &[ImageEntry],
    budget_bytes: usize,
    ring_bounds: (usize, usize),
    max_decode_edge: u32,
    file_budget_bytes: usize,
) -> super::ArchiveMemoryCheck {
    if sum_image_entry_sizes_7z(path) > file_budget_bytes as u64 {
        return super::ArchiveMemoryCheck::without_payload(ArchiveMemoryEstimate::OverBudget);
    }

    let map = extract_all_images_7z_path(path);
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
    use super::super::test_fixtures;
    use super::*;

    /// まとめ圧縮では、画像以外のファイルも読み切らないと、後ろの画像の位置がずれて読めなくなる。
    #[test]
    fn images_after_other_files_in_a_solid_block_are_read() {
        let dir = test_fixtures::temp_dir("7z_after_text");
        let path = dir.join("a.7z");
        let entries = vec![
            ("info.txt".to_owned(), b"text ".repeat(50_000)),
            ("001.png".to_owned(), test_fixtures::png_bytes(8, 8, 10)),
            ("movie.mp4".to_owned(), vec![3; 300_000]),
            ("002.png".to_owned(), test_fixtures::png_bytes(9, 9, 20)),
        ];
        test_fixtures::make_7z(&path, &entries);
        let map = extract_all_images_7z_path(&path);
        let first = load_first_image_7z(&path);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(map.len(), 2);
        assert_eq!(map["001.png"], entries[1].1);
        assert_eq!(map["002.png"], entries[3].1);
        assert_eq!(first.map(|i| image::GenericImageView::dimensions(&i)), Some((8, 8)));
    }
}

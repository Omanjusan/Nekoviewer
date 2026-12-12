//! アーカイブ抽象化層。フォーマット判定に基づき各バックエンド(zip/sevenz)へ
//! 公開APIをディスパッチする。フォーマット非依存の共通型・共有見積もりロジックもここに置く。

use std::collections::HashMap;
use std::path::Path;

pub mod decode;
pub(crate) mod decode_guard;
pub mod detect;
mod folder;
pub mod meta;
pub mod pdf;
pub mod text_page;
mod progress;
#[cfg(feature = "fmt-7z")]
mod sevenz;
#[cfg(feature = "fmt-tar")]
mod tar;
mod zip;
// 末尾だけを読む中央ディレクトリの自前解析（HDDの冷たい状態でのzipオープンの近道。meta.rs の read_zip_bundle が使う）。
pub(crate) mod zip_cd;
#[cfg(test)]
pub(crate) mod test_fixtures;

// 既存の呼び出し元が使う `crate::fs::archive::NAME` パスを維持するための再エクスポート。
pub use decode::decode_image_bytes;
pub use detect::{detect_format, is_7z_path, is_supported_image_file, ArchiveFormat};
pub use progress::{ArchiveOpenProgress, ProgressCallback};
#[cfg(feature = "fmt-7z")]
pub use sevenz::extract_all_images_7z_path;
#[cfg(feature = "fmt-tar")]
pub use tar::extract_all_images_tar_path;
pub use zip::load_bytes_from_archive;
pub(crate) use zip::FastZip;

/// 書庫の中の1ファイルを読む上限（展開後のバイト数）。これを超えるファイルは読めなかった扱いにする。
/// 細工された書庫（圧縮爆弾・サイズの偽装）で、メモリを使い切って異常終了しないようにする。
pub(crate) const MAX_ENTRY_BYTES: u64 = 1 << 30;

/// 書庫の中の1ファイルを、上限 `MAX_ENTRY_BYTES` つきで全部読む。`declared` は書庫に書かれた展開後サイズ。
/// 上限を超える・読み取りエラーなら None（途中まで読んだものは返さない）。
/// `declared` は信用しない: 事前確保は `PREALLOC_CAP` までで、実際に読んだ量でも上限を確かめる。
pub(crate) fn read_entry_capped(r: impl std::io::Read, declared: u64) -> Option<Vec<u8>> {
    read_entry_capped_at(r, declared, MAX_ENTRY_BYTES)
}

fn read_entry_capped_at(r: impl std::io::Read, declared: u64, max: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    if declared > max {
        return None;
    }
    let mut buf = Vec::with_capacity(declared.min(zip_cd::PREALLOC_CAP) as usize);
    r.take(max + 1).read_to_end(&mut buf).ok()?;
    (buf.len() as u64 <= max).then_some(buf)
}

/// ZIP/CBZ/7z/CB7 内の画像エントリ
pub struct ImageEntry {
    /// ソート・表示用のファイル名（衝突時は "stem_01.ext" 形式）
    pub display_name: String,
    /// アーカイブ内でのフルパス（読み込みに使用）
    pub entry_name: String,
    /// 日付ソートキー（年月日時分秒を1桁ずつパックした u64）
    pub date_key: u64,
    /// 格納順（アーカイブ内の列挙順。TXT分割ページは元ファイル内のページ順）。
    /// 「格納順」ソート用で、フォルダ（仮想本）では名前順と同義（列挙順＝FS依存のため使わない）。
    pub stored_index: usize,
}

/// フェーズ2: 総ページ数に応じてサンプリング対象のインデックスを決める。
/// 3枚以下→先頭1枚、4〜10枚→先頭・末尾2枚、11枚以上→先頭・中間・末尾3枚。
fn select_sample_indices(total_pages: usize) -> Vec<usize> {
    match total_pages {
        0 => Vec::new(),
        1..=3 => vec![0],
        4..=10 => vec![0, total_pages - 1],
        _ => vec![0, total_pages / 2, total_pages - 1],
    }
}

/// フェーズ2: サンプル1エントリの見積もり結果。
pub(crate) enum EntryEstimate {
    /// budget_bytes 以内でのデコード後（推定）サイズ。
    Bytes(usize),
    /// このエントリ単体で budget_bytes を超過することが確定した。
    OverBudget,
}

/// フェーズ2: 展開済みバイト列1件の「PageCacheへの計上額」を見積もる（ZIP/7z共通処理）。
/// 実際の保持サイズ（表示リサイズ後。アニメはリング予約額）と同じ式で計算する。
/// アニメーション拡張子ならまずガード付きデコードを試し、非アニメーションと
/// 判定された場合は静止画のヘッダ読みにフォールバックする。ヘッダ解析にも失敗した場合の
/// 最終手段としてフルデコードして実寸法を使う（通常のページ読み込みと同じコスト）。
/// デコード自体に失敗した場合は None（このサンプルは無視する）。
pub(crate) fn estimate_bytes_for_entry(buf: &[u8], display_name: &str, budget_bytes: usize, ring_bounds: (usize, usize), max_decode_edge: u32) -> Option<EntryEstimate> {
    let ext = display_name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();

    if matches!(ext.as_str(), "gif" | "webp" | "png" | "avif") {
        match decode::estimate_anim_sample_bytes(buf, &ext, budget_bytes, ring_bounds, max_decode_edge) {
            decode::AnimSampleEstimate::Bytes(n) => return Some(EntryEstimate::Bytes(n)),
            decode::AnimSampleEstimate::OverBudget => return Some(EntryEstimate::OverBudget),
            decode::AnimSampleEstimate::NotAnimated => {} // 静止画推定へフォールバック
        }
    }

    if let Some(n) = decode::estimate_static_decoded_bytes(buf, max_decode_edge) {
        return Some(to_entry_estimate(n, budget_bytes));
    }

    // ヘッダ解析失敗時の最終手段: フルデコードして実寸法を使う。キャッシュ予算見積もり用の
    // 寸法取得のみが目的で実際の表示には使わないため、項目(D)設定に関わらず常時trueでよい。
    let img = decode::decode_image_bytes(buf, true)?;
    let (rw, rh) = crate::anim::fit_within(img.width(), img.height(), max_decode_edge, max_decode_edge);
    let n = (rw as usize) * (rh as usize) * 4;
    Some(to_entry_estimate(n, budget_bytes))
}

pub(crate) fn to_entry_estimate(bytes: usize, budget_bytes: usize) -> EntryEstimate {
    if bytes > budget_bytes {
        EntryEstimate::OverBudget
    } else {
        EntryEstimate::Bytes(bytes)
    }
}

fn average(values: &[usize]) -> Option<usize> {
    if values.is_empty() {
        return None;
    }
    Some(values.iter().sum::<usize>() / values.len())
}

/// 先読みウィンドウ幅の連続区間で最大となる計上額合計（同時常駐の最悪ケース）。
/// 全エントリの見積もりが手に入る7z/tar/PDF用。読み込み失敗エントリは0として渡す。
pub(crate) fn worst_window_total(per_entry: &[usize], window: usize) -> usize {
    let window = window.clamp(1, per_entry.len().max(1));
    if per_entry.is_empty() {
        return 0;
    }
    per_entry
        .windows(window)
        .map(|w| w.iter().sum::<usize>())
        .max()
        .unwrap_or(0)
}

/// フェーズ2: アーカイブ全体の推定結果。
#[derive(Debug, PartialEq, Eq)]
pub enum ArchiveMemoryEstimate {
    /// 同時常駐推定（先読みウィンドウぶんの計上額）が budget_bytes 以内。
    Ok,
    /// budget_bytes を超過（サンプル単体超過、同時常駐推定超過、
    /// またはFileCache展開後合計超過のいずれか）。
    OverBudget,
}

/// `estimate_archive_memory` の結果。判定に加え、7z/tarで見積もりのために
/// 一括展開したデータを持ち帰る（判定Okのときのみ）。
pub struct ArchiveMemoryCheck {
    pub estimate: ArchiveMemoryEstimate,
    /// 7z/tar が判定のために一括展開した画像マップ。呼び出し側がそのまま
    /// FileCache へ投入することで、オープン時の再展開（二重展開）を回避できる。
    /// ZIP（サンプリング判定・展開不要）と判定OverBudget時は None。
    pub prepared: Option<crate::cache::FileCacheEntry>,
}

impl ArchiveMemoryCheck {
    pub(crate) fn without_payload(estimate: ArchiveMemoryEstimate) -> Self {
        Self { estimate, prepared: None }
    }
}

/// FileCache に載る想定サイズをメタデータのみで見積もる（展開・丸読みなし）。
/// ZIP/生画像: ディスク上のファイルサイズ（`FileCacheEntry::Raw` で丸ごと保持されるため）。
/// 7z/tar: 画像エントリの展開後合計（`FileCacheEntry::Extracted` で保持されるため）。
/// フォルダ（仮想アーカイブ）: FileCacheの対象外（都度ファイルシステムから読むため0=無制限）。
/// 取得できない場合は0（= 制限しない）。
pub fn estimate_file_cache_bytes(path: &Path) -> u64 {
    if path.is_dir() {
        return 0;
    }
    match detect::detect_format(path) {
        #[cfg(feature = "fmt-7z")]
        ArchiveFormat::SevenZ => sevenz::sum_image_entry_sizes_7z(path),
        #[cfg(feature = "fmt-tar")]
        ArchiveFormat::Tar => tar::sum_image_entry_sizes_tar(path),
        // PDFも zip と同じく丸ごと `FileCacheEntry::Raw` で保持する。
        ArchiveFormat::Zip | ArchiveFormat::Pdf => std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
    }
}

/// フェーズ2改: `list_images` の結果に対してサンプリングを行い、閲覧中に同時常駐しうる
/// 推定サイズ（先読みウィンドウ `cache::PREFETCH_WINDOW` ページぶんの計上額）が
/// `budget_bytes` に収まるかを判定する。旧実装の「平均×総ページ数」は全ページ同時常駐を
/// 仮定した過大見積もりで、リングバッファ・evictの実態と乖離していたため置き換えた。
/// サンプル1枚でも単体で budget_bytes を超えた時点で残りのサンプリングを打ち切り、
/// 即座に `OverBudget` と判定する（サンプル単体チェック + 同時常駐チェックの二重構成）。
/// 全サンプルの読み込みに失敗した場合（判定不能）は `Ok` を返し、通常のオープンを妨げない。
///
/// `max_decode_edge` は表示リサイズのガードレール値（config.max_decode_edge）。
/// 見積もりは全てこの箱に収めたリサイズ後サイズで行い、実際の保持量と一致させる。
///
/// `file_budget_bytes` は FileCache の予算（file_max）。7z/tar は開くと画像全量が
/// 展開されて FileCache に常駐するため、メタデータ上の展開後合計がこれを超える
/// アーカイブは展開せずに即 OverBudget とする（ページ判定とは独立のガード）。
///
/// 7z(ソリッド圧縮)はサンプリングでの軽量見積もりが成立しない（1件だけ取り出すのにブロック
/// 先頭からの再展開が必要になるため）。そのため7zは `estimate_archive_memory_7z` に委譲し、
/// 一括展開結果を使った全件計算（最悪連続ウィンドウ）で判定する。判定Okの場合は
/// 展開結果を `prepared` で持ち帰り、FileCacheに流用して二重展開を避ける。
pub fn estimate_archive_memory(
    path: &Path,
    entries: &[ImageEntry],
    budget_bytes: usize,
    ring_bounds: (usize, usize),
    max_decode_edge: u32,
    file_budget_bytes: usize,
) -> ArchiveMemoryCheck {
    if entries.is_empty() {
        return ArchiveMemoryCheck::without_payload(ArchiveMemoryEstimate::Ok);
    }
    if path.is_dir() {
        return ArchiveMemoryCheck::without_payload(folder::estimate_archive_memory_folder(entries, budget_bytes, ring_bounds, max_decode_edge));
    }
    match detect::detect_format(path) {
        #[cfg(feature = "fmt-7z")]
        ArchiveFormat::SevenZ => sevenz::estimate_archive_memory_7z(path, entries, budget_bytes, ring_bounds, max_decode_edge, file_budget_bytes),
        #[cfg(feature = "fmt-tar")]
        ArchiveFormat::Tar => tar::estimate_archive_memory_tar(path, entries, budget_bytes, ring_bounds, max_decode_edge, file_budget_bytes),
        ArchiveFormat::Zip => ArchiveMemoryCheck::without_payload(zip::estimate_archive_memory_zip(path, entries, budget_bytes, ring_bounds, max_decode_edge)),
        ArchiveFormat::Pdf => pdf::estimate_archive_memory_pdf(path, entries, budget_bytes, max_decode_edge, file_budget_bytes),
    }
}

/// アーカイブ(ZIP/CBZ/7z/CB7/TAR/CBT)内の全画像をフラット化して返す。
/// ディレクトリ構造を無視し、ファイル名の衝突は "stem_01.ext" 形式で回避する。
pub fn list_images(path: &Path) -> Vec<ImageEntry> {
    list_images_with_progress(path, &mut |_| true).unwrap_or_default()
}

/// `list_images`の進捗通知版。1エントリ処理するたびに`on_progress`を呼ぶ。
/// `on_progress`が`false`を返した時点で打ち切り、`None`（キャンセル）を返す。
pub fn list_images_with_progress(path: &Path, on_progress: &mut ProgressCallback) -> Option<Vec<ImageEntry>> {
    if path.is_dir() {
        return folder::list_images_folder_with_progress(path, on_progress);
    }
    // 拡張子が zip/cbz なら、形式判定（先頭のマジック読み）より先に近道で一覧を作る。
    // 中央ディレクトリが読めれば zip と確定するので、形式キャッシュへ覚えさせて以降の判定も省く。
    // 読めない（7z の偽名など）ときは、従来どおり形式判定を通す。
    if detect::has_zip_extension(path) {
        if let Some(result) = zip::try_list_images_zip_fast(path, on_progress) {
            detect::remember_zip(path);
            return result;
        }
    }
    match detect::detect_format(path) {
        #[cfg(feature = "fmt-7z")]
        ArchiveFormat::SevenZ => sevenz::list_images_7z_with_progress(path, on_progress),
        #[cfg(feature = "fmt-tar")]
        ArchiveFormat::Tar => tar::list_images_tar_with_progress(path, on_progress),
        ArchiveFormat::Zip => zip::list_images_zip_with_progress(path, on_progress),
        ArchiveFormat::Pdf => pdf::list_images_pdf_with_progress(path, on_progress),
    }
}

/// アーカイブ(ZIP/CBZ/7z/CB7/TAR/CBT)の先頭画像1枚をデコードして返す（サムネイル用）。
/// ZIPはまず Local File Header を先頭から順読みして試みる（ネットワーク帯域節約）。
/// Data Descriptor フラグ等で順読み不可の場合は ZipArchive 経由にフォールバックする。
pub fn load_first_image(path: &Path) -> Option<image::DynamicImage> {
    if path.is_dir() {
        return folder::load_first_image_folder(path);
    }
    // 拡張子が zip/cbz なら、形式判定（先頭のマジック読み。冷たいHDDでシーク1回）より先に、順読みを試す。
    // 順読みは先頭の `PK\x03\x04` を自分で確かめるので、成功すれば zip と確定する（形式キャッシュにも覚えさせる）。
    // 失敗したら、これまでどおり形式判定を通る。
    let mut tried_sequential = false;
    if detect::has_zip_extension(path) {
        tried_sequential = true;
        let t = std::time::Instant::now();
        if let Some(img) = zip::load_first_image_sequential(path) {
            detect::remember_zip(path);
            crate::log_perf!("[perf/thumb] 先頭画像 順読み={:.1}ms（拡張子で先行）", t.elapsed().as_secs_f64() * 1000.0);
            return Some(img);
        }
    }
    match detect::detect_format(path) {
        #[cfg(feature = "fmt-7z")]
        ArchiveFormat::SevenZ => sevenz::load_first_image_7z(path),
        #[cfg(feature = "fmt-tar")]
        ArchiveFormat::Tar => tar::load_first_image_tar(path),
        // サムネイルは1ページ目（高速経路→描画経路）。
        ArchiveFormat::Pdf => pdf::load_first_page_image(path),
        ArchiveFormat::Zip => {
            // 計測: 順読み（先頭から読む。シーク少なめ）で取れたか、失敗して ZipArchive 経由に落ちたか。
            let t = std::time::Instant::now();
            if !tried_sequential {
                if let Some(img) = zip::load_first_image_sequential(path) {
                    crate::log_perf!("[perf/thumb] 先頭画像 順読み={:.1}ms", t.elapsed().as_secs_f64() * 1000.0);
                    return Some(img);
                }
            }
            let t_seq = t.elapsed();
            // 順読みが使えない zip は、まず中央ディレクトリの近道で読む（`ZipArchive::new` は冷たいHDDで秒単位）。
            // 近道で判断できなければ、これまでどおり ZipArchive 経由に戻る。
            if let Some(result) = zip::load_first_image_fast(path) {
                crate::log_perf!(
                    "[perf/thumb] 先頭画像 順読み失敗({:.1}ms)→近道(中央ディレクトリ)={:.1}ms {}",
                    t_seq.as_secs_f64() * 1000.0,
                    (t.elapsed() - t_seq).as_secs_f64() * 1000.0,
                    if result.is_some() { "OK" } else { "画像なし" },
                );
                return result;
            }
            let img = zip::load_first_image_via_archive(path);
            crate::log_perf!(
                "[perf/thumb] 先頭画像 順読み失敗({:.1}ms)→ZipArchive経由={:.1}ms {}",
                t_seq.as_secs_f64() * 1000.0,
                (t.elapsed() - t_seq).as_secs_f64() * 1000.0,
                if img.is_some() { "OK" } else { "失敗" },
            );
            img
        }
    }
}

/// UNIXエポック秒を、ZIP版と同じ日付ソートキー(年月日時分秒を1桁ずつパックしたu64)に変換する。
/// Howard Hinnant の civil_from_days アルゴリズム(days-since-epoch -> 暦日)を使う。7z/tar/フォルダ共通。
pub(crate) fn unix_secs_to_date_key(secs: u64) -> u64 {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let (hour, minute, second) = (rem / 3600, (rem % 3600) / 60, rem % 60);

    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; // [0, 399]
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let day = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = if month <= 2 { yoe as i64 + era * 400 + 1 } else { yoe as i64 + era * 400 };

    (year as u64) * 10_000_000_000
        + month * 100_000_000
        + day * 1_000_000
        + hour * 10_000
        + minute * 100
        + second
}

/// (display_name, entry_name, date_key) のペア列から、ソート・衝突回避済みの
/// `ImageEntry` 列を組み立てる（ZIP/7z/フォルダ共通処理）。
pub(crate) fn finalize_entries(pairs: Vec<(String, String, u64)>) -> Vec<ImageEntry> {
    // 呼び出し側の列挙順＝格納順。ソートで失われる前に連番を振る。
    let mut pairs: Vec<(String, String, u64, usize)> = pairs
        .into_iter()
        .enumerate()
        .map(|(i, (d, e, k))| (d, e, k, i))
        .collect();
    // ファイル名優先、同名は格納順で安定ソート（先に格納されたものが無印、後続に "_01" を付ける）
    pairs.sort_by(|(da, _, _, ia), (db, _, _, ib)| basename(da).cmp(basename(db)).then(ia.cmp(ib)));

    // 衝突検出: 同じファイル名が2回目以降なら "stem_01.ext" 形式を付与
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut entries: Vec<ImageEntry> = pairs
        .into_iter()
        .map(|(display_name, entry_name, date_key, stored_index)| {
            let base = basename(&display_name).to_string();
            let count = seen.entry(base.clone()).or_insert(0);
            let final_display = if *count == 0 {
                base.clone()
            } else {
                collision_name(&base, *count)
            };
            *count += 1;
            ImageEntry { display_name: final_display, entry_name, date_key, stored_index }
        })
        .collect();

    entries.sort_by(|a, b| a.display_name.cmp(&b.display_name));
    entries
}

fn basename(entry_name: &str) -> &str {
    entry_name
        .rfind('/')
        .map(|i| &entry_name[i + 1..])
        .unwrap_or(entry_name)
}

/// "stem_01.ext" 形式の衝突回避名を生成する
fn collision_name(base: &str, count: usize) -> String {
    if let Some(dot) = base.rfind('.') {
        let (stem, ext) = base.split_at(dot);
        format!("{stem}_{count:02}{ext}")
    } else {
        format!("{base}_{count:02}")
    }
}

#[cfg(test)]
mod capped_read_tests {
    use super::read_entry_capped_at;

    #[test]
    fn stops_at_the_limit_whatever_the_declared_size_is() {
        let data = [5u8; 1000];
        for declared in [0, 1, 1000] {
            assert_eq!(read_entry_capped_at(&data[..], declared, 1000).unwrap(), data);
            assert!(read_entry_capped_at(&data[..], declared, 999).is_none());
        }
        assert!(read_entry_capped_at(&data[..], 1001, 1000).is_none(), "自称サイズが上限を超えていれば読まない");
        // 終わらないデータでも止まる。
        assert!(read_entry_capped_at(std::io::repeat(0), 0, 1 << 20).is_none());
        // 自称サイズが巨大でも、その分のメモリは確保しない。
        let small = read_entry_capped_at(&data[..], 1 << 40, 1 << 41).unwrap();
        assert!(small.capacity() as u64 <= super::zip_cd::PREALLOC_CAP);
    }
}

#[cfg(test)]
mod tests {
    use super::decode::{estimate_anim_sample_bytes, estimate_static_decoded_bytes, AnimSampleEstimate};
    use super::zip::estimate_entry_bytes;
    use super::{
        estimate_archive_memory, list_images, load_first_image,
        select_sample_indices, ArchiveMemoryEstimate, EntryEstimate,
    };
    #[cfg(feature = "fmt-7z")]
    use super::{decode_image_bytes, extract_all_images_7z_path};
    use std::io::Write;
    use std::path::PathBuf;

    const MB: usize = 1024 * 1024;
    /// テスト用のリング先読み枚数(下限, 上限)。実運用のデフォルト(4, 32)に合わせる。
    const TEST_RING_BOUNDS: (usize, usize) = (4, 32);
    /// テスト用の表示リサイズガードレール長辺。実運用のデフォルト(max_decode_edge=1920)に合わせる。
    const TEST_DECODE_EDGE: u32 = 1920;
    /// テスト用のFileCache予算。テストフィクスチャの展開後合計より十分大きい値。
    const TEST_FILE_BUDGET: usize = 100 * MB;

    fn test_zip() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test/testarchive.zip")
    }

    /// 指定した寸法のPNGを1枚ずつ格納したZIPを一時ファイルとして作成する。
    fn build_zip_with_pngs(dims: &[(u32, u32)]) -> PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("nekoviewer_test_estimate_{}_{n}.zip", std::process::id()));

        let file = std::fs::File::create(&path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for (i, (w, h)) in dims.iter().enumerate() {
            writer.start_file(format!("page{:03}.png", i + 1), options).unwrap();
            writer.write_all(&encode_png(*w, *h)).unwrap();
        }
        writer.finish().unwrap();
        path
    }

    #[test]
    fn test_list_images_count() {
        let entries = list_images(&test_zip());
        assert!(!entries.is_empty(), "画像エントリが0件");
        let has_thumbs_db = entries.iter().any(|e| e.display_name == "Thumbs.db");
        assert!(!has_thumbs_db, "Thumbs.db が除外されていない");
    }

    #[test]
    fn finalize_entries_records_stored_order_before_sorting() {
        use super::finalize_entries;
        // 格納順: z, a, sub/a（basename 衝突）, m
        let pairs = vec![
            ("z.webp".to_string(), "z.webp".to_string(), 0u64),
            ("a.webp".to_string(), "a.webp".to_string(), 0),
            ("sub/a.webp".to_string(), "sub/a.webp".to_string(), 0),
            ("m.webp".to_string(), "m.webp".to_string(), 0),
        ];
        let entries = finalize_entries(pairs);
        // 名前順に並ぶ（衝突は先に格納された方が無印、後続に _01）
        let names: Vec<&str> = entries.iter().map(|e| e.display_name.as_str()).collect();
        assert_eq!(names, ["a.webp", "a_01.webp", "m.webp", "z.webp"]);
        let stored: Vec<usize> = entries.iter().map(|e| e.stored_index).collect();
        assert_eq!(stored, [1, 2, 3, 0]);
        // stored_index で並べ直すと元の列挙順に戻る
        let mut by_stored: Vec<&super::ImageEntry> = entries.iter().collect();
        by_stored.sort_by_key(|e| e.stored_index);
        let entry_names: Vec<&str> = by_stored.iter().map(|e| e.entry_name.as_str()).collect();
        assert_eq!(entry_names, ["z.webp", "a.webp", "sub/a.webp", "m.webp"]);
    }

    #[test]
    fn finalize_entries_collision_prefers_earlier_stored_entry() {
        use super::finalize_entries;
        // パス順なら "a/x" < "b/x" だが、格納順で "b/x" が先なら "b/x" が無印になる
        let pairs = vec![
            ("b/x.webp".to_string(), "b/x.webp".to_string(), 0u64),
            ("a/x.webp".to_string(), "a/x.webp".to_string(), 0),
        ];
        let entries = finalize_entries(pairs);
        assert_eq!(entries[0].display_name, "x.webp");
        assert_eq!(entries[0].entry_name, "b/x.webp");
        assert_eq!(entries[1].display_name, "x_01.webp");
    }

    #[test]
    fn test_list_images_sorted() {
        let entries = list_images(&test_zip());
        let names: Vec<&str> = entries.iter().map(|e| e.display_name.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted, "display_name がソートされていない");
    }

    #[cfg(feature = "fmt-7z")]
    fn test_7z() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test/test7z.7z")
    }

    #[cfg(feature = "fmt-7z")]
    #[test]
    fn test_list_images_7z_count() {
        let entries = list_images(&test_7z());
        assert_eq!(entries.len(), 3, "7z画像エントリ数が想定と異なる");
    }

    #[cfg(feature = "fmt-7z")]
    #[test]
    fn test_list_images_7z_sorted_and_named() {
        let entries = list_images(&test_7z());
        let names: Vec<&str> = entries.iter().map(|e| e.display_name.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted, "display_name がソートされていない");
        assert!(names.iter().any(|n| n.ends_with(".webp")));
    }

    #[cfg(feature = "fmt-7z")]
    #[test]
    fn test_extract_all_images_7z_decodes_pages() {
        let entries = list_images(&test_7z());
        assert_eq!(entries.len(), 3);
        let map = extract_all_images_7z_path(&test_7z());
        assert_eq!(map.len(), 3, "一括展開後のエントリ数が一覧と一致しない");
        for e in &entries {
            let buf = map.get(&e.entry_name).expect("展開済みマップにエントリが無い");
            let img = decode_image_bytes(buf, true);
            assert!(img.is_some(), "{} のデコードに失敗", e.display_name);
        }
    }

    #[cfg(feature = "fmt-7z")]
    #[test]
    fn test_load_first_image_7z_returns_some() {
        let img = load_first_image(&test_7z());
        assert!(img.is_some(), "7zの先頭画像の読み込みに失敗");
    }

    #[cfg(feature = "fmt-7z")]
    #[test]
    fn test_estimate_archive_memory_7z_ok_within_budget() {
        // test7z.7z の3画像（最大4096x3072）はリサイズ後基準（1920箱）だと1枚≈11MB以下。
        // 100MB予算なら余裕で収まる。
        let entries = list_images(&test_7z());
        let result = estimate_archive_memory(&test_7z(), &entries, 100 * MB, TEST_RING_BOUNDS, TEST_DECODE_EDGE, TEST_FILE_BUDGET).estimate;
        assert_eq!(result, ArchiveMemoryEstimate::Ok);
    }

    #[cfg(feature = "fmt-7z")]
    #[test]
    fn test_7z_sum_sizes_matches_extracted_and_gates_file_budget() {
        // ヘッダのみの展開後合計が実際の展開バイト数と一致し、
        // それがFileCache予算を超える場合は展開せずに即OverBudgetになる。
        let sum = super::sevenz::sum_image_entry_sizes_7z(&test_7z());
        let map = extract_all_images_7z_path(&test_7z());
        let extracted: u64 = map.values().map(|v| v.len() as u64).sum();
        assert_eq!(sum, extracted, "メタデータ合計と実展開合計が一致するはず");
        assert!(sum > 0);

        let entries = list_images(&test_7z());
        let check = estimate_archive_memory(&test_7z(), &entries, 100 * MB, TEST_RING_BOUNDS, TEST_DECODE_EDGE, (sum - 1) as usize);
        assert_eq!(check.estimate, ArchiveMemoryEstimate::OverBudget);
        assert!(check.prepared.is_none());
    }

    #[cfg(feature = "fmt-7z")]
    #[test]
    fn test_estimate_archive_memory_7z_ok_carries_prepared_map() {
        // 判定Okのとき、見積もりで展開したマップをFileCache流用向けに持ち帰る（二重展開回避）。
        let entries = list_images(&test_7z());
        let check = estimate_archive_memory(&test_7z(), &entries, 100 * MB, TEST_RING_BOUNDS, TEST_DECODE_EDGE, TEST_FILE_BUDGET);
        assert_eq!(check.estimate, ArchiveMemoryEstimate::Ok);
        match check.prepared {
            Some(crate::cache::FileCacheEntry::Extracted(map)) => {
                assert_eq!(map.len(), entries.len(), "展開マップは全画像エントリを含むはず");
            }
            _ => panic!("7zの判定OkはExtractedを持ち帰るべき"),
        }
    }

    #[cfg(feature = "fmt-7z")]
    #[test]
    fn test_estimate_archive_memory_7z_over_budget() {
        // 最大の1枚(4096x3072)はリサイズ後(1920x1440)でも約11MB。8MB予算なら単体超過でOverBudget。
        let entries = list_images(&test_7z());
        let result = estimate_archive_memory(&test_7z(), &entries, 8 * MB, TEST_RING_BOUNDS, TEST_DECODE_EDGE, TEST_FILE_BUDGET).estimate;
        assert_eq!(result, ArchiveMemoryEstimate::OverBudget);
    }

    #[test]
    fn test_load_first_image_returns_some() {
        let img = load_first_image(&test_zip());
        assert!(img.is_some(), "先頭画像の読み込みに失敗");
    }

    fn encode_png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::new(w, h);
        let mut buf = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .unwrap();
        buf
    }

    fn encode_gif_frames(w: u32, h: u32, frame_count: usize) -> Vec<u8> {
        use image::codecs::gif::GifEncoder;
        use image::Delay;
        let mut buf = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut buf);
            for _ in 0..frame_count {
                let img = image::RgbaImage::new(w, h);
                let frame = image::Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(10, 1));
                encoder.encode_frame(frame).unwrap();
            }
        }
        buf
    }

    #[test]
    fn test_estimate_static_decoded_bytes_reads_header_only() {
        let buf = encode_png(100, 50);
        let bytes = estimate_static_decoded_bytes(&buf, TEST_DECODE_EDGE);
        assert_eq!(bytes, Some(100 * 50 * 4));
    }

    #[test]
    fn test_estimate_static_decoded_bytes_fits_to_decode_edge() {
        // 原寸4000x2000はガードレール(1920箱)に収まるよう縮小されて保持されるため、
        // 見積もりも縮小後サイズ(1920x960)で返すべき。
        let buf = encode_png(4000, 2000);
        let bytes = estimate_static_decoded_bytes(&buf, TEST_DECODE_EDGE);
        assert_eq!(bytes, Some(1920 * 960 * 4));
    }

    #[test]
    fn test_estimate_static_decoded_bytes_invalid_header() {
        let bytes = estimate_static_decoded_bytes(&[0u8; 4], TEST_DECODE_EDGE);
        assert_eq!(bytes, None, "不正なヘッダはNoneでフォールバックを示すべき");
    }

    #[test]
    fn test_estimate_anim_sample_bytes_plain_png_is_not_animated() {
        let buf = encode_png(10, 10);
        let result = estimate_anim_sample_bytes(&buf, "png", 10 * MB, TEST_RING_BOUNDS, TEST_DECODE_EDGE);
        assert!(matches!(result, AnimSampleEstimate::NotAnimated), "非APNGはNotAnimatedであるべき");
    }

    #[test]
    fn test_estimate_anim_sample_bytes_gif_returns_ring_reservation() {
        // アニメの見積もりは「リング容量×リサイズ後フレームサイズ」の予約計上額。
        // 10x10(400byte/枚)、予算10MB → リング予算2.5MBに対しフレームが小さいので
        // 容量は上限32枚に張り付き、400×32=12800byte。
        let buf = encode_gif_frames(10, 10, 3);
        let result = estimate_anim_sample_bytes(&buf, "gif", 10 * MB, TEST_RING_BOUNDS, TEST_DECODE_EDGE);
        match result {
            AnimSampleEstimate::Bytes(n) => assert_eq!(n, 10 * 10 * 4 * TEST_RING_BOUNDS.1),
            _ => panic!("3フレームGIFはBytesであるべき"),
        }
    }

    #[test]
    fn test_estimate_anim_sample_bytes_gif_over_budget() {
        let buf = encode_gif_frames(10, 10, 3);
        // 1フレーム分(400byte)未満の予算 → 先頭フレームの時点でハードリミット超過
        let result = estimate_anim_sample_bytes(&buf, "gif", 100, TEST_RING_BOUNDS, TEST_DECODE_EDGE);
        assert!(matches!(result, AnimSampleEstimate::OverBudget), "予算未満のGIFはOverBudgetであるべき");
    }

    #[test]
    fn test_select_sample_indices_boundaries() {
        assert_eq!(select_sample_indices(0), Vec::<usize>::new());
        assert_eq!(select_sample_indices(1), vec![0]);
        assert_eq!(select_sample_indices(3), vec![0]);
        assert_eq!(select_sample_indices(4), vec![0, 3]);
        assert_eq!(select_sample_indices(10), vec![0, 9]);
        assert_eq!(select_sample_indices(11), vec![0, 5, 10]);
        assert_eq!(select_sample_indices(100), vec![0, 50, 99]);
    }

    #[test]
    fn test_estimate_archive_memory_ok_within_budget() {
        let path = build_zip_with_pngs(&[(10, 10), (10, 10), (10, 10)]);
        let entries = list_images(&path);
        assert_eq!(entries.len(), 3);
        let result = estimate_archive_memory(&path, &entries, 10 * MB, TEST_RING_BOUNDS, TEST_DECODE_EDGE, TEST_FILE_BUDGET).estimate;
        std::fs::remove_file(&path).ok();
        assert_eq!(result, ArchiveMemoryEstimate::Ok);
    }

    #[test]
    fn test_estimate_archive_memory_window_over_budget() {
        // 各サンプル単体はbudget以内(40,000byte)だが、"平均×先読みウィンドウ(16)"では超える設定。
        let dims: Vec<(u32, u32)> = (0..20).map(|_| (100, 100)).collect(); // 40,000byte/枚
        let path = build_zip_with_pngs(&dims);
        let entries = list_images(&path);
        assert_eq!(entries.len(), 20);
        // 40,000 × 16 = 640,000 > budget(500,000) だが 40,000 < budget 単体は超えない
        let result = estimate_archive_memory(&path, &entries, 500_000, TEST_RING_BOUNDS, TEST_DECODE_EDGE, TEST_FILE_BUDGET).estimate;
        std::fs::remove_file(&path).ok();
        assert_eq!(result, ArchiveMemoryEstimate::OverBudget);
    }

    #[test]
    fn test_estimate_archive_memory_many_pages_bounded_by_window() {
        // 旧実装の「平均×総ページ数」なら 40,000×100=4,000,000 でOverBudgetになる規模でも、
        // 同時常駐は先読みウィンドウ(16ページ)ぶんしかないため 40,000×16=640,000 で判定し Ok。
        let dims: Vec<(u32, u32)> = (0..100).map(|_| (100, 100)).collect(); // 40,000byte/枚
        let path = build_zip_with_pngs(&dims);
        let entries = list_images(&path);
        assert_eq!(entries.len(), 100);
        let result = estimate_archive_memory(&path, &entries, 700_000, TEST_RING_BOUNDS, TEST_DECODE_EDGE, TEST_FILE_BUDGET).estimate;
        std::fs::remove_file(&path).ok();
        assert_eq!(result, ArchiveMemoryEstimate::Ok);
    }

    #[test]
    fn test_estimate_archive_memory_single_sample_short_circuits() {
        // 先頭ページ(サンプル対象)単体がリサイズ後(1920x1920=14.7MB)でもbudget超過
        // → 末尾サンプルを見る前に即OverBudget
        let path = build_zip_with_pngs(&[(2000, 2000), (10, 10), (10, 10), (10, 10), (10, 10)]);
        let entries = list_images(&path);
        assert_eq!(entries.len(), 5); // 5枚 → 先頭・末尾2サンプル
        let result = estimate_archive_memory(&path, &entries, MB, TEST_RING_BOUNDS, TEST_DECODE_EDGE, TEST_FILE_BUDGET).estimate;
        std::fs::remove_file(&path).ok();
        assert_eq!(result, ArchiveMemoryEstimate::OverBudget);
    }

    #[test]
    fn test_estimate_archive_memory_empty_entries_is_ok() {
        let path = test_zip();
        let result = estimate_archive_memory(&path, &[], 1, TEST_RING_BOUNDS, TEST_DECODE_EDGE, TEST_FILE_BUDGET).estimate;
        assert_eq!(result, ArchiveMemoryEstimate::Ok);
    }

    #[cfg(any(feature = "fmt-7z", feature = "fmt-tar"))]
    #[test]
    fn test_worst_window_total_picks_densest_run() {
        // 窓幅3: 最大の連続区間は [5,6,7]=18
        assert_eq!(super::worst_window_total(&[1, 2, 5, 6, 7, 1], 3), 18);
        // 窓幅がエントリ数を超える場合は全合計
        assert_eq!(super::worst_window_total(&[1, 2, 3], 16), 6);
        assert_eq!(super::worst_window_total(&[], 16), 0);
    }

    #[test]
    #[ignore]
    fn debug_probe_real_zip() {
        let path = PathBuf::from("test/神聖モテモテ王国 01巻.zip");
        let entries = list_images(&path);
        eprintln!("entries.len() = {}", entries.len());
        let (page_max, _page_min, _file_max) = crate::cache::resolve_cache_budgets(None);
        eprintln!("page_max(budget) = {} bytes ({} MB)", page_max, page_max / (1024*1024));
        let result = estimate_archive_memory(&path, &entries, page_max, TEST_RING_BOUNDS, TEST_DECODE_EDGE, TEST_FILE_BUDGET).estimate;
        eprintln!("result = {:?}", result);
    }

    #[test]
    #[ignore]
    fn debug_probe_testwebp_zip() {
        let path = PathBuf::from("/tmp/testwebp.zip");
        let entries = list_images(&path);
        eprintln!("entries.len() = {}", entries.len());
        let (page_max, _page_min, _file_max) = crate::cache::resolve_cache_budgets(None);
        eprintln!("page_max(budget) = {} bytes ({} MB)", page_max, page_max / (1024*1024));

        // select_sample_indices が実際にどのサンプルを選ぶか、各サンプルの見積もりも個別に見る。
        for idx in select_sample_indices(entries.len()) {
            let file = std::fs::File::open(&path).unwrap();
            let mut archive = zip::ZipArchive::new(file).unwrap();
            match estimate_entry_bytes(&mut archive, &entries[idx].entry_name, page_max, TEST_RING_BOUNDS, TEST_DECODE_EDGE) {
                Some(EntryEstimate::Bytes(n)) => eprintln!("sample[{idx}] = Bytes({n}, {}MB)", n/(1024*1024)),
                Some(EntryEstimate::OverBudget) => eprintln!("sample[{idx}] = OverBudget"),
                None => eprintln!("sample[{idx}] = None(read failure)"),
            }
        }

        let result = estimate_archive_memory(&path, &entries, page_max, TEST_RING_BOUNDS, TEST_DECODE_EDGE, TEST_FILE_BUDGET).estimate;
        eprintln!("result = {:?}", result);
    }
}

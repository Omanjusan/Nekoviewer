//! 「DBを一括更新」の本体（UIなし）。DBが登録されている全フォルダについて、選んだ項目を最新の状態に整え直す。
//!
//! - 対象フォルダ: キャッシュルート直下の各 `cache.redb`（記録された元フォルダで逆引き）。順不同
//! - 項目: ファイルID・サムネ・似ている画像の判定データ（dHash）・ページ数/詳細列。DBの形式の更新は、DBを開いた時点で必ず行う
//! - 前提: 判定データはサムネを、サムネはIDを要る（`BulkItems::normalized`）
//! - 中断: `keep_going` をファイル1件ごとに見る。そこまでの結果は1件ずつDBに確定しているので、次回は済んだ分を飛ばして続きから進む
//! - 無駄打ち対策: 項目を最後まで終えたフォルダには、整備済みスタンプ（項目の版＋フォルダのmtime）を書く。
//!   次回、版とmtimeが同じなら、その項目はフォルダの中を見ずに飛ばす。
//!   フォルダのmtimeは中身の追加・削除・改名で変わるが、同じ名前のままの上書きでは変わらないことがある（その場合は通常の閲覧で直る）
//! - 一括更新で開いたDBは、フォルダを終えるたびに手放す（ほかが持っていれば残す。`neko_dir::release_cache_db_if_unused`）

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use redb::Database;

/// 一括で整える項目の選択。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BulkItems {
    pub id: bool,
    pub thumb: bool,
    pub hash: bool,
    pub meta: bool,
}

impl BulkItems {
    /// 既定（全部ON）。
    pub(super) const ALL: Self = Self { id: true, thumb: true, hash: true, meta: true };

    /// 前提の項目を足した選択（判定データ→サムネ→ID）。
    pub(super) fn normalized(self) -> Self {
        let thumb = self.thumb || self.hash;
        let id = self.id || thumb;
        Self { id, thumb, hash: self.hash, meta: self.meta }
    }

    pub(super) fn any(self) -> bool {
        self.id || self.thumb || self.hash || self.meta
    }
}

/// 項目（進捗表示とスタンプのキー）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Step {
    Id,
    Thumb,
    Hash,
    Meta,
}

impl Step {
    /// スタンプ表のキー。
    pub(super) fn key(self) -> &'static str {
        match self {
            Step::Id => "id",
            Step::Thumb => "thumb",
            Step::Hash => "hash",
            Step::Meta => "meta",
        }
    }
}

/// 項目ごとの版。設定や計算方式が変わったら値が変わり、スタンプが外れる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StampVersions {
    pub id: u64,
    pub thumb: u64,
    pub hash: u64,
    pub meta: u64,
}

impl StampVersions {
    /// 今の版。`thumb_edge`・`thumb_filter` は現設定のサムネの長辺と、リサイズフィルタの安定ID。
    pub(super) fn current(thumb_edge: u32, thumb_filter: u32) -> Self {
        let thumb = (u64::from(thumb_edge) << 32) | u64::from(thumb_filter);
        Self {
            id: u64::from(crate::file_identity::RECORD_VERSION),
            thumb,
            // 判定データはサムネから作るので、サムネの版が変われば作り直す。絵が変わったかの見分け方の版も混ぜる。
            hash: (u64::from(crate::thumb_hash::HASH_VERSION) << 56) ^ (u64::from(crate::thumb_hash_store::THUMB_KEY_VERSION) << 48) ^ thumb,
            meta: u64::from(crate::fs::archive::text_page::options().count_in_pages),
        }
    }

    fn of(&self, step: Step) -> u64 {
        match step {
            Step::Id => self.id,
            Step::Thumb => self.thumb,
            Step::Hash => self.hash,
            Step::Meta => self.meta,
        }
    }
}

/// DBが登録されているフォルダ1件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DbFolder {
    /// キャッシュディレクトリ（`cache.redb` のある所）。
    pub neko_dir: PathBuf,
    /// 元のフォルダ。
    pub source_dir: PathBuf,
}

/// キャッシュルート直下から、DBが登録されているフォルダを列挙する（順不同）。元フォルダが読めないDBは除く。
pub(super) fn list_db_folders(cache_root: &Path) -> Vec<DbFolder> {
    let Ok(entries) = std::fs::read_dir(cache_root) else { return Vec::new() };
    entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let neko_dir = e.path();
            let source_dir = crate::neko_dir::read_source_dir(&neko_dir)?;
            Some(DbFolder { neko_dir, source_dir })
        })
        .collect()
}

/// フォルダがネットワーク上か（パスの形だけで判定し、I/Oはしない。落ちた接続先で止まらないため）。
pub(super) fn is_network_folder(dir: &Path) -> bool {
    crate::fs::dir::is_gvfs_path(dir) || crate::fs::mount::network_mount_root(dir).is_some()
}

/// 見込みでの、フォルダ1件の見立て。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FolderEstimate {
    /// 更新が要る（選んだ項目のどれかのスタンプが外れている）。`files_hint` はDBに登録されたファイル数の目安。
    Need { files_hint: usize },
    /// 選んだ項目は全部スタンプが合っている。
    Settled,
    /// 元フォルダに届かない。
    Offline,
    /// ネットワーク上で、対象から外した（アクセスしていない）。
    NetworkSkipped,
}

/// 見込みの集計。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Estimate {
    /// DBが登録されているフォルダの数。
    pub total: usize,
    pub need: usize,
    pub settled: usize,
    pub offline: usize,
    pub network_skipped: usize,
    /// 更新が要るフォルダの、DBに登録されたファイル数の合計（「約全数」）。
    pub files_hint: usize,
}

impl Estimate {
    pub(super) fn add(&mut self, e: FolderEstimate) {
        self.total += 1;
        match e {
            FolderEstimate::Need { files_hint } => {
                self.need += 1;
                self.files_hint += files_hint;
            }
            FolderEstimate::Settled => self.settled += 1,
            FolderEstimate::Offline => self.offline += 1,
            FolderEstimate::NetworkSkipped => self.network_skipped += 1,
        }
    }
}

/// フォルダ1件の見立て（軽い: フォルダの stat 1回とスタンプの読み取りだけ。中のファイルは見ない）。
/// スタンプは処理の前のフォルダのmtimeで書くので、見立てが Settled でも、実行時に改めて照合する。
pub(super) fn estimate_folder(
    folder: &DbFolder,
    items: BulkItems,
    versions: &StampVersions,
    include_network: bool,
) -> FolderEstimate {
    let items = items.normalized();
    if !include_network && is_network_folder(&folder.source_dir) {
        return FolderEstimate::NetworkSkipped;
    }
    if !folder.source_dir.is_dir() {
        return FolderEstimate::Offline;
    }
    let mtime = dir_mtime_ns(&folder.source_dir);
    let steps: Vec<Step> = [(items.id, Step::Id), (items.thumb, Step::Thumb), (items.hash, Step::Hash), (items.meta, Step::Meta)]
        .into_iter()
        .filter_map(|(on, step)| on.then_some(step))
        .collect();
    let judged = crate::neko_dir::with_existing_cache_db(&folder.neko_dir, |db| {
        let settled = mtime.is_some_and(|m| {
            steps.iter().all(|&step| {
                crate::neko_dir::read_bulk_update_stamp(db, step.key())
                    .is_some_and(|(v, dm, _)| v == versions.of(step) && dm == m)
            })
        });
        if settled {
            FolderEstimate::Settled
        } else {
            FolderEstimate::Need { files_hint: crate::neko_dir::count_file_records(db) }
        }
    });
    // DBが読めなければ、実行してみないと分からないので「要る」に数える。
    judged.unwrap_or(FolderEstimate::Need { files_hint: 0 })
}

/// 全フォルダの見込み。`keep_going` が false になったら、そこまでの集計で返す（None）。
pub(super) fn estimate_all(
    folders: &[DbFolder],
    items: BulkItems,
    versions: &StampVersions,
    include_network: bool,
    keep_going: &dyn Fn() -> bool,
) -> Option<Estimate> {
    let mut est = Estimate::default();
    for folder in folders {
        if !keep_going() {
            return None;
        }
        est.add(estimate_folder(folder, items, versions, include_network));
    }
    Some(est)
}

/// 一括更新の、フォルダをまたいで共通の材料。
pub(super) struct BulkEnv {
    /// ID台帳・判定データの入った共有DB。
    pub spread_db: Arc<Mutex<Database>>,
    /// サムネの引っ越し（移動・改名の検出時）に使う。
    pub cache_root: PathBuf,
    /// 現設定のサムネの長辺とリサイズフィルタ。
    pub thumb_edge: u32,
    pub thumb_filter: crate::config::ResizeFilter,
    pub versions: StampVersions,
}

impl BulkEnv {
    /// 版は現設定から作る。
    pub(super) fn new(
        spread_db: Arc<Mutex<Database>>,
        cache_root: PathBuf,
        thumb_edge: u32,
        thumb_filter: crate::config::ResizeFilter,
    ) -> Self {
        let versions = StampVersions::current(thumb_edge, thumb_filter.thumbnail_cache_id());
        Self { spread_db, cache_root, thumb_edge, thumb_filter, versions }
    }
}

/// フォルダ1件の結末。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FolderStatus {
    /// 選んだ項目を最後まで処理した（スタンプで飛ばした項目を含む）。
    Done,
    /// 途中で止めた。
    Aborted,
    /// 元フォルダに届かない（外付けを外している・削除済み）。
    Unreachable,
    /// DBを開けなかった。
    DbUnavailable,
}

/// フォルダ1件の結果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FolderOutcome {
    pub status: FolderStatus,
    /// 対象ファイル数（アーカイブ＋生画像）。
    pub files: usize,
    /// スタンプが合っていて、中を見ずに飛ばした項目。
    pub stamped_skips: Vec<Step>,
    /// ID解決で新しく「DB内の重複の解決」に積んだ件数。
    pub id_pending_created: usize,
    /// 書き込み中の疑いで後回しにしたファイル数（この項目はスタンプを書かない）。
    pub id_unstable: usize,
    /// サムネを作った件数。
    pub thumb_generated: usize,
    /// サムネを作れなかった件数（読めない・壊れている等）。
    pub thumb_failed: usize,
    /// 判定データを書いた件数。
    pub hash_written: usize,
    /// ページ数・詳細列を書いた件数。
    pub meta_written: usize,
}

impl FolderOutcome {
    fn new(status: FolderStatus) -> Self {
        Self {
            status,
            files: 0,
            stamped_skips: Vec::new(),
            id_pending_created: 0,
            id_unstable: 0,
            thumb_generated: 0,
            thumb_failed: 0,
            hash_written: 0,
            meta_written: 0,
        }
    }
}

/// 判定データを書くときに、1回で渡すファイル数（進捗と中断を細かく見るため）。
const HASH_CHUNK: usize = 16;
/// ページ数・詳細列を1トランザクションで書く件数。
const META_WRITE_BATCH: usize = 32;
/// ID解決の結果を受け取る単位。
const ID_CHUNK: usize = 10;

/// フォルダのmtime（ナノ秒）。取れなければ None。
fn dir_mtime_ns(dir: &Path) -> Option<i64> {
    let t = std::fs::metadata(dir).ok()?.modified().ok()?;
    let d = t.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(d.as_nanos()).ok()
}

/// フォルダ直下の対象ファイル（アーカイブ＋生画像）。読み込み不能と記録済みで、記録が現物と一致するものは除く
/// （エクスプローラーの一覧と同じ顔ぶれ）。
fn target_files(dir: &Path, cache_db: &Arc<Mutex<Database>>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let archives: Vec<PathBuf> = crate::fs::dir::list_archives(dir)
        .into_iter()
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            !crate::neko_dir::is_invalid_and_current(cache_db, name, p)
        })
        .collect();
    let raw = crate::fs::dir::list_raw_images(dir);
    (archives, raw)
}

fn file_name_of(p: &Path) -> Option<String> {
    p.file_name().and_then(|n| n.to_str()).map(str::to_owned)
}

/// フォルダ1件を整え直す。`progress(項目, 済んだ数, 全数)` は項目の始めと、ファイルを処理するたびに呼ぶ。
/// 終えたら、一括更新で開いたDBを手放す。
pub(super) fn update_folder(
    env: &BulkEnv,
    folder: &DbFolder,
    items: BulkItems,
    keep_going: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(Step, usize, usize),
) -> FolderOutcome {
    let items = items.normalized();
    let dir = &folder.source_dir;
    if !dir.is_dir() {
        return FolderOutcome::new(FolderStatus::Unreachable);
    }
    // DBを開いた時点で、形式の更新（スキーマ移行・中断された生成の回収）が済む。
    let Some(cache_db) = crate::neko_dir::open_cache_db(&folder.neko_dir, dir) else {
        return FolderOutcome::new(FolderStatus::DbUnavailable);
    };
    let outcome = update_open_folder(env, dir, &cache_db, items, keep_going, progress);
    drop(cache_db);
    crate::neko_dir::release_cache_db_if_unused(&folder.neko_dir);
    outcome
}

fn update_open_folder(
    env: &BulkEnv,
    dir: &Path,
    cache_db: &Arc<Mutex<Database>>,
    items: BulkItems,
    keep_going: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(Step, usize, usize),
) -> FolderOutcome {
    let mut out = FolderOutcome::new(FolderStatus::Done);
    // スタンプと比べるmtimeは、処理の前に取る（処理中に増えた分は、次回mtimeが違って拾われる）。
    let mtime = dir_mtime_ns(dir);
    let (archives, raw) = target_files(dir, cache_db);
    out.files = archives.len() + raw.len();
    let stamped = |step: Step| -> bool {
        let Some(m) = mtime else { return false };
        crate::neko_dir::read_bulk_update_stamp(cache_db, step.key())
            .is_some_and(|(v, dm, _)| v == env.versions.of(step) && dm == m)
    };
    let stamp = |step: Step| {
        if let Some(m) = mtime {
            crate::neko_dir::write_bulk_update_stamp(cache_db, step.key(), env.versions.of(step), m, crate::file_identity::now_unix());
        }
    };
    let all: Vec<PathBuf> = archives.iter().chain(raw.iter()).cloned().collect();
    let raw_set: std::collections::HashSet<&PathBuf> = raw.iter().collect();
    let mut id_unstable: Vec<PathBuf> = Vec::new();

    if items.id {
        if stamped(Step::Id) {
            out.stamped_skips.push(Step::Id);
        } else {
            let total = all.len();
            progress(Step::Id, 0, total);
            let outcome = super::identity_worker::process_batch_with(
                &env.spread_db,
                &all,
                keep_going,
                crate::file_identity::now_unix(),
                ID_CHUNK,
                &|new_path, from_key| super::identity_worker::transplant_thumbnail_for_move(&env.cache_root, new_path, from_key),
                &mut |chunk| progress(Step::Id, chunk.processed.min(total), total),
            );
            out.id_pending_created = outcome.pending_created;
            out.id_unstable = outcome.unstable.len();
            if outcome.aborted {
                out.status = FolderStatus::Aborted;
                return out;
            }
            progress(Step::Id, total, total);
            if outcome.unstable.is_empty() {
                stamp(Step::Id);
            }
            id_unstable = outcome.unstable;
        }
    }

    if items.thumb {
        if stamped(Step::Thumb) {
            out.stamped_skips.push(Step::Thumb);
        } else {
            let total = all.len();
            progress(Step::Thumb, 0, total);
            for (i, path) in all.iter().enumerate() {
                if !keep_going() {
                    out.status = FolderStatus::Aborted;
                    return out;
                }
                // ID解決を後回しにしたファイルは作らない（移動したファイルのサムネを引っ越せるよう、解決を待つ。表示側の「検証中」と同じ）。
                if !id_unstable.contains(path) {
                    let selection = file_name_of(path)
                        .and_then(|name| crate::spread_state::read_thumbnail_selection(&env.spread_db, dir, &name));
                    match crate::cache::generate_thumb_into_db(
                        cache_db,
                        path,
                        raw_set.contains(path),
                        selection,
                        env.thumb_edge,
                        env.thumb_filter,
                    ) {
                        crate::cache::ThumbSyncOutcome::Generated => out.thumb_generated += 1,
                        crate::cache::ThumbSyncOutcome::Failed => out.thumb_failed += 1,
                        crate::cache::ThumbSyncOutcome::AlreadyCurrent | crate::cache::ThumbSyncOutcome::Busy => {}
                    }
                }
                progress(Step::Thumb, i + 1, total);
            }
            // 後回しにしたファイルが残っていれば、次回また見る。
            if id_unstable.is_empty() {
                stamp(Step::Thumb);
            }
        }
    }

    if items.hash {
        if stamped(Step::Hash) {
            out.stamped_skips.push(Step::Hash);
        } else {
            let names: Vec<String> = all.iter().filter_map(|p| file_name_of(p)).collect();
            let total = names.len();
            progress(Step::Hash, 0, total);
            let mut done = 0;
            for chunk in names.chunks(HASH_CHUNK) {
                if !keep_going() {
                    out.status = FolderStatus::Aborted;
                    return out;
                }
                let written = crate::thumb_hash_store::hash_files(
                    &env.spread_db,
                    dir,
                    chunk,
                    &|name| crate::neko_dir::read_thumb_unchecked(cache_db, name).map(|(_, jpeg)| jpeg),
                    keep_going,
                    None,
                );
                out.hash_written += written.len();
                done += chunk.len();
                progress(Step::Hash, done, total);
            }
            if !keep_going() {
                out.status = FolderStatus::Aborted;
                return out;
            }
            stamp(Step::Hash);
        }
    }

    if items.meta {
        if stamped(Step::Meta) {
            out.stamped_skips.push(Step::Meta);
        } else {
            let existing = crate::neko_dir::read_all_archive_meta(cache_db);
            let total = archives.len();
            progress(Step::Meta, 0, total);
            let mut rows = Vec::new();
            for (i, path) in archives.iter().enumerate() {
                if !keep_going() {
                    crate::neko_dir::merge_archive_meta_batch(cache_db, &rows);
                    out.meta_written += rows.len();
                    out.status = FolderStatus::Aborted;
                    return out;
                }
                let current = file_name_of(path).and_then(|name| existing.get(&name)).is_some_and(|row| {
                    row.is_current(crate::neko_dir::file_mtime(path), crate::neko_dir::file_size(path))
                });
                if !current && let Some(row) = super::tag_scan::read_archive_meta_write(path) {
                    rows.push(row);
                    if rows.len() >= META_WRITE_BATCH {
                        crate::neko_dir::merge_archive_meta_batch(cache_db, &rows);
                        out.meta_written += rows.len();
                        rows.clear();
                    }
                }
                progress(Step::Meta, i + 1, total);
            }
            crate::neko_dir::merge_archive_meta_batch(cache_db, &rows);
            out.meta_written += rows.len();
            stamp(Step::Meta);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Tmp(PathBuf);
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn tmp(tag: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!(
            "nekoviewer_bulk_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }

    /// 画像1枚入りのzipを書く。
    fn write_zip(path: &Path) {
        use std::io::Write;
        let f = std::fs::File::create(path).unwrap();
        let mut z = ::zip::ZipWriter::new(f);
        let opt = ::zip::write::SimpleFileOptions::default().compression_method(::zip::CompressionMethod::Stored);
        let mut png = Vec::new();
        image::RgbImage::from_pixel(4, 4, image::Rgb([200, 10, 10]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        z.start_file("001.png", opt).unwrap();
        z.write_all(&png).unwrap();
        z.start_file("002.png", opt).unwrap();
        z.write_all(&png).unwrap();
        z.finish().unwrap();
    }

    fn env_for(spread_db: Arc<Mutex<Database>>, cache_root: PathBuf) -> BulkEnv {
        BulkEnv::new(spread_db, cache_root, 64, crate::config::ResizeFilter::Triangle)
    }

    fn spread_db(dir: &Path) -> Arc<Mutex<Database>> {
        Arc::new(Mutex::new(Database::create(dir.join("spread.redb")).unwrap()))
    }

    #[test]
    fn normalized_adds_prerequisites() {
        let n = BulkItems { id: false, thumb: false, hash: true, meta: false }.normalized();
        assert_eq!(n, BulkItems { id: true, thumb: true, hash: true, meta: false });
        let n = BulkItems { id: false, thumb: true, hash: false, meta: true }.normalized();
        assert_eq!(n, BulkItems { id: true, thumb: true, hash: false, meta: true });
        let n = BulkItems { id: false, thumb: false, hash: false, meta: true }.normalized();
        assert_eq!(n, BulkItems { id: false, thumb: false, hash: false, meta: true });
        assert!(!BulkItems { id: false, thumb: false, hash: false, meta: false }.any());
    }

    #[test]
    fn hash_version_follows_thumb_settings() {
        let a = StampVersions::current(256, 2);
        let b = StampVersions::current(384, 2);
        assert_ne!(a.thumb, b.thumb);
        assert_ne!(a.hash, b.hash);
        assert_eq!(a.id, b.id);
    }

    #[test]
    fn lists_folders_and_releases_db() {
        let root = tmp("list");
        let cache_root = root.0.join("cache");
        let src = root.0.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let nd = crate::neko_dir::neko_dir_for_root(&src, &cache_root);
        let db = crate::neko_dir::open_cache_db(&nd, &src).unwrap();
        // 開いている間は一覧のハンドルから読める。持ち主がいる間は手放さない。
        let listed = list_db_folders(&cache_root);
        assert_eq!(listed, vec![DbFolder { neko_dir: nd.clone(), source_dir: src.clone() }]);
        assert!(!crate::neko_dir::release_cache_db_if_unused(&nd));
        drop(db);
        assert!(crate::neko_dir::release_cache_db_if_unused(&nd));
        // 手放した後も、一時的に開いて読める。読んだだけでは一覧に残らない。
        assert_eq!(list_db_folders(&cache_root).len(), 1);
        assert!(!crate::neko_dir::release_cache_db_if_unused(&nd));
        // cache.redb の無いディレクトリは対象外。
        std::fs::create_dir_all(cache_root.join("empty")).unwrap();
        assert_eq!(list_db_folders(&cache_root).len(), 1);
    }

    #[test]
    fn unreachable_folder_is_reported() {
        let root = tmp("unreach");
        let env = env_for(spread_db(&root.0), root.0.join("cache"));
        let folder = DbFolder { neko_dir: root.0.join("cache/x"), source_dir: root.0.join("gone") };
        let out = update_folder(&env, &folder, BulkItems::ALL, &|| true, &mut |_, _, _| {});
        assert_eq!(out.status, FolderStatus::Unreachable);
    }

    #[test]
    fn meta_is_written_then_stamp_skips_and_new_file_reopens() {
        let root = tmp("meta");
        let cache_root = root.0.join("cache");
        let src = root.0.join("src");
        std::fs::create_dir_all(&src).unwrap();
        write_zip(&src.join("a.zip"));
        let nd = crate::neko_dir::neko_dir_for_root(&src, &cache_root);
        drop(crate::neko_dir::open_cache_db(&nd, &src).unwrap());
        crate::neko_dir::release_cache_db_if_unused(&nd);
        let env = env_for(spread_db(&root.0), cache_root.clone());
        let folder = DbFolder { neko_dir: nd.clone(), source_dir: src.clone() };
        let items = BulkItems { id: false, thumb: false, hash: false, meta: true };

        let out = update_folder(&env, &folder, items, &|| true, &mut |_, _, _| {});
        assert_eq!(out.status, FolderStatus::Done);
        assert_eq!(out.meta_written, 1);
        assert!(out.stamped_skips.is_empty());
        let db = crate::neko_dir::open_cache_db(&nd, &src).unwrap();
        assert_eq!(crate::neko_dir::read_all_archive_meta(&db).get("a.zip").map(|r| r.page_count), Some(2));
        drop(db);
        crate::neko_dir::release_cache_db_if_unused(&nd);

        // 2回目: スタンプが合うので中を見ない。
        let out = update_folder(&env, &folder, items, &|| true, &mut |_, _, _| {});
        assert_eq!(out.stamped_skips, vec![Step::Meta]);
        assert_eq!(out.meta_written, 0);

        // ファイルが増えるとフォルダのmtimeが変わり、スタンプが外れる。済んだファイルは飛ばし、増えた分だけ書く。
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_zip(&src.join("b.zip"));
        let out = update_folder(&env, &folder, items, &|| true, &mut |_, _, _| {});
        assert!(out.stamped_skips.is_empty());
        assert_eq!(out.meta_written, 1);

        // 版が変われば、スタンプは外れる。
        let env2 = BulkEnv { versions: StampVersions { meta: env.versions.meta + 1, ..env.versions }, ..env };
        let out = update_folder(&env2, &folder, items, &|| true, &mut |_, _, _| {});
        assert!(out.stamped_skips.is_empty());
        assert_eq!(out.meta_written, 0);
    }

    #[test]
    fn abort_keeps_done_part_and_writes_no_stamp() {
        let root = tmp("abort");
        let cache_root = root.0.join("cache");
        let src = root.0.join("src");
        std::fs::create_dir_all(&src).unwrap();
        for n in ["a.zip", "b.zip", "c.zip"] {
            write_zip(&src.join(n));
        }
        let nd = crate::neko_dir::neko_dir_for_root(&src, &cache_root);
        let env = env_for(spread_db(&root.0), cache_root.clone());
        let folder = DbFolder { neko_dir: nd.clone(), source_dir: src.clone() };
        let items = BulkItems { id: false, thumb: false, hash: false, meta: true };

        // 2件目の前で止める（keep_going は各ファイルの前に1回呼ばれる）。
        let calls = AtomicUsize::new(0);
        let keep = || calls.fetch_add(1, Ordering::SeqCst) < 2;
        let out = update_folder(&env, &folder, items, &keep, &mut |_, _, _| {});
        assert_eq!(out.status, FolderStatus::Aborted);
        assert_eq!(out.meta_written, 2);

        // 続き: 済んだ2件は飛ばし、残りの1件だけ書く。
        let out = update_folder(&env, &folder, items, &|| true, &mut |_, _, _| {});
        assert_eq!(out.status, FolderStatus::Done);
        assert!(out.stamped_skips.is_empty());
        assert_eq!(out.meta_written, 1);
    }

    #[test]
    fn id_step_resolves_and_stamps() {
        let root = tmp("id");
        let cache_root = root.0.join("cache");
        let src = root.0.join("src");
        std::fs::create_dir_all(&src).unwrap();
        write_zip(&src.join("a.zip"));
        // 書き込み中の判定（mtimeが新しすぎる）を避けるため、mtimeを過去にする。
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(src.join("a.zip")).unwrap().set_modified(old).unwrap();
        let nd = crate::neko_dir::neko_dir_for_root(&src, &cache_root);
        let spread = spread_db(&root.0);
        let env = env_for(spread.clone(), cache_root.clone());
        let folder = DbFolder { neko_dir: nd.clone(), source_dir: src.clone() };
        let items = BulkItems { id: true, thumb: false, hash: false, meta: false };

        let out = update_folder(&env, &folder, items, &|| true, &mut |_, _, _| {});
        assert_eq!(out.status, FolderStatus::Done);
        assert_eq!(out.id_unstable, 0);
        let key = crate::spread_state::make_key(&src, "a.zip");
        assert!(crate::file_identity::lookup(&spread, &key).is_some());

        let out = update_folder(&env, &folder, items, &|| true, &mut |_, _, _| {});
        assert_eq!(out.stamped_skips, vec![Step::Id]);
    }

    /// mtimeを過去にする（ID解決の「書き込み中」判定を避ける）。
    fn age(path: &Path) {
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(path).unwrap().set_modified(old).unwrap();
    }

    #[test]
    fn thumb_and_hash_steps_generate_then_stamp() {
        let root = tmp("thumb");
        let cache_root = root.0.join("cache");
        let src = root.0.join("src");
        std::fs::create_dir_all(&src).unwrap();
        for n in ["a.zip", "b.zip"] {
            write_zip(&src.join(n));
            age(&src.join(n));
        }
        let nd = crate::neko_dir::neko_dir_for_root(&src, &cache_root);
        let spread = spread_db(&root.0);
        let env = env_for(spread.clone(), cache_root.clone());
        let folder = DbFolder { neko_dir: nd.clone(), source_dir: src.clone() };
        // 判定データだけ選んでも、前提のIDとサムネが走る。
        let items = BulkItems { id: false, thumb: false, hash: true, meta: false };

        let mut steps = Vec::new();
        let out = update_folder(&env, &folder, items, &|| true, &mut |s, _, _| {
            if steps.last() != Some(&s) {
                steps.push(s);
            }
        });
        assert_eq!(out.status, FolderStatus::Done);
        assert_eq!(steps, vec![Step::Id, Step::Thumb, Step::Hash]);
        assert_eq!((out.thumb_generated, out.thumb_failed), (2, 0));
        assert_eq!(out.hash_written, 2);
        let db = crate::neko_dir::open_cache_db(&nd, &src).unwrap();
        assert!(!crate::neko_dir::thumbnail_needs_regeneration(&db, "a.zip", env.thumb_edge, env.thumb_filter.thumbnail_cache_id()));
        drop(db);
        crate::neko_dir::release_cache_db_if_unused(&nd);

        // 2回目: 全部スタンプで飛ぶ。
        let out = update_folder(&env, &folder, items, &|| true, &mut |_, _, _| {});
        assert_eq!(out.stamped_skips, vec![Step::Id, Step::Thumb, Step::Hash]);

        // サムネの設定が変わると、サムネを作り直す（IDはスタンプで飛ぶ）。判定データも、サムネ画像の中身が変わるので作り直す
        // （`thumb_hash_store` は画像の照合値で鮮度を見る）。
        let env2 = BulkEnv::new(spread.clone(), cache_root.clone(), 96, crate::config::ResizeFilter::Triangle);
        let out = update_folder(&env2, &folder, items, &|| true, &mut |_, _, _| {});
        assert_eq!(out.stamped_skips, vec![Step::Id]);
        assert_eq!(out.thumb_generated, 2);
        assert_eq!(out.hash_written, 2);
    }

    /// 照合値の作り方の版も、判定データの版に効く（旧版のスタンプが付いたフォルダも、1回は見直す）。
    #[test]
    fn hash_stamp_version_depends_on_the_thumb_key_version() {
        let v = StampVersions::current(256, 2);
        let without_key_version = (u64::from(crate::thumb_hash::HASH_VERSION) << 56) ^ v.thumb;
        assert_ne!(v.hash, without_key_version);
    }

    #[test]
    fn broken_archive_counts_as_thumb_failure() {
        let root = tmp("broken");
        let cache_root = root.0.join("cache");
        let src = root.0.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("bad.zip"), b"not a zip").unwrap();
        age(&src.join("bad.zip"));
        let nd = crate::neko_dir::neko_dir_for_root(&src, &cache_root);
        let env = env_for(spread_db(&root.0), cache_root.clone());
        let folder = DbFolder { neko_dir: nd, source_dir: src };
        let items = BulkItems { id: false, thumb: true, hash: false, meta: false };
        let out = update_folder(&env, &folder, items, &|| true, &mut |_, _, _| {});
        assert_eq!(out.status, FolderStatus::Done);
        assert_eq!((out.thumb_generated, out.thumb_failed), (0, 1));
    }

    #[test]
    fn estimate_follows_stamps_offline_and_items() {
        let root = tmp("est");
        let cache_root = root.0.join("cache");
        let src = root.0.join("src");
        std::fs::create_dir_all(&src).unwrap();
        write_zip(&src.join("a.zip"));
        let nd = crate::neko_dir::neko_dir_for_root(&src, &cache_root);
        let env = env_for(spread_db(&root.0), cache_root.clone());
        let folder = DbFolder { neko_dir: nd.clone(), source_dir: src.clone() };
        let meta = BulkItems { id: false, thumb: false, hash: false, meta: true };
        let both = BulkItems { id: true, thumb: false, hash: false, meta: true };

        // スタンプが無いうちは要る。
        drop(crate::neko_dir::open_cache_db(&nd, &src).unwrap());
        crate::neko_dir::release_cache_db_if_unused(&nd);
        assert!(matches!(estimate_folder(&folder, meta, &env.versions, false), FolderEstimate::Need { .. }));
        // ページ数だけ済ませると、ページ数だけの見込みは済み・IDも含めると要る。
        update_folder(&env, &folder, meta, &|| true, &mut |_, _, _| {});
        assert_eq!(estimate_folder(&folder, meta, &env.versions, false), FolderEstimate::Settled);
        assert!(matches!(estimate_folder(&folder, both, &env.versions, false), FolderEstimate::Need { .. }));
        // 見込みでDBを開いても、一覧に残らない。
        assert!(!crate::neko_dir::release_cache_db_if_unused(&nd));

        // 届かないフォルダ。
        let gone = DbFolder { neko_dir: nd.clone(), source_dir: root.0.join("gone") };
        assert_eq!(estimate_folder(&gone, meta, &env.versions, false), FolderEstimate::Offline);

        let mut est = Estimate::default();
        est.add(FolderEstimate::Need { files_hint: 5 });
        est.add(FolderEstimate::Settled);
        est.add(FolderEstimate::Offline);
        est.add(FolderEstimate::NetworkSkipped);
        assert_eq!(est, Estimate { total: 4, need: 1, settled: 1, offline: 1, network_skipped: 1, files_hint: 5 });
        assert_eq!(estimate_all(&[folder.clone()], meta, &env.versions, false, &|| false), None);
    }

    #[cfg(unix)]
    #[test]
    fn network_folder_is_skipped_without_access() {
        let gvfs = crate::fs::mount::gvfs_dir().join("smb-share:server=x,share=y").join("comics");
        assert!(is_network_folder(&gvfs));
        let folder = DbFolder { neko_dir: PathBuf::from("/nonexistent"), source_dir: gvfs };
        let v = StampVersions::current(64, 2);
        assert_eq!(estimate_folder(&folder, BulkItems::ALL, &v, false), FolderEstimate::NetworkSkipped);
        // 対象に含めると、届かないので Offline。
        assert_eq!(estimate_folder(&folder, BulkItems::ALL, &v, true), FolderEstimate::Offline);
    }
}

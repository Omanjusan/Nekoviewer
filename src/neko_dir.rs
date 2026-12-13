use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use sha2::{Digest, Sha256};

use crate::config::AppConfig;
use crate::fs::archive::meta::{DetailKinds, DetailMeta};

/// サムネキャッシュテーブル: キー=ファイル名, バリュー=(source_mtime_secs: i64, jpeg_blob: Vec<u8>)
pub const THUMBS_TABLE: TableDefinition<&str, (i64, &[u8])> = TableDefinition::new("thumbs");
/// サムネイルJPEGの生成元entry_name。空文字は従来のデフォルト（先頭画像）。
pub const THUMB_SOURCES_TABLE: TableDefinition<&str, &str> = TableDefinition::new("thumb_sources_v1");
/// 実行中の旧ワーカーが設定変更後のJPEGを上書きしないための期待生成元。
pub const THUMB_DESIRED_SOURCES_TABLE: TableDefinition<&str, &str> =
    TableDefinition::new("thumb_desired_sources_v1");
/// サムネイルJPEGを生成した時の長辺サイズ。未登録の既存レコードは旧仕様の256pxとみなす。
pub const THUMB_EDGES_TABLE: TableDefinition<&str, u32> = TableDefinition::new("thumb_edges_v1");
/// サムネイルJPEG生成時のリサイズフィルタ安定ID。未登録は旧形式のため不明とみなす。
pub const THUMB_FILTERS_TABLE: TableDefinition<&str, u32> = TableDefinition::new("thumb_filters_v1");
/// ファイル単位の生成状態。
/// value=(status, token, generated_at, updated_at, target_edge, target_filter, target_mtime)
pub const THUMB_STATES_TABLE: TableDefinition<&str, (u8, u64, i64, i64, u32, u32, i64)> =
    TableDefinition::new("thumb_states_v2");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ThumbnailStatus {
    Missing = 1,
    Processing = 2,
    Current = 3,
    Stale = 4,
}

impl ThumbnailStatus {
    fn from_id(id: u8) -> Self {
        match id {
            2 => Self::Processing,
            3 => Self::Current,
            4 => Self::Stale,
            _ => Self::Missing,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThumbnailRecordState {
    pub status: ThumbnailStatus,
    pub token: u64,
    pub generated_at: i64,
    pub updated_at: i64,
    pub target_edge: u32,
    pub target_filter: u32,
    pub target_mtime: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThumbnailGenerationState {
    pub requested_edge: u32,
    pub requested_filter: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThumbnailProgress {
    pub current: usize,
    pub replacing_old: bool,
}

/// 非画像ZIPマーカーテーブル: キー=ファイル名, バリュー=source_mtime_secs: i64
pub const INVALID_TABLE: TableDefinition<&str, i64> = TableDefinition::new("invalid");

/// ファイル索引テーブル（検索機能用）: キー=ファイル名, バリュー=(mtime_secs: i64, size_bytes: u64)
/// サムネ生成が完了したファイルのみ記録される（サムネ未取得ファイルは検索対象外）。
pub const FILES_TABLE: TableDefinition<&str, (i64, u64)> = TableDefinition::new("files");

/// アーカイブ情報テーブル（リストの「ページ数」「詳細」列用）: キー=ファイル名,
/// バリュー=(mtime_secs, size_bytes, page_count, detail_flags)。
/// ビューアーを開いた時点で書く再計算可能なキャッシュ。mtime・sizeが現物と違う行は無効として扱う。
/// detail_flags: 0=詳細は未確認、1=確認済みで無し、2=確認済みで有り。
pub const ARCHIVE_META_TABLE: TableDefinition<&str, (i64, u64, u32, u8)> =
    TableDefinition::new("archive_meta_v1");

/// 公開評価テーブル（リストの「公開評価」列用。info.txt の `Rating:`）: キー=ファイル名,
/// バリュー=(mtime_secs, size_bytes, rating_x100)。rating_x100 は評価を100倍した整数（4.82 → 482）で、
/// `u32::MAX` は「確認済みで評価なし」。行が無いか、mtime・sizeが現物（`ARCHIVE_META_TABLE` の行）と違うときは未確認。
/// `ARCHIVE_META_TABLE` の値の型は変えられない（既存DBが開けなくなる）ので、別の表にしてある。
pub const ARCHIVE_RATING_TABLE: TableDefinition<&str, (i64, u64, u32)> = TableDefinition::new("archive_rating_v1");

/// タグ自動抽出の「処理済み」スタンプ表（インクリメンタル走査用）: キー=ファイル名, バリュー=(mtime_secs, size_bytes)。
/// 試用の確定時（と、確定を経ない0件の走査の完了時）にだけ書く。行が無いか、mtime・sizeが現物と違うファイルは未処理。
/// 不採用にした候補のファイルも処理済み（再び出したいときは全ファイル走査）。消す操作は設けない。
pub const TAG_SCANNED_TABLE: TableDefinition<&str, (i64, u64)> = TableDefinition::new("tag_scanned_v1");

/// 逆引き用テーブル: キー="source_dir"固定, バリュー=このDBに対応する実ディレクトリの絶対パス文字列。
/// neko_dir_for() が一方向ハッシュのため、DBファイル単体からPWDを算出するにはこれが要る。
const SOURCE_DIR_TABLE: TableDefinition<&str, &str> = TableDefinition::new("source_dir");
const SOURCE_DIR_KEY: &str = "source_dir";

/// メタ情報テーブル: キー="schema_version"等の固定文字列, バリュー=u32
const META_TABLE: TableDefinition<&str, u32> = TableDefinition::new("meta");
const SCHEMA_VERSION_KEY: &str = "schema_version";

/// サムネ生成ロジック（Exif Orientation対応等）を変えてキャッシュ済みJPEG blobの
/// 中身が古い前提と食い違うようになった時にインクリメントする。アプリのバージョン
/// (Cargo.toml)とは無関係の、DBスキーマ専用の値。
const SCHEMA_VERSION: u32 = 2;

/// dir に対応するキャッシュディレクトリのパスを返す（まだ作成しない）。
pub fn neko_dir_for(dir: &Path, config: &AppConfig) -> Option<PathBuf> {
    Some(neko_dir_for_root(dir, &config.cache_root()?))
}

/// dir に対応するキャッシュディレクトリのパスを、cache_root を直接指定して返す。
/// バックグラウンドスレッドなど AppConfig（非Send/Clone）を持ち込めない文脈から使う
/// （検索ワーカー等）。cache_root は呼び出し側が事前に config.cache_root() で取得しておく。
pub fn neko_dir_for_root(dir: &Path, cache_root: &Path) -> PathBuf {
    let key = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let hash = sha256_hex(key.to_string_lossy().as_bytes());
    cache_root.join(hash)
}

/// プロセス内で開いた cache.redb のレジストリ（メモリ上のみ。ディスクには何も作らない）。
/// redb は同一ファイルの多重オープンを排他ロックで拒否するため、ワーカーのキューに
/// 旧 Arc が残っている間に同じフォルダへ戻ると再オープンが失敗して cache_db=None になる。
/// 一度開いたDBはセッション中ここに保持して使い回し、再オープン自体を発生させない。
static OPEN_DBS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<Database>>>>> = OnceLock::new();

/// cache.redb が既に存在する場合のみ開いて返す。無ければ None（作成しない）。
/// 対象ファイルの無いフォルダに空DBを量産しないための入口。
pub fn open_cache_db_if_exists(neko_dir: &Path, source_dir: &Path) -> Option<Arc<Mutex<Database>>> {
    if !neko_dir.join("cache.redb").exists() {
        return None;
    }
    open_cache_db(neko_dir, source_dir)
}

/// フォルダのDBが無いときの扱い。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IfMissing {
    /// 作らずに None を返す（読むだけのとき）。
    Skip,
    /// 作る（記録を書くとき）。
    Create,
}

/// `dir` の cache.redb を返す。`held` は呼び出し側が持っている参照（フォルダ, DB）で、`dir` のものならそのまま使う。
/// 横断表示（お気に入り・検索・類似など）の間、画面は表示中フォルダの参照を外している。
/// そのときも「表示中のフォルダだから」と諦めず、ほかのフォルダと同じに開き直す。
pub fn cache_db_for_dir(
    dir: &Path,
    held: (&Path, Option<&Arc<Mutex<Database>>>),
    cache_root: Option<&Path>,
    if_missing: IfMissing,
) -> Option<Arc<Mutex<Database>>> {
    if dir == held.0
        && let Some(db) = held.1
    {
        return Some(Arc::clone(db));
    }
    let neko_dir = neko_dir_for_root(dir, cache_root?);
    match if_missing {
        IfMissing::Skip => open_cache_db_if_exists(&neko_dir, dir),
        IfMissing::Create => open_cache_db(&neko_dir, dir),
    }
}

/// キャッシュディレクトリ以下の cache.redb を開いて返す。
/// ディレクトリが存在しなければ作成する。失敗時は None。
/// 同じDBを既に開いている場合はレジストリの既存ハンドルを返す。
/// source_dir は検索機能の逆引き（DB→PWD）用に SOURCE_DIR_TABLE へ記録する。
pub fn open_cache_db(neko_dir: &Path, source_dir: &Path) -> Option<Arc<Mutex<Database>>> {
    let db_path = neko_dir.join("cache.redb");
    let registry = OPEN_DBS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut registry = registry.lock().ok()?;
    if let Some(db) = registry.get(&db_path) {
        return Some(Arc::clone(db));
    }
    std::fs::create_dir_all(neko_dir).ok()?;
    let db = Database::create(&db_path).ok()?;
    // テーブルを初期化（存在しなければ作成）
    {
        let tx = db.begin_write().ok()?;
        tx.open_table(INVALID_TABLE).ok()?;
        tx.open_table(THUMBS_TABLE).ok()?;
        tx.open_table(THUMB_SOURCES_TABLE).ok()?;
        tx.open_table(THUMB_DESIRED_SOURCES_TABLE).ok()?;
        tx.open_table(THUMB_EDGES_TABLE).ok()?;
        tx.open_table(THUMB_FILTERS_TABLE).ok()?;
        tx.open_table(THUMB_STATES_TABLE).ok()?;
        tx.open_table(FILES_TABLE).ok()?;
        tx.open_table(ARCHIVE_META_TABLE).ok()?;
        tx.open_table(ARCHIVE_RATING_TABLE).ok()?;
        tx.open_table(TAG_SCANNED_TABLE).ok()?;
        {
            let mut source_dir_table = tx.open_table(SOURCE_DIR_TABLE).ok()?;
            let abs = source_dir.to_string_lossy();
            let _ = source_dir_table.insert(SOURCE_DIR_KEY, abs.as_ref());
        }
        tx.commit().ok()?;
    }
    enforce_schema_version(&db);
    let db = Arc::new(Mutex::new(db));
    registry.insert(db_path, Arc::clone(&db));
    Some(db)
}

/// このDBファイルが対応する実ディレクトリの絶対パスを返す（PWDの逆引き）。
/// 検索機能で「cache.redb一覧→対応PWD」を辿るために使う。
pub fn dir_for_db(db: &Arc<Mutex<Database>>) -> Option<PathBuf> {
    let db = db.lock().ok()?;
    let tx = db.begin_read().ok()?;
    let table = tx.open_table(SOURCE_DIR_TABLE).ok()?;
    let guard = table.get(SOURCE_DIR_KEY).ok()??;
    Some(PathBuf::from(guard.value()))
}

/// 移行も回収も要らない状態かを、読み取りだけで判定する（要らなければ書き込み・全キー走査を省く）。
/// スキーマ版が現行で、中断されたprocessingが残っていなければ true。
/// 状態表は小さい行だけなので軽い。THUMBS_TABLEはJPEG本体を抱えており、全キー走査はファイル全体の
/// 読み出しになる（コールドの数十MBのDBで数十ms）ため、通常の起動ではここで済ませる。
fn schema_is_settled(db: &Database) -> bool {
    let Ok(tx) = db.begin_read() else { return false };
    let version_ok = tx.open_table(META_TABLE).ok()
        .and_then(|meta| meta.get(SCHEMA_VERSION_KEY).ok().flatten().map(|v| v.value()))
        == Some(SCHEMA_VERSION);
    if !version_ok { return false; }
    let Ok(states) = tx.open_table(THUMB_STATES_TABLE) else { return false };
    let Ok(iter) = states.iter() else { return false };
    !iter.flatten().any(|item| decode_thumbnail_state(item.1.value()).status == ThumbnailStatus::Processing)
}

/// 旧形式のJPEGを保持したままv2状態へ移行する。
/// 中断されたprocessingもここで回収し、次回訪問時に再生成できる状態へ戻す。
fn enforce_schema_version(db: &Database) {
    if schema_is_settled(db) { return; }
    let Ok(tx) = db.begin_write() else { return };
    let now = unix_timestamp_secs();
    let thumb_keys: Vec<String> = {
        let Ok(thumbs) = tx.open_table(THUMBS_TABLE) else { return };
        thumbs.iter().ok().into_iter().flatten().flatten()
            .map(|item| item.0.value().to_owned())
            .collect()
    };
    let existing_keys: std::collections::HashSet<&str> =
        thumb_keys.iter().map(String::as_str).collect();
    {
        let Ok(mut states) = tx.open_table(THUMB_STATES_TABLE) else { return };
        for key in &thumb_keys {
            if states.get(key.as_str()).ok().flatten().is_none() {
                let _ = states.insert(
                    key.as_str(),
                    (ThumbnailStatus::Stale as u8, 0, 0, now, 0, 0, 0),
                );
            }
        }
        let processing: Vec<(String, ThumbnailRecordState)> = states.iter().ok()
            .into_iter().flatten().flatten()
            .filter_map(|item| {
                let state = decode_thumbnail_state(item.1.value());
                (state.status == ThumbnailStatus::Processing)
                    .then(|| (item.0.value().to_owned(), state))
            })
            .collect();
        for (key, state) in processing {
            let recovered = if existing_keys.contains(key.as_str()) {
                ThumbnailStatus::Stale
            } else {
                ThumbnailStatus::Missing
            };
            let _ = states.insert(
                key.as_str(),
                encode_thumbnail_state(ThumbnailRecordState {
                    status: recovered,
                    updated_at: now,
                    ..state
                }),
            );
        }
    }
    if let Ok(mut meta) = tx.open_table(META_TABLE) {
        let _ = meta.insert(SCHEMA_VERSION_KEY, SCHEMA_VERSION);
    }
    let _ = tx.commit();
}

fn unix_timestamp_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs().min(i64::MAX as u64) as i64)
        .unwrap_or(0)
}

fn decode_thumbnail_state(value: (u8, u64, i64, i64, u32, u32, i64)) -> ThumbnailRecordState {
    ThumbnailRecordState {
        status: ThumbnailStatus::from_id(value.0),
        token: value.1,
        generated_at: value.2,
        updated_at: value.3,
        target_edge: value.4,
        target_filter: value.5,
        target_mtime: value.6,
    }
}

fn encode_thumbnail_state(state: ThumbnailRecordState) -> (u8, u64, i64, i64, u32, u32, i64) {
    (
        state.status as u8,
        state.token,
        state.generated_at,
        state.updated_at,
        state.target_edge,
        state.target_filter,
        state.target_mtime,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    const TRIANGLE: u32 = 2;
    const LANCZOS3: u32 = 4;

    fn unique_test_db_path(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nekoviewer_test_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("cache.redb")
    }

    /// open_cache_db に渡す neko_dir（キャッシュ先ディレクトリ）用のユニークな未作成パスを返す。
    /// ディレクトリ自体は open_cache_db 側が作成する。
    fn unique_test_neko_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "nekoviewer_test_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        ))
    }

    #[test]
    fn cache_db_for_dir_reopens_the_current_folder_when_the_held_handle_was_dropped() {
        let root = unique_test_neko_dir("for_dir");
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let cache = root.join("cache");
        let cache = Some(cache.as_path());

        // 読むだけなら、DBの無いフォルダに空のDBを作らない。
        assert!(cache_db_for_dir(&a, (&a, None), cache, IfMissing::Skip).is_none());
        assert!(!neko_dir_for_root(&a, cache.unwrap()).exists());

        let db = cache_db_for_dir(&a, (&a, None), cache, IfMissing::Create).expect("書くときは作る");
        // 参照を外していても（横断表示の間）、同じDBに届く。
        let again = cache_db_for_dir(&a, (&a, None), cache, IfMissing::Skip).expect("開き直せる");
        assert!(Arc::ptr_eq(&db, &again));

        // 手元の参照は、そのフォルダのときだけ使う。別フォルダには渡さない。
        assert!(Arc::ptr_eq(&db, &cache_db_for_dir(&a, (&a, Some(&db)), None, IfMissing::Skip).unwrap()));
        assert!(cache_db_for_dir(&b, (&a, Some(&db)), cache, IfMissing::Skip).is_none());
        let other = cache_db_for_dir(&b, (&a, Some(&db)), cache, IfMissing::Create).unwrap();
        assert!(!Arc::ptr_eq(&db, &other));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn enforce_schema_version_preserves_legacy_thumb_as_stale() {
        let db_path = unique_test_db_path("schema_version");
        let db = Database::create(&db_path).unwrap();
        {
            let tx = db.begin_write().unwrap();
            tx.open_table(THUMBS_TABLE).unwrap();
            tx.open_table(META_TABLE).unwrap();
            tx.commit().unwrap();
        }

        {
            let tx = db.begin_write().unwrap();
            let mut thumbs = tx.open_table(THUMBS_TABLE).unwrap();
            thumbs.insert("a.zip", (100i64, b"jpeg-bytes".as_slice())).unwrap();
            drop(thumbs);
            tx.commit().unwrap();
        }
        enforce_schema_version(&db);
        {
            let tx = db.begin_read().unwrap();
            let thumbs = tx.open_table(THUMBS_TABLE).unwrap();
            assert!(thumbs.get("a.zip").unwrap().is_some(), "旧JPEGを保持する");
            let states = tx.open_table(THUMB_STATES_TABLE).unwrap();
            let state = decode_thumbnail_state(states.get("a.zip").unwrap().unwrap().value());
            assert_eq!(state.status, ThumbnailStatus::Stale);
            let meta = tx.open_table(META_TABLE).unwrap();
            assert_eq!(meta.get(SCHEMA_VERSION_KEY).unwrap().unwrap().value(), SCHEMA_VERSION);
        }

        drop(db);
        let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
    }

    #[test]
    fn dir_for_db_round_trips_source_dir() {
        let neko_dir = unique_test_neko_dir("source_dir_roundtrip");
        let source_dir = PathBuf::from("/tmp/fake_source_dir_for_test");
        let db = open_cache_db(&neko_dir, &source_dir).expect("db should open");

        let recovered = dir_for_db(&db).expect("source dir should be recorded");
        assert_eq!(recovered, source_dir);

        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn thumb_source_roundtrips_default_and_registered_entry() {
        let neko_dir = unique_test_neko_dir("thumb_source_roundtrip");
        let source_dir = PathBuf::from("/tmp/fake_source_dir_for_thumb_source");
        let db = open_cache_db(&neko_dir, &source_dir).expect("db should open");

        assert!(read_thumb_source(&db, "book.zip").is_none());
        write_thumb_source(&db, "book.zip", Some("pages/cover.jpg"));
        assert_eq!(read_thumb_source(&db, "book.zip").as_deref(), Some("pages/cover.jpg"));
        write_thumb_source(&db, "book.zip", None);
        assert_eq!(read_thumb_source(&db, "book.zip").as_deref(), Some(""));

        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn remove_thumb_deletes_jpeg_and_source_only() {
        let neko_dir = unique_test_neko_dir("remove_thumb");
        let source_dir = PathBuf::from("/tmp/fake_source_dir_for_remove_thumb");
        let db = open_cache_db(&neko_dir, &source_dir).expect("db should open");
        write_thumb(&db, "book.zip", 100, b"jpeg-bytes");
        write_thumb_source(&db, "book.zip", Some("left\0pages/cover.jpg"));
        write_file_record(&db, "book.zip", 100, 1234);

        remove_thumb(&db, "book.zip");

        assert!(read_thumb_unchecked(&db, "book.zip").is_none());
        assert!(read_thumb_source(&db, "book.zip").is_none());
        {
            let db = db.lock().unwrap();
            let tx = db.begin_read().unwrap();
            let table = tx.open_table(FILES_TABLE).unwrap();
            assert_eq!(table.get("book.zip").unwrap().unwrap().value(), (100, 1234));
        }
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn clear_folder_thumbs_removes_every_thumb_row_and_keeps_other_records() {
        let neko_dir = unique_test_neko_dir("clear_folder_thumbs");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_source_dir_for_clear_folder_thumbs")).expect("db should open");
        write_thumb(&db, "a.zip", 100, b"jpeg-a");
        write_thumb(&db, "b.zip", 200, b"jpeg-b");
        write_thumb_source(&db, "a.zip", Some("left\0pages/cover.jpg"));
        // JPEG が無く生成元の記録だけ残っているファイルも、1件として数えて消す。
        write_thumb_source(&db, "c.zip", None);
        write_file_record(&db, "a.zip", 100, 1234);

        assert_eq!(clear_folder_thumbs(&db), 3);

        for name in ["a.zip", "b.zip", "c.zip"] {
            assert!(read_thumb_unchecked(&db, name).is_none(), "{name}");
            assert!(read_thumb_source(&db, name).is_none(), "{name}");
        }
        {
            let db = db.lock().unwrap();
            let tx = db.begin_read().unwrap();
            let table = tx.open_table(FILES_TABLE).unwrap();
            assert_eq!(table.get("a.zip").unwrap().unwrap().value(), (100, 1234), "ファイルの記録は残す");
        }
        // 空になった後に呼んでも 0 件で、壊れない。
        assert_eq!(clear_folder_thumbs(&db), 0);
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn source_change_keeps_old_blob_and_rejects_old_token() {
        let neko_dir = unique_test_neko_dir("thumb_source_race");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_thumb_source_race")).unwrap();
        write_thumb(&db, "book.zip", 100, b"old-jpeg");
        write_thumb_source(&db, "book.zip", Some("left\0pages/cover.jpg"));
        enforce_schema_version(&db.lock().unwrap());

        let old_token = claim_thumbnail_generation(
            &db, "book.zip", 100, 256, TRIANGLE, "left\0pages/cover.jpg",
        ).unwrap();
        reset_thumb_for_source(&db, "book.zip", "right\0pages/cover.jpg");
        assert_eq!(read_thumb_unchecked(&db, "book.zip").unwrap().1, b"old-jpeg");
        assert!(!finish_thumbnail_generation(
            &db, "book.zip", 100, b"late-left", "left\0pages/cover.jpg",
            256, TRIANGLE, old_token,
        ));

        let new_token = claim_thumbnail_generation(
            &db, "book.zip", 100, 256, TRIANGLE, "right\0pages/cover.jpg",
        ).unwrap();
        assert!(finish_thumbnail_generation(
            &db, "book.zip", 100, b"right-jpeg", "right-v2\0pages/cover.jpg",
            256, TRIANGLE, new_token,
        ));
        assert_eq!(read_thumb_unchecked(&db, "book.zip").unwrap().1, b"right-jpeg");
        assert_eq!(read_thumbnail_state(&db, "book.zip").unwrap().status, ThumbnailStatus::Current);
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn needs_regeneration_follows_state_and_profile() {
        let neko_dir = unique_test_neko_dir("needs_regen");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_needs_regen")).unwrap();
        // 状態なし → 要る
        assert!(thumbnail_needs_regeneration(&db, "none.zip", 256, TRIANGLE));
        // 生成中（Processing）→ 二重に始めない
        let token = claim_thumbnail_generation(&db, "a.zip", 100, 256, TRIANGLE, "").unwrap();
        assert!(!thumbnail_needs_regeneration(&db, "a.zip", 256, TRIANGLE));
        // 完成（Current）。同じ設定なら要らない。サイズ・フィルタが変われば要る。
        assert!(finish_thumbnail_generation(&db, "a.zip", 100, b"a", "", 256, TRIANGLE, token));
        assert!(!thumbnail_needs_regeneration(&db, "a.zip", 256, TRIANGLE));
        assert!(thumbnail_needs_regeneration(&db, "a.zip", 384, TRIANGLE), "サイズ変更");
        assert!(thumbnail_needs_regeneration(&db, "a.zip", 256, LANCZOS3), "フィルタ変更");
        // 旧JPEGを残したまま作り直し待ち（Stale）→ 要る
        reset_thumb_for_source(&db, "a.zip", "right\0pages/cover.jpg");
        assert_eq!(read_thumbnail_state(&db, "a.zip").unwrap().status, ThumbnailStatus::Stale);
        assert!(thumbnail_needs_regeneration(&db, "a.zip", 256, TRIANGLE));
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn file_level_cas_does_not_block_other_profiles() {
        let neko_dir = unique_test_neko_dir("thumb_file_cas");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_thumb_file_cas")).unwrap();
        let a = claim_thumbnail_generation(&db, "a.zip", 100, 256, TRIANGLE, "").unwrap();
        assert!(claim_thumbnail_generation(&db, "a.zip", 100, 256, TRIANGLE, "").is_none());
        let b = claim_thumbnail_generation(&db, "b.zip", 200, 384, LANCZOS3, "").unwrap();
        assert!(finish_thumbnail_generation(&db, "a.zip", 100, b"a", "", 256, TRIANGLE, a));
        assert!(finish_thumbnail_generation(&db, "b.zip", 200, b"b", "", 384, LANCZOS3, b));
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn settings_change_invalidates_processing_token() {
        let neko_dir = unique_test_neko_dir("thumb_profile_invalidate");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_thumb_profile_invalidate")).unwrap();
        let old_token = claim_thumbnail_generation(
            &db, "book.zip", 100, 256, TRIANGLE, "",
        ).unwrap();
        assert!(invalidate_processing_for_profile(&db, 384, LANCZOS3));
        assert!(!finish_thumbnail_generation(
            &db, "book.zip", 100, b"old-result", "", 256, TRIANGLE, old_token,
        ));
        assert_eq!(
            read_thumbnail_state(&db, "book.zip").unwrap().status,
            ThumbnailStatus::Missing,
        );
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn failed_generation_restores_stale_without_deleting_blob() {
        let neko_dir = unique_test_neko_dir("thumb_failure_restore");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_thumb_failure_restore")).unwrap();
        write_thumb(&db, "book.zip", 100, b"old-jpeg");
        enforce_schema_version(&db.lock().unwrap());
        let token = claim_thumbnail_generation(&db, "book.zip", 100, 384, TRIANGLE, "").unwrap();
        fail_thumbnail_generation(&db, "book.zip", token);
        assert_eq!(read_thumb_unchecked(&db, "book.zip").unwrap().1, b"old-jpeg");
        assert_eq!(read_thumbnail_state(&db, "book.zip").unwrap().status, ThumbnailStatus::Stale);
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn thumbnail_progress_counts_only_current_profile_and_flags_old_replacement() {
        let neko_dir = unique_test_neko_dir("thumb_progress");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_thumb_progress")).unwrap();
        let current_token = claim_thumbnail_generation(
            &db, "current.zip", 100, 256, TRIANGLE, "",
        ).unwrap();
        assert!(finish_thumbnail_generation(
            &db, "current.zip", 100, b"current", "", 256, TRIANGLE, current_token,
        ));
        write_thumb(&db, "legacy.zip", 200, b"legacy");
        enforce_schema_version(&db.lock().unwrap());

        let filenames = vec![
            "current.zip".to_string(),
            "legacy.zip".to_string(),
            "missing.zip".to_string(),
        ];
        let progress = thumbnail_progress(&db, &filenames, 256, TRIANGLE);
        assert_eq!(progress.current, 1);
        assert!(progress.replacing_old);

        let different_profile = thumbnail_progress(&db, &filenames, 384, LANCZOS3);
        assert_eq!(different_profile.current, 0);
        assert!(different_profile.replacing_old);
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    /// 現行スキーマで中断processingが無いDBは「落ち着いている」とみなし、全キー走査の書き込みを省く。
    /// processingが残っているとき・版が古いときは省かず、従来の回収・移行へ回す。
    #[test]
    fn schema_is_settled_only_when_current_and_without_processing() {
        let db_path = unique_test_db_path("schema_settled");
        let db = Database::create(&db_path).unwrap();
        {
            let tx = db.begin_write().unwrap();
            tx.open_table(THUMBS_TABLE).unwrap()
                .insert("a.zip", (100, b"jpeg".as_slice())).unwrap();
            tx.open_table(THUMB_STATES_TABLE).unwrap().insert(
                "a.zip",
                encode_thumbnail_state(ThumbnailRecordState {
                    status: ThumbnailStatus::Processing,
                    token: 1,
                    generated_at: 0,
                    updated_at: 1,
                    target_edge: 384,
                    target_filter: TRIANGLE,
                    target_mtime: 100,
                }),
            ).unwrap();
            tx.commit().unwrap();
        }
        assert!(!schema_is_settled(&db), "版未設定は落ち着いていない");
        enforce_schema_version(&db);
        assert!(schema_is_settled(&db), "移行・回収後は落ち着く");

        // 現行版でも、processingが残っていれば省かずに回収する。
        {
            let tx = db.begin_write().unwrap();
            tx.open_table(THUMB_STATES_TABLE).unwrap().insert(
                "a.zip",
                encode_thumbnail_state(ThumbnailRecordState {
                    status: ThumbnailStatus::Processing,
                    token: 2,
                    generated_at: 0,
                    updated_at: 1,
                    target_edge: 384,
                    target_filter: TRIANGLE,
                    target_mtime: 100,
                }),
            ).unwrap();
            tx.commit().unwrap();
        }
        assert!(!schema_is_settled(&db), "processingが残っていれば落ち着いていない");
        enforce_schema_version(&db);
        let tx = db.begin_read().unwrap();
        let states = tx.open_table(THUMB_STATES_TABLE).unwrap();
        assert_eq!(
            decode_thumbnail_state(states.get("a.zip").unwrap().unwrap().value()).status,
            ThumbnailStatus::Stale,
        );
        drop(states);
        drop(tx);
        drop(db);
        let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
    }

    #[test]
    fn interrupted_processing_is_recovered_without_deleting_blob() {
        let db_path = unique_test_db_path("processing_recovery");
        let db = Database::create(&db_path).unwrap();
        {
            let tx = db.begin_write().unwrap();
            tx.open_table(THUMBS_TABLE).unwrap()
                .insert("with-thumb.zip", (100, b"jpeg".as_slice())).unwrap();
            let mut states = tx.open_table(THUMB_STATES_TABLE).unwrap();
            let processing = |token| encode_thumbnail_state(ThumbnailRecordState {
                status: ThumbnailStatus::Processing,
                token,
                generated_at: 0,
                updated_at: 1,
                target_edge: 384,
                target_filter: TRIANGLE,
                target_mtime: 100,
            });
            states.insert("with-thumb.zip", processing(7)).unwrap();
            states.insert("missing.zip", processing(8)).unwrap();
            drop(states);
            tx.commit().unwrap();
        }

        enforce_schema_version(&db);
        let tx = db.begin_read().unwrap();
        let states = tx.open_table(THUMB_STATES_TABLE).unwrap();
        assert_eq!(
            decode_thumbnail_state(states.get("with-thumb.zip").unwrap().unwrap().value()).status,
            ThumbnailStatus::Stale,
        );
        assert_eq!(
            decode_thumbnail_state(states.get("missing.zip").unwrap().unwrap().value()).status,
            ThumbnailStatus::Missing,
        );
        drop(states);
        drop(tx);
        drop(db);
        let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
    }

    #[test]
    fn successful_pwd_sync_adds_missing_and_keeps_thumbnails_of_deleted_files() {
        let neko_dir = unique_test_neko_dir("thumb_pwd_sync");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_thumb_pwd_sync")).unwrap();
        test_seed_current(&db, "deleted.zip", 100, b"old", "");
        write_file_record(&db, "deleted.zip", 100, 10);

        assert!(sync_thumbnail_records(
            &db,
            &["present.zip".to_string()],
            &["present.zip".to_string()],
        ));
        assert_eq!(
            read_thumbnail_state(&db, "present.zip").unwrap().status,
            ThumbnailStatus::Missing,
        );
        // サムネの行は残す（移動・リネームの引っ越しに使う）。検索用のファイル索引だけが消える。
        assert!(read_thumbnail_state(&db, "deleted.zip").is_some());
        assert!(read_thumb_unchecked(&db, "deleted.zip").is_some());
        let db_guard = db.lock().unwrap();
        let tx = db_guard.begin_read().unwrap();
        assert!(tx.open_table(FILES_TABLE).unwrap().get("deleted.zip").unwrap().is_none());
        drop(tx);
        drop(db_guard);
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn purge_removes_rows_of_vanished_files_that_have_no_id_and_keeps_the_rest() {
        let neko_dir = unique_test_neko_dir("thumb_purge");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_thumb_purge")).unwrap();
        for name in ["present.zip", "gone.zip", "tracked.zip"] {
            test_seed_current(&db, name, 100, b"jpeg", "src");
        }
        let has_id = |n: &str| n == "tracked.zip";
        let removed = purge_orphan_thumbnail_rows(&db, &["present.zip".to_string()], &has_id);
        assert_eq!(removed, 1);
        // 消えたファイルでIDも無いものは、全ての行が消える。
        assert!(read_thumbnail_state(&db, "gone.zip").is_none());
        assert!(read_thumb_unchecked(&db, "gone.zip").is_none());
        assert!(take_thumbnail_rows(&db, "gone.zip").is_none());
        // 実在するもの、IDが残っているもの（移動追従の余地あり）は残る。
        assert!(read_thumbnail_state(&db, "present.zip").is_some());
        assert!(read_thumbnail_state(&db, "tracked.zip").is_some());
        assert!(take_thumbnail_rows(&db, "tracked.zip").is_some());
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn purge_does_nothing_when_the_scan_found_no_files() {
        let neko_dir = unique_test_neko_dir("thumb_purge_empty");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_thumb_purge_empty")).unwrap();
        test_seed_current(&db, "a.zip", 100, b"jpeg", "src");
        // 一覧が空（ドライブの瞬断などの疑い）なら、IDが無くても消さない。
        assert_eq!(purge_orphan_thumbnail_rows(&db, &[], &|_| false), 0);
        assert!(read_thumbnail_state(&db, "a.zip").is_some());
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn purge_is_idempotent_and_reports_zero_when_nothing_is_stale() {
        let neko_dir = unique_test_neko_dir("thumb_purge_idem");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_thumb_purge_idem")).unwrap();
        test_seed_current(&db, "keep.zip", 100, b"jpeg", "src");
        test_seed_current(&db, "gone.zip", 100, b"jpeg", "src");
        let existing = ["keep.zip".to_string()];
        assert_eq!(purge_orphan_thumbnail_rows(&db, &existing, &|_| false), 1);
        assert_eq!(purge_orphan_thumbnail_rows(&db, &existing, &|_| false), 0);
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    fn seed_state(db: &Arc<Mutex<Database>>, name: &str, status: ThumbnailStatus) {
        let g = db.lock().unwrap();
        let tx = g.begin_write().unwrap();
        tx.open_table(THUMB_STATES_TABLE).unwrap().insert(
            name,
            encode_thumbnail_state(ThumbnailRecordState {
                status,
                token: 1,
                generated_at: 0,
                updated_at: 0,
                target_edge: 256,
                target_filter: 3,
                target_mtime: 0,
            }),
        ).unwrap();
        tx.commit().unwrap();
    }

    #[test]
    fn thumbnail_rows_move_to_another_name_in_the_same_db() {
        let neko_dir = unique_test_neko_dir("transplant_same");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_transplant_same")).unwrap();
        test_seed_current(&db, "old.zip", 100, b"jpeg-bytes", "left\0cover.jpg");
        let rows = take_thumbnail_rows(&db, "old.zip").expect("生成済みは取り出せる");
        assert!(put_thumbnail_rows(&db, "new.zip", &rows));
        let state = read_thumbnail_state(&db, "new.zip").unwrap();
        assert_eq!(state.status, ThumbnailStatus::Current);
        assert_eq!((state.target_edge, state.target_filter, state.target_mtime), (256, 3, 100));
        assert_eq!(read_thumb_unchecked(&db, "new.zip"), Some((100, b"jpeg-bytes".to_vec())));
        assert_eq!(read_thumb_source(&db, "new.zip").as_deref(), Some("left\0cover.jpg"));
        // 元の行は消さない（非破壊）。
        assert!(read_thumb_unchecked(&db, "old.zip").is_some());
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn thumbnail_rows_move_across_databases() {
        let a = unique_test_neko_dir("transplant_a");
        let b = unique_test_neko_dir("transplant_b");
        let src = open_cache_db(&a, Path::new("/tmp/fake_transplant_a")).unwrap();
        let dst = open_cache_db(&b, Path::new("/tmp/fake_transplant_b")).unwrap();
        test_seed_current(&src, "x.zip", 55, b"blob", "full");
        let rows = take_thumbnail_rows(&src, "x.zip").unwrap();
        assert!(put_thumbnail_rows(&dst, "y.zip", &rows));
        assert_eq!(read_thumb_unchecked(&dst, "y.zip"), Some((55, b"blob".to_vec())));
        assert_eq!(read_thumbnail_state(&dst, "y.zip").unwrap().status, ThumbnailStatus::Current);
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn only_generated_thumbnails_are_taken() {
        let neko_dir = unique_test_neko_dir("transplant_take");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_transplant_take")).unwrap();
        assert!(take_thumbnail_rows(&db, "none.zip").is_none());
        for (name, status) in [
            ("processing.zip", ThumbnailStatus::Processing),
            ("stale.zip", ThumbnailStatus::Stale),
            ("missing.zip", ThumbnailStatus::Missing),
        ] {
            seed_state(&db, name, status);
            assert!(take_thumbnail_rows(&db, name).is_none(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn put_does_not_overwrite_generating_or_generated_destination() {
        let neko_dir = unique_test_neko_dir("transplant_put");
        let db = open_cache_db(&neko_dir, Path::new("/tmp/fake_transplant_put")).unwrap();
        test_seed_current(&db, "src.zip", 100, b"moved", "full");
        let rows = take_thumbnail_rows(&db, "src.zip").unwrap();
        // 移動先で、UIが先に生成を始めている／終えている場合は触らない。
        seed_state(&db, "busy.zip", ThumbnailStatus::Processing);
        assert!(!put_thumbnail_rows(&db, "busy.zip", &rows));
        test_seed_current(&db, "done.zip", 200, b"own", "full");
        assert!(!put_thumbnail_rows(&db, "done.zip", &rows));
        assert_eq!(read_thumb_unchecked(&db, "done.zip"), Some((200, b"own".to_vec())));
        // 未生成（Missing）・古い（Stale）なら上書きする。スキャン時の同期で Missing が入る前提。
        seed_state(&db, "missing.zip", ThumbnailStatus::Missing);
        assert!(put_thumbnail_rows(&db, "missing.zip", &rows));
        seed_state(&db, "stale.zip", ThumbnailStatus::Stale);
        assert!(put_thumbnail_rows(&db, "stale.zip", &rows));
        assert_eq!(read_thumb_unchecked(&db, "stale.zip"), Some((100, b"moved".to_vec())));
        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn search_files_applies_and_conditions() {
        let neko_dir = unique_test_neko_dir("search_and");
        let source_dir = PathBuf::from("/tmp/fake_source_dir_for_search_test");
        let db = open_cache_db(&neko_dir, &source_dir).expect("db should open");

        // a.zip: 10MB, 2024-01-01 / b.zip: 20MB, 2024-06-01 / c.zip: 5MB, 2024-06-01
        const JAN1_2024: i64 = 1_704_067_200;
        const JUN1_2024: i64 = 1_717_200_000;
        const MB: u64 = 1024 * 1024;
        write_file_record(&db, "a.zip", JAN1_2024, 10 * MB);
        write_file_record(&db, "b.zip", JUN1_2024, 20 * MB);
        write_file_record(&db, "c.zip", JUN1_2024, 5 * MB);

        // ファイル名条件のみ
        let by_name = search_files(&db, |n| n.starts_with('a'), None, None, None, None);
        assert_eq!(by_name, vec!["a.zip".to_string()]);

        // サイズ10MB以上
        let mut by_size_min = search_files(&db, |_| true, Some(10 * MB), None, None, None);
        by_size_min.sort();
        assert_eq!(by_size_min, vec!["a.zip".to_string(), "b.zip".to_string()]);

        // サイズ10MB以下
        let mut by_size_max = search_files(&db, |_| true, None, Some(10 * MB), None, None);
        by_size_max.sort();
        assert_eq!(by_size_max, vec!["a.zip".to_string(), "c.zip".to_string()]);

        // 2024-06-01以降
        let mut by_mtime_min = search_files(&db, |_| true, None, None, Some(JUN1_2024), None);
        by_mtime_min.sort();
        assert_eq!(by_mtime_min, vec!["b.zip".to_string(), "c.zip".to_string()]);

        // 2024-06-01より前
        let by_mtime_max = search_files(&db, |_| true, None, None, None, Some(JAN1_2024));
        assert_eq!(by_mtime_max, vec!["a.zip".to_string()]);

        // AND条件: サイズ10MB以上 かつ 2024-06-01以降 -> b.zipのみ
        let and_result = search_files(&db, |_| true, Some(10 * MB), None, Some(JUN1_2024), None);
        assert_eq!(and_result, vec!["b.zip".to_string()]);

        let _ = std::fs::remove_dir_all(&neko_dir);
    }

    #[test]
    fn search_files_excludes_thumbnail_not_generated_files() {
        let neko_dir = unique_test_neko_dir("search_excludes_no_thumb");
        let source_dir = PathBuf::from("/tmp/fake_source_dir_for_exclude_test");
        let db = open_cache_db(&neko_dir, &source_dir).expect("db should open");

        // サムネ取得済み(FILES_TABLE書き込み済み)のファイルのみ検索対象になる。
        // "not_indexed.zip" はあえて write_file_record を呼ばず、サムネ未取得状態を模す。
        write_file_record(&db, "indexed.zip", 0, 100);

        let results = search_files(&db, |_| true, None, None, None, None);
        assert_eq!(results, vec!["indexed.zip".to_string()]);

        let _ = std::fs::remove_dir_all(&neko_dir);
    }
}

/// サムネをmtime検証なしでDBから読み込む。戻り値は (保存時のsource_mtime, jpeg)。
/// mtime検証は呼び出し側が表示後に後追いで行う（stale-while-revalidate）。
/// ネットワークパスではstatがDB読みより桁違いに遅い・失敗しうるため、
/// 検証をこの関数に含めない。
pub fn read_thumb_unchecked(db: &Arc<Mutex<Database>>, filename: &str) -> Option<(i64, Vec<u8>)> {
    let db = db.lock().ok()?;
    let tx = db.begin_read().ok()?;
    let table = tx.open_table(THUMBS_TABLE).ok()?;
    let guard = table.get(filename).ok()??;
    let (stored_mtime, jpeg) = guard.value();
    Some((stored_mtime, jpeg.to_vec()))
}

/// サムネをDBに書き込む。source_mtime==0（stat失敗）のエントリは保存しない。
/// 0を保存するとネットワーク回復後に実mtimeと不一致になり、恒久的に再生成が走る。
#[cfg(test)]
pub fn write_thumb(db: &Arc<Mutex<Database>>, filename: &str, source_mtime: i64, jpeg: &[u8]) {
    if source_mtime == 0 {
        return;
    }
    let Ok(db) = db.lock() else { return };
    let Ok(tx) = db.begin_write() else { return };
    if let Ok(mut table) = tx.open_table(THUMBS_TABLE) {
        let _ = table.insert(filename, (source_mtime, jpeg));
    }
    let _ = tx.commit();
}

pub fn read_thumb_source(db: &Arc<Mutex<Database>>, filename: &str) -> Option<String> {
    let db = db.lock().ok()?;
    let tx = db.begin_read().ok()?;
    let table = tx.open_table(THUMB_SOURCES_TABLE).ok()?;
    Some(table.get(filename).ok()??.value().to_string())
}

pub fn read_thumbnail_state(
    db: &Arc<Mutex<Database>>,
    filename: &str,
) -> Option<ThumbnailRecordState> {
    let db = db.lock().ok()?;
    let tx = db.begin_read().ok()?;
    let table = tx.open_table(THUMB_STATES_TABLE).ok()?;
    Some(decode_thumbnail_state(table.get(filename).ok()??.value()))
}

/// 正常完了したPWD走査結果とRDBのファイル単位状態を同期する。
/// `filenames` は生成対象、`existing_filenames` は無効判定済みを含む実在ファイル。
/// 未登録の生成対象にはmissingを作り、実体が消えたキーだけを関連テーブルから除去する。
pub fn sync_thumbnail_records(
    db: &Arc<Mutex<Database>>,
    filenames: &[String],
    existing_filenames: &[String],
) -> bool {
    let Ok(db) = db.lock() else { return false };
    let Ok(tx) = db.begin_write() else { return false };
    let existing: std::collections::HashSet<&str> =
        existing_filenames.iter().map(String::as_str).collect();
    let now = unix_timestamp_secs();
    let thumb_keys: std::collections::HashSet<String> = {
        let Ok(thumbs) = tx.open_table(THUMBS_TABLE) else { return false };
        thumbs.iter().ok().into_iter().flatten().flatten()
            .map(|item| item.0.value().to_owned())
            .collect()
    };
    let mut known_keys = thumb_keys.clone();
    {
        let Ok(states) = tx.open_table(THUMB_STATES_TABLE) else { return false };
        known_keys.extend(states.iter().ok().into_iter().flatten().flatten()
            .map(|item| item.0.value().to_owned()));
    }
    if let Ok(files) = tx.open_table(FILES_TABLE) {
        known_keys.extend(files.iter().ok().into_iter().flatten().flatten()
            .map(|item| item.0.value().to_owned()));
    }
    if let Ok(invalid) = tx.open_table(INVALID_TABLE) {
        known_keys.extend(invalid.iter().ok().into_iter().flatten().flatten()
            .map(|item| item.0.value().to_owned()));
    }
    let stale_keys: Vec<String> = known_keys.into_iter()
        .filter(|filename| !existing.contains(filename.as_str()))
        .collect();
    {
        let Ok(mut states) = tx.open_table(THUMB_STATES_TABLE) else { return false };
        for filename in filenames {
            if states.get(filename.as_str()).ok().flatten().is_none() {
                let status = if thumb_keys.contains(filename) {
                    ThumbnailStatus::Stale
                } else {
                    ThumbnailStatus::Missing
                };
                let _ = states.insert(filename.as_str(), encode_thumbnail_state(ThumbnailRecordState {
                    status,
                    token: 0,
                    generated_at: 0,
                    updated_at: now,
                    target_edge: 0,
                    target_filter: 0,
                    target_mtime: 0,
                }));
            }
        }
    }
    // フォルダから消えたファイルのサムネ行（サムネ本体・ソース・エッジ・フィルタ・状態）は消さない。
    // ファイルが移動・リネームされたとき、ID解決（`transplant`）で新しい名前へ引っ越すため。
    // 残った行の掃除は、キャッシュ整理（未確認のまま一定期間で削除）の役割。
    // 検索用のファイル索引と非画像マーカーは、存在しないファイルを検索結果に出さないよう消す。
    for key in &stale_keys {
        if let Ok(mut table) = tx.open_table(FILES_TABLE) { let _ = table.remove(key.as_str()); }
        if let Ok(mut table) = tx.open_table(INVALID_TABLE) { let _ = table.remove(key.as_str()); }
    }
    tx.commit().is_ok()
}

/// フォルダから消えたファイルのサムネ行（サムネ本体・ソース・エッジ・フィルタ・状態）を消す。
/// `existing_filenames` は正常完了した走査での実在ファイル、`has_id` は「その名前（このフォルダ）のパスを
/// 持つファイルIDが残っているか」。IDが残っているものは、移動・リネームの追従（`transplant`）で新しい
/// 名前へ引っ越す余地があるので消さない（IDが掃除された後、次にフォルダを開いた時に片付く）。
/// 実在ファイルが0件の走査（ドライブの瞬断などの疑い）では何も消さない。消した名前の数を返す。
pub fn purge_orphan_thumbnail_rows(
    db: &Arc<Mutex<Database>>,
    existing_filenames: &[String],
    has_id: &dyn Fn(&str) -> bool,
) -> usize {
    if existing_filenames.is_empty() {
        return 0;
    }
    let existing: std::collections::HashSet<&str> = existing_filenames.iter().map(String::as_str).collect();
    let stale: Vec<String> = {
        let Ok(db) = db.lock() else { return 0 };
        let Ok(tx) = db.begin_read() else { return 0 };
        let mut keys: std::collections::HashSet<String> = std::collections::HashSet::new();
        if let Ok(t) = tx.open_table(THUMBS_TABLE) {
            keys.extend(t.iter().ok().into_iter().flatten().flatten().map(|i| i.0.value().to_owned()));
        }
        if let Ok(t) = tx.open_table(THUMB_STATES_TABLE) {
            keys.extend(t.iter().ok().into_iter().flatten().flatten().map(|i| i.0.value().to_owned()));
        }
        keys.into_iter().filter(|k| !existing.contains(k.as_str())).collect()
    };
    // IDの確認は、DBのロックの外で行う（IDのDBは別ファイル）。
    let doomed: Vec<&String> = stale.iter().filter(|k| !has_id(k)).collect();
    if doomed.is_empty() {
        return 0;
    }
    let Ok(db) = db.lock() else { return 0 };
    let Ok(tx) = db.begin_write() else { return 0 };
    for key in &doomed {
        let k = key.as_str();
        if let Ok(mut t) = tx.open_table(THUMBS_TABLE) { let _ = t.remove(k); }
        if let Ok(mut t) = tx.open_table(THUMB_SOURCES_TABLE) { let _ = t.remove(k); }
        if let Ok(mut t) = tx.open_table(THUMB_DESIRED_SOURCES_TABLE) { let _ = t.remove(k); }
        if let Ok(mut t) = tx.open_table(THUMB_EDGES_TABLE) { let _ = t.remove(k); }
        if let Ok(mut t) = tx.open_table(THUMB_FILTERS_TABLE) { let _ = t.remove(k); }
        if let Ok(mut t) = tx.open_table(THUMB_STATES_TABLE) { let _ = t.remove(k); }
    }
    if tx.commit().is_ok() { doomed.len() } else { 0 }
}

/// 1ファイルぶんのサムネ関連の行。ファイルの移動・リネームで、別の名前・別フォルダのDBへ引っ越す用。
pub struct ThumbRows {
    mtime: i64,
    jpeg: Vec<u8>,
    source: Option<String>,
    desired: Option<String>,
    edge: Option<u32>,
    filter: Option<u32>,
    state: ThumbnailRecordState,
}

/// `filename` のサムネの行を取り出す。生成済み（Current）で、サムネ本体があるものだけ。
/// 生成中・失敗・未生成のものは引っ越し対象にしない（移動先で普通に生成させる）。
pub fn take_thumbnail_rows(db: &Arc<Mutex<Database>>, filename: &str) -> Option<ThumbRows> {
    let db = db.lock().ok()?;
    let tx = db.begin_read().ok()?;
    let state = tx
        .open_table(THUMB_STATES_TABLE)
        .ok()?
        .get(filename)
        .ok()??
        .value();
    let state = decode_thumbnail_state(state);
    if state.status != ThumbnailStatus::Current {
        return None;
    }
    let (mtime, jpeg) = {
        let thumbs = tx.open_table(THUMBS_TABLE).ok()?;
        let v = thumbs.get(filename).ok()??;
        let (mtime, jpeg) = v.value();
        (mtime, jpeg.to_vec())
    };
    let source = tx.open_table(THUMB_SOURCES_TABLE).ok()
        .and_then(|t| t.get(filename).ok().flatten().map(|v| v.value().to_string()));
    let desired = tx.open_table(THUMB_DESIRED_SOURCES_TABLE).ok()
        .and_then(|t| t.get(filename).ok().flatten().map(|v| v.value().to_string()));
    let edge = tx.open_table(THUMB_EDGES_TABLE).ok()
        .and_then(|t| t.get(filename).ok().flatten().map(|v| v.value()));
    let filter = tx.open_table(THUMB_FILTERS_TABLE).ok()
        .and_then(|t| t.get(filename).ok().flatten().map(|v| v.value()));
    Some(ThumbRows { mtime, jpeg, source, desired, edge, filter, state })
}

/// 取り出したサムネの行を、`filename` の行として書き込む（生成済み＝Current で）。
/// 移動先で既に生成中・生成済みのものは上書きしない（false）。未生成・古い（Stale）なら上書きする。
/// サムネ本体のmtimeはそのまま持ち越すので、移動でmtimeが変わった（別FSへのコピー等）場合は、
/// 通常のmtime突合で再生成される。
pub fn put_thumbnail_rows(db: &Arc<Mutex<Database>>, filename: &str, rows: &ThumbRows) -> bool {
    let Ok(db) = db.lock() else { return false };
    let Ok(tx) = db.begin_write() else { return false };
    let existing = tx.open_table(THUMB_STATES_TABLE).ok()
        .and_then(|t| t.get(filename).ok().flatten().map(|v| decode_thumbnail_state(v.value())));
    if existing.is_some_and(|s| matches!(s.status, ThumbnailStatus::Processing | ThumbnailStatus::Current)) {
        return false;
    }
    let ok = (|| {
        tx.open_table(THUMBS_TABLE).ok()?.insert(filename, (rows.mtime, rows.jpeg.as_slice())).ok()?;
        if let Some(v) = &rows.source {
            tx.open_table(THUMB_SOURCES_TABLE).ok()?.insert(filename, v.as_str()).ok()?;
        }
        if let Some(v) = &rows.desired {
            tx.open_table(THUMB_DESIRED_SOURCES_TABLE).ok()?.insert(filename, v.as_str()).ok()?;
        }
        if let Some(v) = rows.edge {
            tx.open_table(THUMB_EDGES_TABLE).ok()?.insert(filename, v).ok()?;
        }
        if let Some(v) = rows.filter {
            tx.open_table(THUMB_FILTERS_TABLE).ok()?.insert(filename, v).ok()?;
        }
        let now = unix_timestamp_secs();
        tx.open_table(THUMB_STATES_TABLE).ok()?.insert(
            filename,
            encode_thumbnail_state(ThumbnailRecordState { updated_at: now, ..rows.state }),
        ).ok()?;
        Some(())
    })()
    .is_some();
    ok && tx.commit().is_ok()
}

#[cfg(test)]
/// テスト用: 生成済み（Current）のサムネ行を直接書く。
pub(crate) fn test_seed_current(db: &Arc<Mutex<Database>>, name: &str, mtime: i64, jpeg: &[u8], source: &str) {
    let g = db.lock().unwrap();
    let tx = g.begin_write().unwrap();
    tx.open_table(THUMBS_TABLE).unwrap().insert(name, (mtime, jpeg)).unwrap();
    tx.open_table(THUMB_SOURCES_TABLE).unwrap().insert(name, source).unwrap();
    tx.open_table(THUMB_DESIRED_SOURCES_TABLE).unwrap().insert(name, source).unwrap();
    tx.open_table(THUMB_EDGES_TABLE).unwrap().insert(name, 256u32).unwrap();
    tx.open_table(THUMB_FILTERS_TABLE).unwrap().insert(name, 3u32).unwrap();
    tx.open_table(THUMB_STATES_TABLE).unwrap().insert(
        name,
        encode_thumbnail_state(ThumbnailRecordState {
            status: ThumbnailStatus::Current,
            token: 7,
            generated_at: 11,
            updated_at: 11,
            target_edge: 256,
            target_filter: 3,
            target_mtime: mtime,
        }),
    ).unwrap();
    tx.commit().unwrap();
}


/// 設定変更時、異なる生成条件でprocessing中のtokenを即時失効させる。
pub fn invalidate_processing_for_profile(
    db: &Arc<Mutex<Database>>,
    requested_edge: u32,
    requested_filter: u32,
) -> bool {
    let Ok(db) = db.lock() else { return false };
    let Ok(tx) = db.begin_write() else { return false };
    let thumb_keys: std::collections::HashSet<String> = {
        let Ok(thumbs) = tx.open_table(THUMBS_TABLE) else { return false };
        thumbs.iter().ok().into_iter().flatten().flatten()
            .map(|item| item.0.value().to_owned()).collect()
    };
    let invalid: Vec<(String, ThumbnailRecordState)> = {
        let Ok(states) = tx.open_table(THUMB_STATES_TABLE) else { return false };
        states.iter().ok().into_iter().flatten().flatten().filter_map(|item| {
            let state = decode_thumbnail_state(item.1.value());
            (state.status == ThumbnailStatus::Processing
                && (state.target_edge != requested_edge || state.target_filter != requested_filter))
                .then(|| (item.0.value().to_owned(), state))
        }).collect()
    };
    if let Ok(mut states) = tx.open_table(THUMB_STATES_TABLE) {
        let now = unix_timestamp_secs();
        for (filename, state) in invalid {
            let status = if thumb_keys.contains(&filename) {
                ThumbnailStatus::Stale
            } else {
                ThumbnailStatus::Missing
            };
            let _ = states.insert(filename.as_str(), encode_thumbnail_state(ThumbnailRecordState {
                status,
                token: state.token.wrapping_add(1),
                updated_at: now,
                ..state
            }));
        }
    }
    tx.commit().is_ok()
}

#[cfg(test)]
pub fn write_thumb_source(db: &Arc<Mutex<Database>>, filename: &str, entry_name: Option<&str>) {
    let Ok(db) = db.lock() else { return };
    let Ok(tx) = db.begin_write() else { return };
    if let Ok(mut table) = tx.open_table(THUMB_SOURCES_TABLE) {
        let _ = table.insert(filename, entry_name.unwrap_or(""));
    }
    let _ = tx.commit();
}

/// 対象アーカイブのJPEGと生成元情報だけを同一トランザクションで破棄する。
#[cfg(test)]
pub fn remove_thumb(db: &Arc<Mutex<Database>>, filename: &str) {
    let Ok(db) = db.lock() else { return };
    let Ok(tx) = db.begin_write() else { return };
    if let Ok(mut table) = tx.open_table(THUMBS_TABLE) {
        let _ = table.remove(filename);
    }
    if let Ok(mut table) = tx.open_table(THUMB_SOURCES_TABLE) {
        let _ = table.remove(filename);
    }
    if let Ok(mut table) = tx.open_table(THUMB_EDGES_TABLE) {
        let _ = table.remove(filename);
    }
    if let Ok(mut table) = tx.open_table(THUMB_FILTERS_TABLE) {
        let _ = table.remove(filename);
    }
    if let Ok(mut table) = tx.open_table(THUMB_STATES_TABLE) {
        let _ = table.remove(filename);
    }
    let _ = tx.commit();
}

/// 複数ファイルのサムネ（JPEGと生成元・サイズ・フィルタ・状態）を1トランザクションで破棄する。
/// 計測フィクスチャーが「初回登録」の状態を作るために使う。
pub fn remove_thumbs(db: &Arc<Mutex<Database>>, filenames: &[String]) {
    let Ok(db) = db.lock() else { return };
    let Ok(tx) = db.begin_write() else { return };
    if let Ok(mut table) = tx.open_table(THUMBS_TABLE) {
        for f in filenames { let _ = table.remove(f.as_str()); }
    }
    if let Ok(mut table) = tx.open_table(THUMB_SOURCES_TABLE) {
        for f in filenames { let _ = table.remove(f.as_str()); }
    }
    if let Ok(mut table) = tx.open_table(THUMB_EDGES_TABLE) {
        for f in filenames { let _ = table.remove(f.as_str()); }
    }
    if let Ok(mut table) = tx.open_table(THUMB_FILTERS_TABLE) {
        for f in filenames { let _ = table.remove(f.as_str()); }
    }
    if let Ok(mut table) = tx.open_table(THUMB_STATES_TABLE) {
        for f in filenames { let _ = table.remove(f.as_str()); }
    }
    if let Ok(mut table) = tx.open_table(THUMB_DESIRED_SOURCES_TABLE) {
        for f in filenames { let _ = table.remove(f.as_str()); }
    }
    let _ = tx.commit();
}

/// サムネ系のテーブル1つの全行を消し、消した行のファイル名を `names` に足す。
fn drain_thumb_table<V: redb::Value + 'static>(
    tx: &redb::WriteTransaction,
    def: TableDefinition<'static, &'static str, V>,
    names: &mut std::collections::HashSet<String>,
) {
    let Ok(mut table) = tx.open_table(def) else { return };
    let keys: Vec<String> = match table.iter() {
        Ok(rows) => rows.filter_map(|r| r.ok()).map(|(k, _)| k.value().to_string()).collect(),
        Err(_) => return,
    };
    for key in &keys {
        let _ = table.remove(key.as_str());
    }
    names.extend(keys);
}

/// このフォルダ（のキャッシュDB）に貯めたサムネを、すべて破棄する。戻り値は破棄したファイル数。
/// 消すのはサムネ本体と、その生成元・サイズ・フィルタ・状態・希望ソースだけ（ファイルの記録・ページ数・評価などは残す）。
/// 次にそのフォルダを表示すると、サムネは未生成として作り直される。
///
/// サムネの拡縮アルゴリズムやサイズの設定を変えたあとに、作り込み済みのサムネを作り直す入口として使う
/// （UIからは、アプリが開いている `cache_db` のハンドルを渡す）。起動引数 `--clear-thumbs` は
/// `clear_dir_thumbs` 経由で呼ぶ。1トランザクションなので、途中で止まっても中途半端な状態は残らない。
pub fn clear_folder_thumbs(db: &Arc<Mutex<Database>>) -> usize {
    let Ok(db) = db.lock() else { return 0 };
    let Ok(tx) = db.begin_write() else { return 0 };
    let mut names = std::collections::HashSet::new();
    drain_thumb_table(&tx, THUMBS_TABLE, &mut names);
    drain_thumb_table(&tx, THUMB_SOURCES_TABLE, &mut names);
    drain_thumb_table(&tx, THUMB_DESIRED_SOURCES_TABLE, &mut names);
    drain_thumb_table(&tx, THUMB_EDGES_TABLE, &mut names);
    drain_thumb_table(&tx, THUMB_FILTERS_TABLE, &mut names);
    drain_thumb_table(&tx, THUMB_STATES_TABLE, &mut names);
    if tx.commit().is_err() {
        return 0;
    }
    names.len()
}

/// フォルダ `dir`（直下のみ。サブフォルダは別DB）のサムネを破棄する。キャッシュDBがまだ無ければ何もしない。
/// 戻り値は、破棄したファイル数（DBが開けなければ None）。同じDBをアプリが既に開いていても、
/// プロセス内のレジストリ経由で同じハンドルを使う（多重オープンにならない）。
pub fn clear_dir_thumbs(dir: &Path, config: &AppConfig) -> Option<usize> {
    let neko_dir = neko_dir_for(dir, config)?;
    let db = open_cache_db_if_exists(&neko_dir, dir)?;
    Some(clear_folder_thumbs(&db))
}

/// 旧JPEGを保持したまま、登録ページ変更をファイル単位でstale化する。
pub fn reset_thumb_for_source(db: &Arc<Mutex<Database>>, filename: &str, source: &str) {
    let Ok(db) = db.lock() else { return };
    let Ok(tx) = db.begin_write() else { return };
    let has_thumb = tx.open_table(THUMBS_TABLE).ok()
        .is_some_and(|table| table.get(filename).ok().flatten().is_some());
    let old_state = tx.open_table(THUMB_STATES_TABLE).ok()
        .and_then(|table| table.get(filename).ok().flatten().map(|v| decode_thumbnail_state(v.value())));
    let token = old_state.map_or(1, |state| state.token.wrapping_add(1));
    let generated_at = old_state.map_or(0, |state| state.generated_at);
    if let Ok(mut table) = tx.open_table(THUMB_STATES_TABLE) {
        let _ = table.insert(filename, encode_thumbnail_state(ThumbnailRecordState {
            status: if has_thumb { ThumbnailStatus::Stale } else { ThumbnailStatus::Missing },
            token,
            generated_at,
            updated_at: unix_timestamp_secs(),
            target_edge: 0,
            target_filter: 0,
            target_mtime: 0,
        }));
    }
    if let Ok(mut table) = tx.open_table(THUMB_DESIRED_SOURCES_TABLE) {
        let _ = table.insert(filename, source);
    }
    let _ = tx.commit();
}

/// missing/staleからprocessingへのファイル単位CASを行う。
/// 既に同じ条件でprocessing中、またはcurrentなら取得しない。
pub fn claim_thumbnail_generation(
    db: &Arc<Mutex<Database>>,
    filename: &str,
    source_mtime: i64,
    requested_edge: u32,
    requested_filter: u32,
    desired_source: &str,
) -> Option<u64> {
    if source_mtime == 0 {
        return None;
    }
    let db = db.lock().ok()?;
    let tx = db.begin_write().ok()?;
    let old_state = tx.open_table(THUMB_STATES_TABLE).ok()?
        .get(filename).ok().flatten().map(|v| decode_thumbnail_state(v.value()));
    let stored_desired = tx.open_table(THUMB_DESIRED_SOURCES_TABLE).ok()?
        .get(filename).ok().flatten().map(|v| v.value().to_owned());
    if old_state.is_some_and(|state| {
        state.status == ThumbnailStatus::Processing
            && state.target_edge == requested_edge
            && state.target_filter == requested_filter
            && state.target_mtime == source_mtime
            && stored_desired.as_deref().is_some_and(|stored| {
                thumbnail_desired_source_matches(stored, desired_source)
            })
    }) {
        return None;
    }

    let stored_mtime = tx.open_table(THUMBS_TABLE).ok()?
        .get(filename).ok().flatten().map(|v| v.value().0);
    let stored_edge = tx.open_table(THUMB_EDGES_TABLE).ok()?
        .get(filename).ok().flatten().map(|v| v.value());
    let stored_filter = tx.open_table(THUMB_FILTERS_TABLE).ok()?
        .get(filename).ok().flatten().map(|v| v.value());
    let stored_source = tx.open_table(THUMB_SOURCES_TABLE).ok()?
        .get(filename).ok().flatten().map(|v| v.value().to_owned());
    let profile_matches = stored_mtime == Some(source_mtime)
        && stored_edge == Some(requested_edge)
        && stored_filter == Some(requested_filter)
        && match stored_source.as_deref() {
            Some(actual) => thumbnail_desired_source_matches(desired_source, actual),
            None => desired_source.is_empty(),
        };
    if old_state.is_some_and(|state| state.status == ThumbnailStatus::Current)
        && profile_matches
    {
        return None;
    }

    let token = old_state.map_or(1, |state| state.token.wrapping_add(1));
    let generated_at = old_state.map_or(0, |state| state.generated_at);
    {
        let mut states = tx.open_table(THUMB_STATES_TABLE).ok()?;
        states.insert(filename, encode_thumbnail_state(ThumbnailRecordState {
            status: ThumbnailStatus::Processing,
            token,
            generated_at,
            updated_at: unix_timestamp_secs(),
            target_edge: requested_edge,
            target_filter: requested_filter,
            target_mtime: source_mtime,
        })).ok()?;
    }
    {
        let mut desired = tx.open_table(THUMB_DESIRED_SOURCES_TABLE).ok()?;
        desired.insert(filename, desired_source).ok()?;
    }
    tx.commit().ok()?;
    Some(token)
}

/// 読み取り専用で、サムネが「生成済み（Current）かつ元ファイルのmtime・生成条件と一致」かを返す。
/// `claim_thumbnail_generation` の「取得しない（既に最新）」判定と同じ条件で、書き込みは一切しない。
/// 飛び地一覧（他フォルダのDBを参照だけする）で、再生成が要るかの判定に使う。
pub fn is_thumbnail_current(
    db: &Arc<Mutex<Database>>,
    filename: &str,
    source_mtime: i64,
    requested_edge: u32,
    requested_filter: u32,
    desired_source: &str,
) -> bool {
    if source_mtime == 0 { return false; }
    let Ok(db) = db.lock() else { return false };
    let Ok(tx) = db.begin_read() else { return false };
    let state = tx.open_table(THUMB_STATES_TABLE).ok()
        .and_then(|t| t.get(filename).ok().flatten().map(|v| decode_thumbnail_state(v.value())));
    if !state.is_some_and(|s| s.status == ThumbnailStatus::Current) { return false; }
    let stored_mtime = tx.open_table(THUMBS_TABLE).ok()
        .and_then(|t| t.get(filename).ok().flatten().map(|v| v.value().0));
    let stored_edge = tx.open_table(THUMB_EDGES_TABLE).ok()
        .and_then(|t| t.get(filename).ok().flatten().map(|v| v.value()));
    let stored_filter = tx.open_table(THUMB_FILTERS_TABLE).ok()
        .and_then(|t| t.get(filename).ok().flatten().map(|v| v.value()));
    let stored_source = tx.open_table(THUMB_SOURCES_TABLE).ok()
        .and_then(|t| t.get(filename).ok().flatten().map(|v| v.value().to_owned()));
    stored_mtime == Some(source_mtime)
        && stored_edge == Some(requested_edge)
        && stored_filter == Some(requested_filter)
        && match stored_source.as_deref() {
            Some(actual) => thumbnail_desired_source_matches(desired_source, actual),
            None => desired_source.is_empty(),
        }
}

/// CAS取得時のtokenと生成条件が現在も一致する場合だけ、旧Blobを原子的に置き換える。
pub fn finish_thumbnail_generation(
    db: &Arc<Mutex<Database>>,
    filename: &str,
    source_mtime: i64,
    jpeg: &[u8],
    source: &str,
    requested_edge: u32,
    requested_filter: u32,
    generation_token: u64,
) -> bool {
    if source_mtime == 0 {
        return false;
    }
    let Ok(db) = db.lock() else { return false };
    let Ok(tx) = db.begin_write() else { return false };
    let state = tx.open_table(THUMB_STATES_TABLE).ok()
        .and_then(|table| table.get(filename).ok().flatten().map(|v| decode_thumbnail_state(v.value())));
    if !state.is_some_and(|state| {
        state.status == ThumbnailStatus::Processing
            && state.token == generation_token
            && state.target_edge == requested_edge
            && state.target_filter == requested_filter
            && state.target_mtime == source_mtime
    }) {
        return false;
    }
    if let Ok(table) = tx.open_table(THUMB_DESIRED_SOURCES_TABLE) {
        if table.get(filename).ok().flatten().is_some_and(|desired| {
            !thumbnail_desired_source_matches(desired.value(), source)
        }) {
            return false;
        }
    }
    {
        let Ok(mut thumbs) = tx.open_table(THUMBS_TABLE) else { return false };
        let _ = thumbs.insert(filename, (source_mtime, jpeg));
    }
    {
        let Ok(mut sources) = tx.open_table(THUMB_SOURCES_TABLE) else { return false };
        let _ = sources.insert(filename, source);
    }
    {
        let Ok(mut edges) = tx.open_table(THUMB_EDGES_TABLE) else { return false };
        let _ = edges.insert(filename, requested_edge);
    }
    {
        let Ok(mut filters) = tx.open_table(THUMB_FILTERS_TABLE) else { return false };
        let _ = filters.insert(filename, requested_filter);
    }
    {
        let Ok(mut desired) = tx.open_table(THUMB_DESIRED_SOURCES_TABLE) else { return false };
        let _ = desired.insert(filename, source);
    }
    {
        let Ok(mut states) = tx.open_table(THUMB_STATES_TABLE) else { return false };
        let now = unix_timestamp_secs();
        let _ = states.insert(filename, encode_thumbnail_state(ThumbnailRecordState {
            status: ThumbnailStatus::Current,
            token: generation_token,
            generated_at: now,
            updated_at: now,
            target_edge: requested_edge,
            target_filter: requested_filter,
            target_mtime: source_mtime,
        }));
    }
    tx.commit().is_ok()
}

/// 生成失敗時、同じtokenがprocessing中なら旧Blobの有無に応じて再試行可能状態へ戻す。
pub fn fail_thumbnail_generation(
    db: &Arc<Mutex<Database>>,
    filename: &str,
    generation_token: u64,
) {
    let Ok(db) = db.lock() else { return };
    let Ok(tx) = db.begin_write() else { return };
    let state = tx.open_table(THUMB_STATES_TABLE).ok()
        .and_then(|table| table.get(filename).ok().flatten().map(|v| decode_thumbnail_state(v.value())));
    let Some(state) = state.filter(|state| {
        state.status == ThumbnailStatus::Processing && state.token == generation_token
    }) else { return };
    let has_thumb = tx.open_table(THUMBS_TABLE).ok()
        .is_some_and(|table| table.get(filename).ok().flatten().is_some());
    if let Ok(mut states) = tx.open_table(THUMB_STATES_TABLE) {
        let _ = states.insert(filename, encode_thumbnail_state(ThumbnailRecordState {
            status: if has_thumb { ThumbnailStatus::Stale } else { ThumbnailStatus::Missing },
            updated_at: unix_timestamp_secs(),
            ..state
        }));
    }
    let _ = tx.commit();
}

/// このファイルのサムネが、**現設定（サイズ・フィルタ）の完成品ではなく、作り直す必要があるか**を、状態だけを見て返す。
/// 手すき生成が、設定変更後に旧形式（`Stale`、または別のサイズ・フィルタで完成した `Current`）を順に作り直す対象を選ぶのに使う。
/// - 状態なし・`Missing`・`Stale` → 要る
/// - `Processing`（他で生成中） → 要らない（二重に始めない）
/// - `Current` → 保存された生成条件が現設定と違えば要る
/// 元ファイルの更新日時との突合はしない（それは `claim_thumbnail_generation` の最終判定に任せる。ここは軽く保つ）。
pub fn thumbnail_needs_regeneration(
    db: &Arc<Mutex<Database>>,
    filename: &str,
    requested_edge: u32,
    requested_filter: u32,
) -> bool {
    match read_thumbnail_state(db, filename) {
        None => true,
        Some(state) => match state.status {
            ThumbnailStatus::Missing | ThumbnailStatus::Stale => true,
            ThumbnailStatus::Processing => false,
            ThumbnailStatus::Current => state.target_edge != requested_edge || state.target_filter != requested_filter,
        },
    }
}

/// 生成可否はファイル単位CASで判定するため、PWD単位では常に許可する。
pub fn thumbnail_generation_state(
    _db: &Arc<Mutex<Database>>,
    requested_edge: u32,
    requested_filter: u32,
) -> ThumbnailGenerationState {
    ThumbnailGenerationState { requested_edge, requested_filter }
}

/// 現設定に一致した完成数と、旧JPEGを表示しながら置換中かを返す。
/// staleは表示可能でも完成数に含めない。
pub fn thumbnail_progress(
    db: &Arc<Mutex<Database>>,
    filenames: &[String],
    requested_edge: u32,
    requested_filter: u32,
) -> ThumbnailProgress {
    let Ok(db) = db.lock() else { return ThumbnailProgress::default() };
    let Ok(tx) = db.begin_read() else { return ThumbnailProgress::default() };
    let Ok(states) = tx.open_table(THUMB_STATES_TABLE) else { return ThumbnailProgress::default() };
    let Ok(thumbs) = tx.open_table(THUMBS_TABLE) else { return ThumbnailProgress::default() };
    let mut progress = ThumbnailProgress::default();
    for filename in filenames {
        let state = states.get(filename.as_str()).ok().flatten()
            .map(|value| decode_thumbnail_state(value.value()));
        let is_current = state.is_some_and(|state| {
            state.status == ThumbnailStatus::Current
                && state.target_edge == requested_edge
                && state.target_filter == requested_filter
        });
        if is_current {
            progress.current += 1;
        } else if thumbs.get(filename.as_str()).ok().flatten().is_some() {
            progress.replacing_old = true;
        }
    }
    progress
}

fn thumbnail_desired_source_matches(desired: &str, actual: &str) -> bool {
    if desired == actual {
        return true;
    }
    // 画質修正前の左右マーカーは同じ選択内容なので、新JPEGへの一度だけの更新を許可する。
    actual.strip_prefix("left-v2\0").is_some_and(|entry| desired == format!("left\0{entry}"))
        || actual.strip_prefix("right-v2\0").is_some_and(|entry| desired == format!("right\0{entry}"))
}

/// ファイル索引（検索用）をDBに書き込む。write_thumb と対で呼ぶ想定
/// （サムネ生成が完了したファイルのみ検索対象になる）。
pub fn write_file_record(db: &Arc<Mutex<Database>>, filename: &str, mtime: i64, size: u64) {
    let Ok(db) = db.lock() else { return };
    let Ok(tx) = db.begin_write() else { return };
    if let Ok(mut table) = tx.open_table(FILES_TABLE) {
        let _ = table.insert(filename, (mtime, size));
    }
    let _ = tx.commit();
}

/// 非画像ZIPマーカーを書き込む。
pub fn mark_invalid(db: &Arc<Mutex<Database>>, filename: &str, source_mtime: i64) {
    let Ok(db) = db.lock() else { return };
    let Ok(tx) = db.begin_write() else { return };
    if let Ok(mut table) = tx.open_table(INVALID_TABLE) {
        let _ = table.insert(filename, source_mtime);
    }
    let _ = tx.commit();
}

/// 非画像ZIPマーカーが存在し、かつZIPが差し替えられていない場合 true。
/// 先にローカルDBを引き、マーク済みの場合のみstatする。
/// マーク無しが大多数のため、ネットワークパスへの全件statを避けられる。
pub fn is_invalid_and_current(db: &Arc<Mutex<Database>>, filename: &str, archive_path: &Path) -> bool {
    let stored_mtime = {
        let Ok(db) = db.lock() else { return false };
        let Ok(tx) = db.begin_read() else { return false };
        let Ok(table) = tx.open_table(INVALID_TABLE) else { return false };
        match table.get(filename) {
            Ok(Some(guard)) => guard.value(),
            _ => return false,
        }
    };
    stored_mtime == file_mtime(archive_path)
}

/// 詳細テキストの確認状態と種別（`ARCHIVE_META_TABLE` の detail_flags）。
///
/// 保存形式は1バイト: `0x80` = 確認済み（下位3ビットが XML・JSON・TXT の有無）、`0x40` = 対応外の形式（N/A）、
/// それ以外 = 未確認。旧版が書いた 1（無し）・2（有り）は種別が分からないので未確認として読み、開き直したときに再記録される。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailFlag {
    /// 未確認（まだ開いていない・走査していない、または読めなかった）。
    Unknown,
    /// 詳細テキストの抽出に対応していない形式（7z・tar・フォルダ）。
    NotApplicable,
    /// 確認済み。種別がすべて無ければ「確認済みで無し」。
    Checked(DetailKinds),
}

impl DetailFlag {
    const CHECKED_BIT: u8 = 0x80;
    const NOT_APPLICABLE: u8 = 0x40;

    fn to_u8(self) -> u8 {
        match self {
            Self::Unknown => 0,
            Self::NotApplicable => Self::NOT_APPLICABLE,
            Self::Checked(k) => Self::CHECKED_BIT | k.to_bits(),
        }
    }

    fn from_u8(v: u8) -> Self {
        if v & Self::CHECKED_BIT != 0 {
            Self::Checked(DetailKinds::from_bits(v))
        } else if v == Self::NOT_APPLICABLE {
            Self::NotApplicable
        } else {
            Self::Unknown
        }
    }

    /// 読み出し結果から作る。`read` は `meta::read_detail` の結果、`supported` は `meta::detail_supported`。
    /// 対応形式で読めなかったとき（壊れたzipなど）は未確認のままにする。
    pub fn from_read(read: Option<&DetailMeta>, supported: bool) -> Self {
        match read {
            Some(d) => Self::Checked(d.kinds()),
            None if !supported => Self::NotApplicable,
            None => Self::Unknown,
        }
    }
}

/// 公開評価（info.txt の `Rating:`）の確認状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceRating {
    /// 未確認（まだ開いていない・走査していない、または読めなかった・対応外の形式）。
    Unknown,
    /// 確認済みで、評価は無い（info.txt が無い・`Rating:` 行が無い・範囲外）。
    None,
    /// 評価を100倍した整数（4.82 → 482）。
    Value(u32),
}

impl SourceRating {
    const NONE_MARK: u32 = u32::MAX;

    fn to_stored(self) -> Option<u32> {
        match self {
            Self::Unknown => None,
            Self::None => Some(Self::NONE_MARK),
            Self::Value(v) => Some(v.min(Self::NONE_MARK - 1)),
        }
    }

    fn from_stored(v: u32) -> Self {
        if v == Self::NONE_MARK { Self::None } else { Self::Value(v) }
    }

    /// 読み出し結果から作る。`read` が None（zipでない・読めない）なら未確認。
    pub fn from_read(read: Option<&DetailMeta>) -> Self {
        match read {
            Some(d) => d.info_rating.map_or(Self::None, Self::Value),
            None => Self::Unknown,
        }
    }

    /// ソート用の値（評価×100。未確認・評価なしは0）。
    pub fn sort_value(self) -> u32 {
        match self {
            Self::Value(v) => v,
            _ => 0,
        }
    }
}

/// `ARCHIVE_META_TABLE` の1行（`ARCHIVE_RATING_TABLE` の公開評価を合成したもの）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArchiveMetaRow {
    pub mtime: i64,
    pub size: u64,
    pub page_count: u32,
    pub detail: DetailFlag,
    /// 公開評価。評価表の行の mtime・size が、この行と同じときだけ有効（違えば未確認）。
    pub source_rating: SourceRating,
}

impl ArchiveMetaRow {
    /// 現物のmtime・sizeと一致する（記録が古くなっていない）か。
    pub fn is_current(&self, mtime: i64, size: u64) -> bool {
        self.mtime == mtime && self.size == size
    }
}

/// アーカイブ情報を書く。`page_count` は u32 に丸める。公開評価は触らない。
pub fn write_archive_meta(
    db: &Arc<Mutex<Database>>,
    filename: &str,
    mtime: i64,
    size: u64,
    page_count: usize,
    detail: DetailFlag,
) {
    write_archive_meta_full(db, filename, mtime, size, page_count, detail, SourceRating::Unknown);
}

/// アーカイブ情報と公開評価を同じトランザクションで書く。`rating` が未確認なら、評価の表は触らない。
pub fn write_archive_meta_full(
    db: &Arc<Mutex<Database>>,
    filename: &str,
    mtime: i64,
    size: u64,
    page_count: usize,
    detail: DetailFlag,
    rating: SourceRating,
) {
    let Ok(db) = db.lock() else { return };
    let Ok(tx) = db.begin_write() else { return };
    if let Ok(mut table) = tx.open_table(ARCHIVE_META_TABLE) {
        let pages = u32::try_from(page_count).unwrap_or(u32::MAX);
        let _ = table.insert(filename, (mtime, size, pages, detail.to_u8()));
    }
    if let Some(stored) = rating.to_stored()
        && let Ok(mut table) = tx.open_table(ARCHIVE_RATING_TABLE)
    {
        let _ = table.insert(filename, (mtime, size, stored));
    }
    let _ = tx.commit();
}

/// タグ取得の走査が書く、1ファイルぶんのアーカイブ情報。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveMetaWrite {
    pub filename: String,
    pub mtime: i64,
    pub size: u64,
    /// 走査で数えたページ数。分からなければ None（記録済みの値を残す）。
    pub page_count: Option<usize>,
    pub detail: DetailFlag,
    /// 公開評価。未確認なら評価の表は触らない。
    pub rating: SourceRating,
}

/// 走査の結果と、記録済みの行を合わせる。記録が現物と一致しているなら、より確かな既存の値を残す:
/// ビューアーで数えたページ数（0より大きい）は走査の概数より優先し、走査で読めなかった（未確認の）詳細は既存の確認結果を残す。
fn merge_scan_row(existing: Option<ArchiveMetaRow>, new: &ArchiveMetaWrite) -> (u32, DetailFlag) {
    let scanned_pages = new.page_count.map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX));
    let keep = existing.filter(|r| r.is_current(new.mtime, new.size));
    let pages = match keep {
        Some(r) if r.page_count > 0 => r.page_count,
        _ => scanned_pages,
    };
    let detail = match keep {
        Some(r) if new.detail == DetailFlag::Unknown => r.detail,
        _ => new.detail,
    };
    (pages, detail)
}

/// 走査の結果をまとめて（1トランザクションで）書く。記録済みの確かな値は `merge_scan_row` で残す。
pub fn merge_archive_meta_batch(db: &Arc<Mutex<Database>>, rows: &[ArchiveMetaWrite]) {
    let Ok(db) = db.lock() else { return };
    let Ok(tx) = db.begin_write() else { return };
    if let Ok(mut table) = tx.open_table(ARCHIVE_META_TABLE) {
        for row in rows {
            let existing = table.get(row.filename.as_str()).ok().flatten().map(|g| {
                let (mtime, size, page_count, flag) = g.value();
                ArchiveMetaRow { mtime, size, page_count, detail: DetailFlag::from_u8(flag), source_rating: SourceRating::Unknown }
            });
            let (pages, detail) = merge_scan_row(existing, row);
            let _ = table.insert(row.filename.as_str(), (row.mtime, row.size, pages, detail.to_u8()));
        }
    }
    // 公開評価は、走査で確認できたものだけ書く（未確認のものは、既存の確認結果をそのまま残す）。
    if let Ok(mut table) = tx.open_table(ARCHIVE_RATING_TABLE) {
        for row in rows {
            if let Some(stored) = row.rating.to_stored() {
                let _ = table.insert(row.filename.as_str(), (row.mtime, row.size, stored));
            }
        }
    }
    let _ = tx.commit();
}

/// このDBのアーカイブ情報を全て読む（キー=ファイル名）。DBが開けない・表が無ければ空。
pub fn read_all_archive_meta(db: &Arc<Mutex<Database>>) -> HashMap<String, ArchiveMetaRow> {
    let mut out = HashMap::new();
    let Ok(db) = db.lock() else { return out };
    let Ok(tx) = db.begin_read() else { return out };
    let Ok(table) = tx.open_table(ARCHIVE_META_TABLE) else { return out };
    let Ok(iter) = table.iter() else { return out };
    for item in iter.flatten() {
        let (mtime, size, page_count, flag) = item.1.value();
        out.insert(
            item.0.value().to_owned(),
            ArchiveMetaRow {
                mtime,
                size,
                page_count,
                detail: DetailFlag::from_u8(flag),
                source_rating: SourceRating::Unknown,
            },
        );
    }
    // 公開評価を合成する（表が無い旧DBは全部未確認。更新日時・サイズが違う行も未確認）。
    if let Ok(ratings) = tx.open_table(ARCHIVE_RATING_TABLE)
        && let Ok(iter) = ratings.iter()
    {
        for item in iter.flatten() {
            let (mtime, size, stored) = item.1.value();
            if let Some(row) = out.get_mut(item.0.value())
                && row.is_current(mtime, size)
            {
                row.source_rating = SourceRating::from_stored(stored);
            }
        }
    }
    out
}

/// タグ抽出の処理済みスタンプを書く（`(ファイル名, mtime, size)`。同じ名前は上書き）。1トランザクション。
pub fn write_tag_scan_stamps(db: &Arc<Mutex<Database>>, rows: &[(String, i64, u64)]) {
    if rows.is_empty() { return; }
    let Ok(db) = db.lock() else { return };
    let Ok(tx) = db.begin_write() else { return };
    if let Ok(mut table) = tx.open_table(TAG_SCANNED_TABLE) {
        for (name, mtime, size) in rows {
            let _ = table.insert(name.as_str(), (*mtime, *size));
        }
    }
    let _ = tx.commit();
}

/// タグ抽出の処理済みスタンプを全て読む（キー=ファイル名、値=(mtime, size)）。DBが開けない・表が無ければ空。
pub fn read_tag_scan_stamps(db: &Arc<Mutex<Database>>) -> HashMap<String, (i64, u64)> {
    let mut out = HashMap::new();
    let Ok(db) = db.lock() else { return out };
    let Ok(tx) = db.begin_read() else { return out };
    let Ok(table) = tx.open_table(TAG_SCANNED_TABLE) else { return out };
    let Ok(iter) = table.iter() else { return out };
    for item in iter.flatten() {
        out.insert(item.0.value().to_owned(), item.1.value());
    }
    out
}

/// タグ抽出が未処理か。スタンプが無い、または mtime・size が現物と違えば未処理（変更されたファイルは戻る）。
pub fn is_tag_scan_unprocessed(stamps: &HashMap<String, (i64, u64)>, filename: &str, mtime: i64, size: u64) -> bool {
    stamps.get(filename) != Some(&(mtime, size))
}

/// 「DBを一括更新」の整備済みスタンプ。キー=項目名、値=(項目の版, フォルダのmtime(ナノ秒), 書いた時刻(Unix秒))。
/// 版とフォルダのmtimeが今と同じなら、その項目はフォルダの中を見ずに飛ばせる。
pub const BULK_UPDATE_STAMPS_TABLE: TableDefinition<&str, (u64, i64, i64)> =
    TableDefinition::new("bulk_update_stamps_v1");

/// 一括更新の整備済みスタンプを1件読む。無ければ None。
pub fn read_bulk_update_stamp(db: &Arc<Mutex<Database>>, item: &str) -> Option<(u64, i64, i64)> {
    let db = db.lock().ok()?;
    let tx = db.begin_read().ok()?;
    let table = tx.open_table(BULK_UPDATE_STAMPS_TABLE).ok()?;
    let guard = table.get(item).ok()??;
    Some(guard.value())
}

/// 一括更新の整備済みスタンプを書く（上書き）。
pub fn write_bulk_update_stamp(db: &Arc<Mutex<Database>>, item: &str, version: u64, dir_mtime_ns: i64, at: i64) {
    let Ok(db) = db.lock() else { return };
    let Ok(tx) = db.begin_write() else { return };
    if let Ok(mut table) = tx.open_table(BULK_UPDATE_STAMPS_TABLE) {
        let _ = table.insert(item, (version, dir_mtime_ns, at));
    }
    let _ = tx.commit();
}

/// 既存の cache.redb を、DB一覧に登録せずに使う（作らない・元フォルダを書き換えない・形式の更新もしない）。
/// プロセス内で開いているDBはそのハンドルを使い、開いていなければ一時的に開いて、`f` の後すぐ閉じる。
pub fn with_existing_cache_db<R>(neko_dir: &Path, f: impl FnOnce(&Arc<Mutex<Database>>) -> R) -> Option<R> {
    let db_path = neko_dir.join("cache.redb");
    if !db_path.exists() {
        return None;
    }
    let held = OPEN_DBS.get_or_init(|| Mutex::new(HashMap::new())).lock().ok()?.get(&db_path).cloned();
    let db = match held {
        Some(db) => db,
        None => Arc::new(Mutex::new(Database::open(&db_path).ok()?)),
    };
    Some(f(&db))
}

/// キャッシュディレクトリの cache.redb が記録している元フォルダを読む（`with_existing_cache_db` 経由。一覧に残さない）。
pub fn read_source_dir(neko_dir: &Path) -> Option<PathBuf> {
    with_existing_cache_db(neko_dir, dir_for_db).flatten()
}

/// ファイル索引（FILES_TABLE）の件数。DBに登録されたファイル数の目安（一括更新の「約全数」）。
pub fn count_file_records(db: &Arc<Mutex<Database>>) -> usize {
    let Ok(db) = db.lock() else { return 0 };
    let Ok(tx) = db.begin_read() else { return 0 };
    let Ok(table) = tx.open_table(FILES_TABLE) else { return 0 };
    redb::ReadableTableMetadata::len(&table).map_or(0, |n| n as usize)
}

/// プロセス内のDB一覧から、ほかに誰も持っていないDBを外して閉じる（一括更新で開いた数百のDBを開きっぱなしにしないため）。
/// 表示中のフォルダ・ワーカーなどが持っているDBは外さない（外すと、次に開くとき redb の排他で開けなくなる）。
/// 呼ぶ側は、自分の持つハンドルを先に捨てておくこと。外したら true。
pub fn release_cache_db_if_unused(neko_dir: &Path) -> bool {
    let db_path = neko_dir.join("cache.redb");
    let Some(registry) = OPEN_DBS.get() else { return false };
    let Ok(mut registry) = registry.lock() else { return false };
    match registry.get(&db_path) {
        Some(db) if Arc::strong_count(db) == 1 => {
            registry.remove(&db_path);
            true
        }
        _ => false,
    }
}

/// ファイルのmtimeをi64（Unix秒）で返す。取得失敗時は0。
pub fn file_mtime(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .map(|t| t.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64)
        .unwrap_or(0)
}

/// ファイルサイズをバイト単位で返す。取得失敗時は0。
pub fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// FILES_TABLE をAND条件で絞り込み、マッチしたファイル名一覧を返す
/// （検索機能用。ファイル名判定は呼び出し側のクロージャに委ねる＝既存filterのglob/部分一致
/// ロジックをそのまま渡せる）。size/mtime の各範囲は None で無条件（下限のみ・上限のみも可）。
pub fn search_files(
    db: &Arc<Mutex<Database>>,
    name_matches: impl Fn(&str) -> bool,
    size_min: Option<u64>,
    size_max: Option<u64>,
    mtime_min: Option<i64>,
    mtime_max: Option<i64>,
) -> Vec<String> {
    let Ok(db) = db.lock() else { return Vec::new() };
    let Ok(tx) = db.begin_read() else { return Vec::new() };
    let Ok(table) = tx.open_table(FILES_TABLE) else { return Vec::new() };
    let Ok(iter) = table.iter() else { return Vec::new() };
    iter.filter_map(|entry| entry.ok())
        .filter_map(|(k, v)| {
            let name = k.value().to_string();
            let (mtime, size) = v.value();
            if !name_matches(&name) {
                return None;
            }
            if size_min.is_some_and(|min| size < min) {
                return None;
            }
            if size_max.is_some_and(|max| size > max) {
                return None;
            }
            if mtime_min.is_some_and(|min| mtime < min) {
                return None;
            }
            if mtime_max.is_some_and(|max| mtime > max) {
                return None;
            }
            Some(name)
        })
        .collect()
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
mod archive_meta_tests {
    use super::*;

    fn temp_db(tag: &str) -> (PathBuf, Arc<Mutex<Database>>) {
        let neko_dir = std::env::temp_dir().join(format!(
            "nekoviewer_archive_meta_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        ));
        let db = open_cache_db(&neko_dir, &neko_dir.join("src")).unwrap();
        (neko_dir, db)
    }

    #[test]
    fn archive_meta_round_trips_and_overwrites() {
        let (dir, db) = temp_db("rt");
        assert!(read_all_archive_meta(&db).is_empty());
        let xml_txt = DetailFlag::Checked(DetailKinds { xml: true, json: false, txt: true });
        let none = DetailFlag::Checked(DetailKinds::default());
        write_archive_meta(&db, "a.zip", 100, 2000, 30, xml_txt);
        write_archive_meta(&db, "b.cbz", 200, 3000, 5, none);
        write_archive_meta(&db, "c.7z", 300, 4000, 7, DetailFlag::NotApplicable);
        write_archive_meta(&db, "d.zip", 400, 5000, 1, DetailFlag::Unknown);
        let all = read_all_archive_meta(&db);
        assert_eq!(all.len(), 4);
        assert_eq!(all["a.zip"], ArchiveMetaRow { mtime: 100, size: 2000, page_count: 30, detail: xml_txt, source_rating: SourceRating::Unknown });
        assert_eq!(all["b.cbz"].detail, none);
        assert_eq!(all["c.7z"].detail, DetailFlag::NotApplicable);
        assert_eq!(all["d.zip"].detail, DetailFlag::Unknown);
        // 再オープン（ファイルが変わった）で上書きされる。
        write_archive_meta(&db, "a.zip", 150, 2100, 31, none);
        let all = read_all_archive_meta(&db);
        assert_eq!(all["a.zip"].page_count, 31);
        assert_eq!(all["a.zip"].detail, none);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn archive_meta_is_current_only_when_mtime_and_size_match() {
        let row = ArchiveMetaRow { mtime: 100, size: 2000, page_count: 3, detail: DetailFlag::Unknown, source_rating: SourceRating::Unknown };
        assert!(row.is_current(100, 2000));
        assert!(!row.is_current(101, 2000));
        assert!(!row.is_current(100, 2001));
    }

    #[test]
    fn detail_flag_encoding_keeps_kinds_and_reads_old_values_as_unknown() {
        for bits in 0..8u8 {
            let f = DetailFlag::Checked(DetailKinds::from_bits(bits));
            assert_eq!(DetailFlag::from_u8(f.to_u8()), f);
        }
        assert_eq!(DetailFlag::from_u8(DetailFlag::NotApplicable.to_u8()), DetailFlag::NotApplicable);
        assert_eq!(DetailFlag::from_u8(0), DetailFlag::Unknown);
        // 旧版の 1（無し）・2（有り）は種別が分からないので未確認。
        assert_eq!(DetailFlag::from_u8(1), DetailFlag::Unknown);
        assert_eq!(DetailFlag::from_u8(2), DetailFlag::Unknown);
    }

    #[test]
    fn detail_flag_from_read_separates_na_from_unreadable() {
        let d = DetailMeta { comment: "c".into(), ..Default::default() };
        assert_eq!(DetailFlag::from_read(Some(&d), true), DetailFlag::Checked(DetailKinds { xml: false, json: false, txt: true }));
        assert_eq!(DetailFlag::from_read(None, false), DetailFlag::NotApplicable);
        assert_eq!(DetailFlag::from_read(None, true), DetailFlag::Unknown);
    }

    fn scan_row(pages: Option<usize>, detail: DetailFlag) -> ArchiveMetaWrite {
        ArchiveMetaWrite { filename: "a.zip".into(), mtime: 100, size: 2000, page_count: pages, detail, rating: SourceRating::Unknown }
    }

    #[test]
    fn scan_merge_keeps_viewer_page_count_and_confirmed_detail() {
        let xml = DetailFlag::Checked(DetailKinds { xml: true, json: false, txt: false });
        let viewer = ArchiveMetaRow { mtime: 100, size: 2000, page_count: 30, detail: xml, source_rating: SourceRating::Unknown };
        // 走査の概数より、ビューアーで数えた値を残す。
        assert_eq!(merge_scan_row(Some(viewer), &scan_row(Some(28), DetailFlag::Unknown)), (30, xml));
        // 走査で詳細が確認できたなら、そちらで更新する。
        let none = DetailFlag::Checked(DetailKinds::default());
        assert_eq!(merge_scan_row(Some(viewer), &scan_row(None, none)), (30, none));
        // 記録が無い・古いときは走査の値（ページ数不明は0）。
        assert_eq!(merge_scan_row(None, &scan_row(Some(28), xml)), (28, xml));
        assert_eq!(merge_scan_row(None, &scan_row(None, DetailFlag::NotApplicable)), (0, DetailFlag::NotApplicable));
        let stale = ArchiveMetaRow { mtime: 99, ..viewer };
        assert_eq!(merge_scan_row(Some(stale), &scan_row(Some(28), DetailFlag::Unknown)), (28, DetailFlag::Unknown));
    }

    #[test]
    fn scan_batch_writes_in_one_pass_and_merges() {
        let (dir, db) = temp_db("batch");
        let xml = DetailFlag::Checked(DetailKinds { xml: true, json: false, txt: false });
        write_archive_meta(&db, "a.zip", 100, 2000, 30, xml);
        let rows = vec![
            scan_row(Some(28), DetailFlag::Unknown),
            ArchiveMetaWrite { filename: "b.7z".into(), mtime: 5, size: 6, page_count: None, detail: DetailFlag::NotApplicable, rating: SourceRating::Unknown },
            ArchiveMetaWrite { filename: "c.zip".into(), mtime: 7, size: 8, page_count: Some(12), detail: xml, rating: SourceRating::Value(482) },
        ];
        merge_archive_meta_batch(&db, &rows);
        let all = read_all_archive_meta(&db);
        assert_eq!((all["a.zip"].page_count, all["a.zip"].detail), (30, xml));
        assert_eq!(all["b.7z"].detail, DetailFlag::NotApplicable);
        assert_eq!((all["c.zip"].page_count, all["c.zip"].detail), (12, xml));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn source_rating_round_trips_and_ignores_stale_rows() {
        let (dir, db) = temp_db("rating");
        let none = DetailFlag::Checked(DetailKinds::default());
        write_archive_meta_full(&db, "a.zip", 100, 2000, 5, none, SourceRating::Value(482));
        write_archive_meta_full(&db, "b.zip", 100, 2000, 5, none, SourceRating::None);
        write_archive_meta_full(&db, "c.zip", 100, 2000, 5, none, SourceRating::Unknown);
        let all = read_all_archive_meta(&db);
        assert_eq!(all["a.zip"].source_rating, SourceRating::Value(482));
        assert_eq!(all["b.zip"].source_rating, SourceRating::None);
        assert_eq!(all["c.zip"].source_rating, SourceRating::Unknown, "未確認のときは評価の表を触らない");
        // ファイルが変わって記録し直したら、古い評価は使わない（未確認のときは評価の表を触らないので、更新日時が食い違う）。
        write_archive_meta_full(&db, "a.zip", 200, 2100, 5, none, SourceRating::Unknown);
        assert_eq!(read_all_archive_meta(&db)["a.zip"].source_rating, SourceRating::Unknown);
        // 評価0.00は有効な値。
        write_archive_meta_full(&db, "a.zip", 200, 2100, 5, none, SourceRating::Value(0));
        assert_eq!(read_all_archive_meta(&db)["a.zip"].source_rating, SourceRating::Value(0));
        // 評価の「無し」の確認で、前の評価を消す。
        write_archive_meta_full(&db, "a.zip", 200, 2100, 5, none, SourceRating::None);
        assert_eq!(read_all_archive_meta(&db)["a.zip"].source_rating, SourceRating::None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_batch_writes_ratings_but_keeps_existing_when_unconfirmed() {
        let (dir, db) = temp_db("rating_batch");
        let none = DetailFlag::Checked(DetailKinds::default());
        write_archive_meta_full(&db, "a.zip", 100, 2000, 5, none, SourceRating::Value(300));
        let rows = vec![
            ArchiveMetaWrite { filename: "a.zip".into(), mtime: 100, size: 2000, page_count: None, detail: DetailFlag::Unknown, rating: SourceRating::Unknown },
            ArchiveMetaWrite { filename: "b.zip".into(), mtime: 1, size: 2, page_count: Some(3), detail: none, rating: SourceRating::Value(482) },
            ArchiveMetaWrite { filename: "c.zip".into(), mtime: 1, size: 2, page_count: Some(3), detail: none, rating: SourceRating::None },
        ];
        merge_archive_meta_batch(&db, &rows);
        let all = read_all_archive_meta(&db);
        assert_eq!(all["a.zip"].source_rating, SourceRating::Value(300), "走査で未確認なら既存を残す");
        assert_eq!(all["b.zip"].source_rating, SourceRating::Value(482));
        assert_eq!(all["c.zip"].source_rating, SourceRating::None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn source_rating_from_read_and_sort_value() {
        let with = DetailMeta { info_rating: Some(482), ..Default::default() };
        let without = DetailMeta::default();
        assert_eq!(SourceRating::from_read(Some(&with)), SourceRating::Value(482));
        assert_eq!(SourceRating::from_read(Some(&without)), SourceRating::None);
        assert_eq!(SourceRating::from_read(None), SourceRating::Unknown);
        assert_eq!(SourceRating::Value(482).sort_value(), 482);
        assert_eq!((SourceRating::None.sort_value(), SourceRating::Unknown.sort_value()), (0, 0));
    }

    #[test]
    fn tag_scan_stamps_round_trip_and_detect_unprocessed() {
        let (dir, db) = temp_db("tag_stamp");
        // 新しいDB（スタンプ無し）は空。全ファイルが未処理。
        assert!(read_tag_scan_stamps(&db).is_empty());
        write_tag_scan_stamps(&db, &[]);
        assert!(read_tag_scan_stamps(&db).is_empty(), "空の書き込みは何もしない");
        write_tag_scan_stamps(&db, &[("a.zip".into(), 100, 2000), ("b.zip".into(), 200, 3000)]);
        let stamps = read_tag_scan_stamps(&db);
        assert_eq!(stamps.len(), 2);
        assert!(!is_tag_scan_unprocessed(&stamps, "a.zip", 100, 2000));
        assert!(is_tag_scan_unprocessed(&stamps, "a.zip", 101, 2000), "mtimeが違えば未処理");
        assert!(is_tag_scan_unprocessed(&stamps, "a.zip", 100, 2001), "sizeが違えば未処理");
        assert!(is_tag_scan_unprocessed(&stamps, "c.zip", 100, 2000), "スタンプ無しは未処理");
        // 同じ名前は上書き（変更されたファイルを処理し直したあと）。
        write_tag_scan_stamps(&db, &[("a.zip".into(), 101, 2000)]);
        let stamps = read_tag_scan_stamps(&db);
        assert_eq!(stamps.len(), 2);
        assert!(!is_tag_scan_unprocessed(&stamps, "a.zip", 101, 2000));
        assert!(is_tag_scan_unprocessed(&stamps, "a.zip", 100, 2000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn archive_meta_clamps_huge_page_count() {
        let (dir, db) = temp_db("clamp");
        write_archive_meta(&db, "x.zip", 1, 1, usize::MAX, DetailFlag::Unknown);
        assert_eq!(read_all_archive_meta(&db)["x.zip"].page_count, u32::MAX);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

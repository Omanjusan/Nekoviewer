//! 詳細モードの「アーカイブ内のページ」: ページ一覧（ビューアーと同じ順）・内部サムネ・左ペインの大きい画像。
//!
//! - ページ一覧は、ビューアーを開くときと同じ `ViewerState::new` → `restore_saved_sort` を別スレッドで通して作る
//!   （保存ソート・既定ソート・TXTページの扱いまでビューアーと一致する）。アーカイブごとに1回。
//! - 内部サムネは詳細モード専用の `spawn_entry_thumb_worker`（2スレッド）で作る。ビューアーのサムネバーの
//!   ワーカーとは別にする（あちらは別アーカイブ宛ての結果を読み捨てるため）。見えているセルだけを、
//!   同時 `MAX_INFLIGHT` 件までに抑えて要求する（速いスクロールで古い要求が溜まらないように）。
//! - 左ペインの大きい画像は、ペインの大きさでデコードする（1スレッドの別ワーカー。結果をサムネと区別するため）。
//! - メモリに置くだけ（ディスクに残さない）。選択中のアーカイブの前後 `KEEP_NEIGHBORS` 件の分だけ残し、範囲外は捨てる。
//! - 7z・tar（ソリッド扱い）は、詳細モードが1回だけ通し読みした画像の表（`set_extracted`）を、要求に共有で渡す
//!   （`FileCacheEntry::Extracted`）。ワーカーのスレッドごとに展開し直さない。表が届くまでは要求を出さない。
//!   表はメモリを食うので、選択中のアーカイブの分だけ持つ（作ったサムネは前後の分も残す）。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use crate::cache::{spawn_entry_thumb_worker, EntryThumbRequest, EntryThumbResult, FileCacheEntry};

/// 7z・tar の画像の表（エントリ名 → 生バイト列）。
pub(super) type ExtractedMap = std::sync::Arc<HashMap<String, Vec<u8>>>;
use crate::types::ReaderSortKey;

/// 同時に要求しておく内部サムネの上限（1アーカイブあたり）。
const MAX_INFLIGHT: usize = 12;
/// 選択の前後、何件ぶんのサムネをメモリに残すか。
pub(super) const KEEP_NEIGHBORS: usize = 2;
const THUMB_THREADS: usize = 2;
/// 大きい画像の長辺の刻み（ペインの大きさが少し変わるたびに作り直さないように）と上限。
const BIG_EDGE_STEP: u32 = 256;
const BIG_EDGE_MAX: u32 = 4096;

/// ページ1件（並びはビューアーと同じ）。`original_index` はワーカーとの受け渡しに使う識別。
#[derive(Clone, Debug)]
pub(super) struct PageEntry {
    pub entry_name: String,
    pub display_name: String,
    pub original_index: usize,
}

pub(super) enum PageList {
    Loading(mpsc::Receiver<Option<Vec<PageEntry>>>),
    /// 描画のたびに取り出すので、複製が安い `Arc` で持つ。
    Ready(std::sync::Arc<Vec<PageEntry>>),
    /// 開けない・画像が無い。
    Failed,
}

struct ArchivePages {
    list: PageList,
    /// 7z・tar。画像の表が届くまでサムネ・大きい画像を要求しない。
    solid: bool,
    /// 7z・tar の画像の表（選択中のアーカイブだけ持つ）。
    extracted: Option<ExtractedMap>,
    /// 7z・tar の画像の合計が予算を超えるので、ページを出さない。
    too_large: bool,
    /// 作れたサムネ（失敗は None）。キーは `original_index`。
    thumbs: HashMap<usize, Option<egui::TextureHandle>>,
    pending: HashSet<usize>,
}

struct BigImage {
    path: PathBuf,
    original_index: usize,
    edge: u32,
    /// None は読み込み中または失敗（`failed`）。
    tex: Option<egui::TextureHandle>,
    failed: bool,
}

pub(super) struct DetailPages {
    thumb_tx: mpsc::Sender<EntryThumbRequest>,
    thumb_rx: mpsc::Receiver<EntryThumbResult>,
    big_tx: mpsc::Sender<EntryThumbRequest>,
    big_rx: mpsc::Receiver<EntryThumbResult>,
    archives: HashMap<PathBuf, ArchivePages>,
    big: Option<BigImage>,
}

/// 長辺の目標(px)を刻みに切り上げ、上限で抑える。
pub(super) fn quantize_edge(px: f32) -> u32 {
    let px = px.max(1.0).ceil() as u32;
    px.div_ceil(BIG_EDGE_STEP).saturating_mul(BIG_EDGE_STEP).clamp(BIG_EDGE_STEP, BIG_EDGE_MAX)
}

/// 選択の位置から、メモリに残すアーカイブ（前後 `keep` 件）を選ぶ。
pub(super) fn keep_window(order: &[PathBuf], selected_pos: usize, keep: usize) -> HashSet<PathBuf> {
    let lo = selected_pos.saturating_sub(keep);
    let hi = (selected_pos + keep).min(order.len().saturating_sub(1));
    order.get(lo..=hi).map(|s| s.iter().cloned().collect()).unwrap_or_default()
}

fn to_texture(ctx: &egui::Context, name: String, img: &image::RgbaImage) -> egui::TextureHandle {
    let color = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
    ctx.load_texture(name, color, egui::TextureOptions::LINEAR)
}

impl DetailPages {
    pub(super) fn new(filter: image::imageops::FilterType, ctx: &egui::Context) -> Self {
        let (thumb_tx, thumb_rx) = spawn_entry_thumb_worker(filter, THUMB_THREADS, ctx.clone());
        let (big_tx, big_rx) = spawn_entry_thumb_worker(filter, 1, ctx.clone());
        Self { thumb_tx, thumb_rx, big_tx, big_rx, archives: HashMap::new(), big: None }
    }

    /// ワーカーの結果を受け取り、範囲外のアーカイブを捨てる。7z・tar の画像の表は選択中（`current`）の分だけ残す。毎フレーム呼ぶ。
    pub(super) fn pump(&mut self, ctx: &egui::Context, keep: &HashSet<PathBuf>, current: &Path) {
        self.archives.retain(|p, _| keep.contains(p));
        for (p, a) in self.archives.iter_mut() {
            if p != current {
                a.extracted = None;
            }
        }
        while let Ok(r) = self.thumb_rx.try_recv() {
            let Some(a) = self.archives.get_mut(&r.archive_path) else { continue };
            if !a.pending.remove(&r.original_index) {
                continue;
            }
            let tex = r.rgba.as_ref().map(|img| to_texture(ctx, format!("detail_thumb_{}", r.original_index), img));
            a.thumbs.insert(r.original_index, tex);
        }
        while let Ok(r) = self.big_rx.try_recv() {
            let Some(big) = self.big.as_mut() else { continue };
            if big.path != r.archive_path || big.original_index != r.original_index {
                continue;
            }
            match r.rgba {
                Some(img) => big.tex = Some(to_texture(ctx, "detail_big".to_owned(), &img)),
                None => big.failed = true,
            }
        }
        for a in self.archives.values_mut() {
            if let PageList::Loading(rx) = &a.list {
                match rx.try_recv() {
                    Ok(Some(list)) => a.list = PageList::Ready(std::sync::Arc::new(list)),
                    Ok(None) | Err(mpsc::TryRecvError::Disconnected) => a.list = PageList::Failed,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
        }
    }

    /// ページ一覧（無ければ別スレッドで作り始める）。`sort` はビューアーを開くときと同じもの。`solid` は 7z・tar。
    pub(super) fn list(&mut self, ctx: &egui::Context, path: &Path, sort: Option<(ReaderSortKey, bool)>, solid: bool) -> &PageList {
        &self.archives.entry(path.to_path_buf()).or_insert_with(|| {
            let (tx, rx) = mpsc::channel();
            let p = path.to_path_buf();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(ordered_pages(&p, sort));
                ctx.request_repaint();
            });
            ArchivePages { list: PageList::Loading(rx), solid, extracted: None, too_large: false, thumbs: HashMap::new(), pending: HashSet::new() }
        }).list
    }

    /// 7z・tar の画像の表を渡す（詳細モードの通し読みが終わったとき）。一覧がまだ無いアーカイブなら何もしない。
    pub(super) fn set_extracted(&mut self, path: &Path, map: ExtractedMap) {
        if let Some(a) = self.archives.get_mut(path) {
            a.extracted = Some(map);
        }
    }

    /// 7z・tar の画像の合計が予算を超えていた（通し読みで分かったとき）。
    pub(super) fn set_too_large(&mut self, path: &Path) {
        if let Some(a) = self.archives.get_mut(path) {
            a.too_large = true;
        }
    }

    pub(super) fn is_too_large(&self, path: &Path) -> bool {
        self.archives.get(path).is_some_and(|a| a.too_large)
    }

    /// 7z・tar で、画像の表を待っている（通し読みの途中）。
    pub(super) fn waiting_extract(&self, path: &Path) -> bool {
        self.archives.get(path).is_some_and(|a| a.solid && a.extracted.is_none())
    }

    /// 要求に添える共有データ（7z・tar の表）。zip は None（ワーカーがディスクから読む）。
    /// 7z・tar で表がまだ無ければ `Err`（要求を出さない）。
    fn shared_entry(&self, path: &Path) -> Result<Option<FileCacheEntry>, ()> {
        match self.archives.get(path) {
            Some(a) if a.solid => a.extracted.clone().map(|m| Some(FileCacheEntry::Extracted(m))).ok_or(()),
            _ => Ok(None),
        }
    }

    /// 作れたサムネ。`Some(None)` は作れなかった。
    pub(super) fn thumb(&self, path: &Path, original_index: usize) -> Option<Option<&egui::TextureHandle>> {
        self.archives.get(path)?.thumbs.get(&original_index).map(Option::as_ref)
    }

    /// まだ無いサムネを要求する（`wanted` は見えている順）。同時 `MAX_INFLIGHT` 件まで。
    pub(super) fn request_thumbs(&mut self, path: &Path, wanted: &[(usize, String)], edge: u32) {
        let Ok(shared) = self.shared_entry(path) else { return };
        let Some(a) = self.archives.get_mut(path) else { return };
        for (idx, entry_name) in wanted {
            if a.pending.len() >= MAX_INFLIGHT {
                break;
            }
            if a.thumbs.contains_key(idx) || a.pending.contains(idx) {
                continue;
            }
            let req = EntryThumbRequest {
                archive_path: path.to_path_buf(),
                entry_name: entry_name.clone(),
                original_index: *idx,
                is_raw_file: false,
                edge,
                file_cache_entry: shared.clone(),
            };
            if self.thumb_tx.send(req).is_ok() {
                a.pending.insert(*idx);
            }
        }
    }

    /// 左ペインの大きい画像。対象が変わったら要求し直す。大きさだけ変わったときは、届くまで前の画像を出す。
    /// 返り値: (テクスチャ, 失敗したか)。
    pub(super) fn big(&mut self, path: &Path, page: &PageEntry, edge: u32) -> (Option<&egui::TextureHandle>, bool) {
        let same_page = self.big.as_ref().is_some_and(|b| b.path == path && b.original_index == page.original_index);
        let same_edge = self.big.as_ref().is_some_and(|b| b.edge == edge);
        if !(same_page && same_edge) {
            // 7z・tar で表がまだ無ければ、届くまで要求しない（サムネの引き伸ばしで待つ）。
            let Ok(shared) = self.shared_entry(path) else {
                return (None, false);
            };
            let req = EntryThumbRequest {
                archive_path: path.to_path_buf(),
                entry_name: page.entry_name.clone(),
                original_index: page.original_index,
                is_raw_file: false,
                edge,
                file_cache_entry: shared,
            };
            let _ = self.big_tx.send(req);
            let keep_tex = if same_page { self.big.take().and_then(|b| b.tex) } else { None };
            self.big = Some(BigImage { path: path.to_path_buf(), original_index: page.original_index, edge, tex: keep_tex, failed: false });
        }
        let b = self.big.as_ref().expect("just set");
        (b.tex.as_ref(), b.failed)
    }
}

/// ビューアーを開くときと同じ手順で、ページを並べる（別スレッドで呼ぶ）。開けない・画像が無ければ None。
fn ordered_pages(path: &Path, sort: Option<(ReaderSortKey, bool)>) -> Option<Vec<PageEntry>> {
    let mut st = crate::view_reader::ViewerState::new(path.to_path_buf(), [None, None, None, None], None)?;
    if let Some((key, ascending)) = sort {
        st.restore_saved_sort(key, ascending);
    }
    Some(
        st.entries()
            .iter()
            .map(|e| PageEntry { entry_name: e.entry_name.clone(), display_name: e.display_name.clone(), original_index: e.original_index })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_is_rounded_up_to_the_step_and_capped() {
        assert_eq!(quantize_edge(1.0), BIG_EDGE_STEP);
        assert_eq!(quantize_edge(256.0), 256);
        assert_eq!(quantize_edge(257.0), 512);
        assert_eq!(quantize_edge(100_000.0), BIG_EDGE_MAX);
    }

    #[test]
    fn keep_window_takes_neighbors_and_stops_at_the_ends() {
        let order: Vec<PathBuf> = (0..6).map(|i| PathBuf::from(format!("/a/{i}.zip"))).collect();
        let w = keep_window(&order, 0, 2);
        assert_eq!(w.len(), 3);
        assert!(w.contains(&order[2]) && !w.contains(&order[3]));
        let w = keep_window(&order, 3, 2);
        assert_eq!(w.len(), 5);
        assert!(!w.contains(&order[0]) && w.contains(&order[5]));
        assert!(keep_window(&[], 0, 2).is_empty());
    }

    /// 7z・tar も、ビューアーと同じ順でページ一覧が作れる（格納順 c,a,b でも、名前順なら a,b,c）。
    #[cfg(any(feature = "fmt-7z", feature = "fmt-tar"))]
    fn check_solid_pages(path: &Path) {
        let asc = ordered_pages(path, None).unwrap();
        let names: Vec<&str> = asc.iter().map(|p| p.entry_name.as_str()).collect();
        assert_eq!(names, ["book/a.png", "book/b.png", "book/c.png"]);
        let desc = ordered_pages(path, Some((ReaderSortKey::Name, false))).unwrap();
        assert_eq!(desc.first().map(|p| p.entry_name.as_str()), Some("book/c.png"));
    }

    #[cfg(feature = "fmt-7z")]
    #[test]
    fn pages_of_a_7z_follow_the_viewer_order() {
        use crate::fs::archive::test_fixtures as fx;
        let dir = fx::temp_dir("pages7z");
        let p = dir.join("t.7z");
        fx::make_7z(&p, &fx::sample_entries());
        check_solid_pages(&p);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "fmt-tar")]
    #[test]
    fn pages_of_a_tar_follow_the_viewer_order() {
        use crate::fs::archive::test_fixtures as fx;
        let dir = fx::temp_dir("pagestar");
        let p = dir.join("t.tar");
        fx::make_tar(&p, &fx::sample_entries());
        check_solid_pages(&p);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 通し読みで作った画像の表を要求に添えると、ワーカーがそこからサムネを作る（ディスクを読み直さない）。
    /// アーカイブのファイルを消してから要求しても作れることで、表だけで足りていることを確かめる。
    #[cfg(feature = "fmt-7z")]
    #[test]
    fn worker_makes_thumbnails_from_the_shared_map_of_a_7z() {
        use crate::fs::archive::test_fixtures as fx;
        let dir = fx::temp_dir("worker7z");
        let p = dir.join("t.7z");
        fx::make_7z(&p, &fx::sample_entries());
        let (_, map) = crate::fs::archive::meta::read_solid_bundle(&p, u64::MAX).unwrap();
        let map = map.unwrap();
        std::fs::remove_file(&p).unwrap();
        let (tx, rx) = spawn_entry_thumb_worker(image::imageops::FilterType::Triangle, 1, egui::Context::default());
        tx.send(EntryThumbRequest {
            archive_path: p.clone(),
            entry_name: "book/a.png".into(),
            original_index: 0,
            is_raw_file: false,
            edge: 16,
            file_cache_entry: Some(FileCacheEntry::Extracted(std::sync::Arc::new(map))),
        })
        .unwrap();
        let r = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("result");
        let img = r.rgba.expect("thumbnail");
        assert!(img.width() <= 16 && img.height() <= 16 && img.height() > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ビューアーと同じ順（ここでは名前の降順を指定）で並び、original_index が引ける。
    #[test]
    fn pages_follow_the_given_sort() {
        let dir = std::env::temp_dir().join(format!("neko_detail_pages_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("t.zip");
        {
            let f = std::fs::File::create(&zip_path).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opt: zip::write::SimpleFileOptions = Default::default();
            for name in ["a.png", "b.png", "c.png"] {
                z.start_file(name, opt).unwrap();
                let img = image::RgbaImage::new(2, 2);
                let mut buf = std::io::Cursor::new(Vec::new());
                img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
                std::io::Write::write_all(&mut z, buf.get_ref()).unwrap();
            }
            z.finish().unwrap();
        }
        let asc = ordered_pages(&zip_path, None).unwrap();
        assert_eq!(asc.iter().map(|p| p.display_name.as_str()).collect::<Vec<_>>(), ["a.png", "b.png", "c.png"]);
        let desc = ordered_pages(&zip_path, Some((ReaderSortKey::Name, false))).unwrap();
        assert_eq!(desc.iter().map(|p| p.display_name.as_str()).collect::<Vec<_>>(), ["c.png", "b.png", "a.png"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PDF: ページはビューアーと同じ順（P001…）で並び、内部サムネはワーカーがディスクから描いて作る。
    #[test]
    fn pdf_pages_list_in_order_and_worker_draws_thumbnails() {
        let dir = std::env::temp_dir().join(format!("neko_detail_pdf_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.pdf");
        std::fs::write(&p, crate::fs::archive::pdf::test_pdf::vector_pages(3, 200, 300)).unwrap();
        let pages = ordered_pages(&p, None).unwrap();
        assert_eq!(pages.iter().map(|x| x.display_name.as_str()).collect::<Vec<_>>(), ["P001", "P002", "P003"]);
        let desc = ordered_pages(&p, Some((ReaderSortKey::Name, false))).unwrap();
        assert_eq!(desc[0].display_name, "P003");

        let (tx, rx) = spawn_entry_thumb_worker(image::imageops::FilterType::Triangle, 1, egui::Context::default());
        for (edge, page) in [(64u32, &pages[1]), (512, &pages[2])] {
            tx.send(EntryThumbRequest {
                archive_path: p.clone(),
                entry_name: page.entry_name.clone(),
                original_index: page.original_index,
                is_raw_file: false,
                edge,
                file_cache_entry: None,
            })
            .unwrap();
            let r = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("result");
            assert_eq!(r.original_index, page.original_index);
            let img = r.rgba.expect("PDFのページが描ける");
            assert!(img.width() <= edge && img.height() <= edge && img.height() > 0, "{edge}: {}x{}", img.width(), img.height());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

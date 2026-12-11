//! テスト用のアーカイブを、その場で作る（7z・tar の実ファイルが手元に無くても試せるように）。
//! 7z はソリッド（1つのパックに全エントリ）で作り、実物に近い条件にする。

use std::path::{Path, PathBuf};

/// 無地のPNG（`w`×`h`）のバイト列。
pub(crate) fn png_bytes(w: u32, h: u32, shade: u8) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([shade, shade, shade, 255]));
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
    buf.into_inner()
}

/// テストごとの作業フォルダ（プロセスIDとラベルで分ける）。
pub(crate) fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("neko_fixture_{label}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 画像3枚（c, a, b の順に格納）と、詳細の元（ComicInfo.xml・meta.json・info.txt）を持つエントリの一覧。
pub(crate) fn sample_entries() -> Vec<(String, Vec<u8>)> {
    vec![
        ("book/c.png".into(), png_bytes(30, 40, 200)),
        ("book/ComicInfo.xml".into(), b"<ComicInfo><Title>Solid Title</Title><Writer>W</Writer></ComicInfo>".to_vec()),
        ("book/a.png".into(), png_bytes(30, 40, 100)),
        ("book/meta.json".into(), br#"{"title":{"japanese":"JP Title"},"tags":[{"name":"artist A","namespace":"artist"}]}"#.to_vec()),
        ("book/info.txt".into(), b"Title: x\nRating: 4.50\n".to_vec()),
        ("book/b.png".into(), png_bytes(30, 40, 50)),
    ]
}

/// ソリッドの7zを作る。
#[cfg(feature = "fmt-7z")]
pub(crate) fn make_7z(path: &Path, entries: &[(String, Vec<u8>)]) {
    let mut w = sevenz_rust2::ArchiveWriter::create(path).unwrap();
    let list: Vec<sevenz_rust2::ArchiveEntry> = entries.iter().map(|(n, _)| sevenz_rust2::ArchiveEntry::new_file(n)).collect();
    let readers: Vec<sevenz_rust2::SourceReader<std::io::Cursor<Vec<u8>>>> =
        entries.iter().map(|(_, b)| std::io::Cursor::new(b.clone()).into()).collect();
    w.push_archive_entries(list, readers).unwrap();
    w.finish().unwrap();
}

/// 無圧縮の tar を作る。
#[cfg(feature = "fmt-tar")]
pub(crate) fn make_tar(path: &Path, entries: &[(String, Vec<u8>)]) {
    let f = std::fs::File::create(path).unwrap();
    let mut b = tar::Builder::new(f);
    for (name, bytes) in entries {
        let mut h = tar::Header::new_gnu();
        h.set_size(bytes.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        b.append_data(&mut h, name, bytes.as_slice()).unwrap();
    }
    b.finish().unwrap();
}

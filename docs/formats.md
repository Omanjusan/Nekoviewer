# 対応フォーマット一覧

v.1.1.0

拡張子ごとの対応内容・使用ライブラリ・ライセンスの一覧。feature によるビルド時の有効/無効切り替えは
[buildoptions.md](./buildoptions.md) を参照。

## アーカイブ

| 拡張子 | 対応内容 | ライブラリ | ライセンス |
| --- | --- | --- | --- |
| `.zip` / `.cbz` | 常時有効の基幹形式。中央ディレクトリを使いランダムアクセスで読み込む | `zip` | MIT |
| `.7z` / `.cb7` | feature `fmt-7z`。ソリッド圧縮前提で、開いた時点で画像を一括展開して保持する | `sevenz-rust2` | Apache-2.0 |
| `.tar` / `.cbt`（無圧縮） | feature `fmt-tar`。中央ディレクトリを持たないため全体走査し、一括展開して保持する | `tar` | MIT OR Apache-2.0 |
| `.tar.gz` / `.tgz`（gzip） | feature `fmt-tar`。マジック `1F 8B` を検出し、tar読み込み前に透過解凍する | `flate2` | MIT OR Apache-2.0 |
| `.tar.zst` / `.tzst`（zstd） | feature `tar-zstd`（`fmt-tar` を暗黙有効化）。マジック `28 B5 2F FD` を検出し透過解凍する。純Rust実装でC依存なし | `ruzstd` | MIT |
| `.pdf` | 常時有効。1ページ＝1画像の仮想アーカイブとして開く。全面画像のページは画像を取り出し、それ以外は表示サイズで描画する。パスワードが必要なPDF・アーカイブ内のPDFは非対応（[features/pdf.md](features/pdf.md)） | `hayro` | MIT OR Apache-2.0（同梱のフォント・CMap: BSD-3-Clause、ICC プロファイル: CC0-1.0） |
| `.tar.xz`（未実装・枠のみ） | feature `tar-xz`（default-off）。liblzma（C依存）が必要なため現状デコード未実装 | - | - |

細工された書庫（圧縮爆弾・サイズの偽装）への備えとして、書庫の中の1ファイルは展開後1GBまで（`MAX_ENTRY_BYTES`）。超えるファイルは
読めなかった扱いにする。書庫に書かれたサイズは信用せず、事前に確保するメモリは64MBまで、実際に展開した量でも上限を確かめる。
PDFの上限は [features/pdf.md](features/pdf.md) を参照。

画像（書庫の中・単体のどちらも）は、画素数の固定の上限を持たない。展開する前に次の2段で判断し、止めたものは読み込み失敗として扱う
（理由はログに出る）。実装は [decode_guard.rs](../src/fs/archive/decode_guard.rs)。

1. **構造**: 名乗っている寸法に対して、データ量が仕様上ありえないほど少ないものは偽装とみなす（JPEG・PNG・APNG・無圧縮BMP・TIFF）。
   JPEG は途中で切れたファイルのために4倍の余裕を見る
2. **メモリ**: 展開に256MBより多く使う画像は、必要な量を今の空きメモリの半分と比べる。1枚だけで超えるなら開かない。ほかの大きい
   画像の展開と重なって超えるだけなら、それが終わるのを待つ。同じ画像でも、空きメモリしだいで開けたり開けなかったりする

WebP・GIF・RLE圧縮のBMPは、単色なら極端に小さくなるため1の判断をせず、2だけで守る。AVIF も2と、ライブラリ自身の上限
（約2.7億画素）で守る。

## 画像

| 拡張子 | 対応内容 | ライブラリ | ライセンス |
| --- | --- | --- | --- |
| `.jpg` / `.jpeg` | 静止画デコード | `image`（jpeg feature） | MIT OR Apache-2.0 |
| `.png` | 静止画デコード。APNGは `is_apng()` 判定でアニメーション扱いにする | `image`（png feature） | MIT OR Apache-2.0 |
| `.gif` | アニメーション対応（`anim.rs` のリングバッファ方式で再生） | `image`（gif feature） | MIT OR Apache-2.0 |
| `.bmp` | 静止画デコード | `image`（bmp feature） | MIT OR Apache-2.0 |
| `.webp` | 静止画・アニメーション両対応。先頭バイトのマジック判定で `image` crateより優先して専用デコーダを使う | `webp`（内部で libwebp にバインド）+ `libwebp-sys` | webp: MIT OR Apache-2.0 / libwebp-sys: MIT（libwebp本体: BSD-3-Clause） |
| `.avif` | 静止画・アニメーション対応。ftypボックスのブランド（avif/avis）でシグネチャ判定してデコード | `libavif` + `libavif-sys`（AV1デコーダとして `local/libdav1d-sys` 経由の dav1d を使用） | libavif/libavif-sys: BSD-2-Clause（dav1d本体: BSD-2-Clause） |
| `.tiff` / `.tif` | 静止画デコード（純Rust実装、追加のC依存なし）。マルチページTIFFは1ページ目のみ表示。CCITT G3/G4やJPEG-in-TIFF等一部の圧縮方式は非対応 | `image`（tiff feature） | MIT OR Apache-2.0 |

# hayro-syntax 0.10.0 のローカル変更

crates.io の hayro-syntax 0.10.0（Apache-2.0 OR MIT）に、細工されたPDFによるメモリ枯渇と終わらない描画を防ぐ上限を足したもの。
ルートの `Cargo.toml` の `[patch.crates-io]` で差し替えている。`examples/` と `Cargo.toml` の `[[example]]` は同梱していない。

| ファイル | 変更 |
|---|---|
| `src/limits.rs` | 新規。上限の既定値と、スレッドごとの残量・期限（`scoped`）。期限を過ぎたら巻き戻しで抜ける |
| `src/lib.rs` | `pub mod limits` |
| `src/object/stream.rs` | `decoded_image` で期限と画像辞書の寸法を確かめ、フィルタ1段ごとに出力サイズを数える |
| `src/filter/lzw_flate.rs`・`run_length.rs` | 出力が上限を超えたら打ち切る |
| `src/filter/dct.rs`・`jpx.rs`・`jbig2.rs`・`ccitt.rs` | デコード前に寸法を確かめる |
| `src/content/mod.rs` | 描画命令を読むたびに（64回に1回）期限を確かめる |
| `src/page.rs` | 内容ストリームの連結に上限。上限を超えたときは結果をキャッシュしない |

期限切れの巻き戻しは `catch_unwind` で受ける前提（`pdf.rs` の `rasterize_page`・`guard_open`）。描画命令の解釈は hayro-interpret、
タイル模様の繰り返しは hayro にあるが、どちらも命令の読み出しかストリームの展開を通るので、この crate だけで止められる。

hayro を更新するときは、新しい版のソースを置き直して上の変更を当て直す。差分は次で見られる。

```
diff -r ~/.cargo/registry/src/*/hayro-syntax-0.10.0/src local/hayro-syntax/src
```

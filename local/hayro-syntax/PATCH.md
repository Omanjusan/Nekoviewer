# hayro-syntax 0.10.0 のローカル変更

crates.io の hayro-syntax 0.10.0（Apache-2.0 OR MIT）に、細工されたPDFによるメモリ枯渇を防ぐ上限を足したもの。
ルートの `Cargo.toml` の `[patch.crates-io]` で差し替えている。`examples/` と `Cargo.toml` の `[[example]]` は同梱していない。

| ファイル | 変更 |
|---|---|
| `src/limits.rs` | 新規。上限の既定値と、スレッドごとの残量（`scoped`） |
| `src/lib.rs` | `pub mod limits` |
| `src/object/stream.rs` | `decoded_image` で画像辞書の寸法を確かめ、フィルタ1段ごとに出力サイズを数える |
| `src/filter/lzw_flate.rs`・`run_length.rs` | 出力が上限を超えたら打ち切る |
| `src/filter/dct.rs`・`jpx.rs`・`jbig2.rs`・`ccitt.rs` | デコード前に寸法を確かめる |
| `src/page.rs` | 内容ストリームの連結に上限。上限を超えたときは結果をキャッシュしない |

hayro を更新するときは、新しい版のソースを置き直して上の変更を当て直す。差分は次で見られる。

```
diff -r ~/.cargo/registry/src/*/hayro-syntax-0.10.0/src local/hayro-syntax/src
```

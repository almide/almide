

## ALS-R24 ネイティブだけのプロセス操作

`process.current_exe` は `@targets(native)` と宣言する。native のビルドだけが
持ち、`--target wasm`（stock も `almide run --target wasm` も）はチェック時に
E081 で拒む。`process.output_bytes` と `process.spawn_detached` は
`@targets(native, embedded)` と宣言する。native と `almide run --target wasm`
（組み込みのホスト）が持ち、stock の `--target wasm` はチェック時に E081 で拒む。

`process.current_exe()` は、このプログラムが動いている実行ファイルのパスを
ok で返す。

`process.output_bytes(c, stdin, max)` は `c` を終わりまで動かす。子の標準入力は
`stdin` のバイト列で、`c.stdin` は読まない。空のバイト列なら標準入力はない。
結果の `ProcessBytes { code, stdout, stderr, cut }` の `code` は終了コード
（シグナルで終わったら -1）である。標準出力と標準エラーは、それぞれ先頭
`max` バイトまでを持つ（`max` が 0 ならすべて）。残りは読んで捨て、子は
止めない。どちらかが `max` を超えて書いたとき `cut` は true である。入力は
出力を読みながら書くので、入力を読む前に出力を埋める子でも止まらない。
`c.timeout_ms` を過ぎると子を止め、`exec timed out after <ms>ms` の err を返す。
`max` が負なら `process.output_bytes(<quoted cmd>): max is <max>, below 0`
の err である。

`process.spawn_detached(c, log)` は子を切り離して起動し、pid を ok で返す。
起動は二重の fork で、子は自分のセッションを持つので制御端末を持たない
（この端末の Ctrl-C も切断も届かない）。子は init の子になり、init が回収する
ので、このプログラムにゾンビは残らない。標準入力は空で、標準出力と標準エラーは
ファイル `log` に追記する（無ければ作る）。このプログラムが終わっても子は
動き続ける。`c.stdin` が空でないとき、`c.timeout_ms` が 0 でないとき、
`log` を開けないとき、起動できないときは err で、どれも
`process.spawn_detached(<quoted cmd>` で始まる。

テスト: `spec/stdlib/process_native_test.almd`（native）、`spec/stdlib/process_bytes_test.almd`（native と組み込みのホスト）。Contracts: C-490。


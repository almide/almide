# CLI Specification

> Last updated: 2026-12-20

## Overview

```
almide <command> [options] [arguments]
```

プロジェクトルートに `almide.toml` + `src/main.almd` があれば、ファイル引数は省略可能。自動的に `src/main.almd` が使われる。

### Command set

`almide --help` (and a bare `almide`, which prints the same help and exits 0)
lists the commands in four groups (#4590):

| Group | Commands |
|---|---|
| Daily | `init` `run` `build` `test` `check` `fmt` `fix` `bench` `explain` |
| Dependencies | `add` `remove` `update` `trust` `grant` `deps` (`deps --path NAME`) |
| Agents | `apply` `query` `mcp` `lsp` |
| Toolchain | `upgrade` `tool` `verify` `clean` `repl` |

Hidden from `--help` but still accepted: `emit` (also reached through
[Legacy Mode](#legacy-mode)), `switches`, `docs-gen`, `budgets`, `compile` (the
`.almdi` artifact writer), and the internal `survive-test-leg` /
`test-run-compile`.

### Renamed commands

#4590 renamed these with **no aliases**. Each old spelling exits 2 with an error
that names the new spelling (under `--json`, the error is the envelope's one
diagnostic, `ok: false`).

| Old spelling | New spelling |
|---|---|
| `almide check --explain E001` | [`almide explain E001`](#almide-explain) |
| `almide dep-path NAME` | [`almide deps --path NAME`](#almide-deps---path) |
| `almide survive F --with E [--as K] [--json] [--timeout N] [--allow-removed]` | [`almide apply F --with E --dry-run [same flags]`](#almide-apply) — same report, same exit codes (0 survives / 1 does not / 2 could not judge) |
| `almide ide outline …` | [`almide query outline …`](#almide-query) |
| `almide ide doc SYM` | `almide query doc SYM` |
| `almide ide stdlib-snapshot [--modules m] [--json]` | `almide query stdlib [--modules m] [--json]` |
| `almide compile [MOD] --json` | `almide query interface [MOD] --json` |
| `almide compile [MOD] --dry-run` | `almide query interface [MOD]` (human-readable) |
| `almide self-update [vX] [--skip-attestation]` | [`almide upgrade [vX] [--skip-attestation]`](#almide-upgrade) |
| `almide install SPEC [flags]` | [`almide tool install SPEC [same flags]`](#almide-tool-install) |
| bare `almide` (started the REPL) | prints the grouped help, exit 0; the REPL is [`almide repl`](#almide-repl) |

New in the same change: [`almide remove NAME`](#almide-remove) and `almide repl`.

### The `--json` envelope

Every command that takes `--json` prints exactly **one line** on stdout:

```json
{"schema_version":1,"ok":true,"diagnostics":[],"result":{"errors":0,"warnings":0}}
```

- `ok` is `true` exactly when the exit code is 0. Exit codes are the same as
  without `--json`.
- `diagnostics` rows have the shape of `almide check --json`'s rows (`level, code,
  message, hint, here, try, try_replace, applicability, suggestions, context,
  file, line, col, end_col, secondary`, … — see [`almide check`](#almide-check)).
  A failure with no structured diagnostic carries one row whose `message` is the
  error text (`code` is `""`).
- `result` per command:

| Command | `result` |
|---|---|
| `check --json` | `{"errors":N,"warnings":M}` (the rows are in `diagnostics`) |
| `test --json` | `{"files":[…]}`, one object per test file |
| `fmt --json` | the fmt report object |
| `fix --json` | the fix report object (it keeps its own `schema_version`) |
| `explain --list --json` | `{"codes":[…]}` |
| `explain CODE --json` | `{"code":"E001","text":"…"}` |
| `query outline --json` | the outline object (`module`, `source`, `types`, `constants`, `functions`) |
| `query stdlib --json` | `{"modules":[…]}` |
| `query interface --json` | the module interface object |
| `apply --json` (with or without `--dry-run`) | the survival report object |
| `deps --path NAME --json` | `{"name":"NAME","path":"/abs/dir"}` |
| every other command with `--json` (`add`, `remove`, `update`, `trust`, `deps`, `clean`, `init`, `build`, `bench`, `upgrade`, `tool install`, `query doc`) | `{"stdout":"<text>","stderr":"<text>"}` |

- A clap usage error with `--json` anywhere in argv also prints the envelope
  (`ok: false`) and exits 2.
- Consumers read the payload with `jq '.result'` / `json.loads(out)["result"]`,
  and check rows with `jq '.diagnostics[]'`.

Tests: `tests/check_json_exit_code_test.rs`, `tests/test_json_exit_code_test.rs`,
`tests/mcp_test.rs`, `tests/survive_test.rs`

---

## Commands

### `almide run`

コンパイルして即実行。既定の native ターゲットでは Rust ソースを生成 → `cargo build` → バイナリ実行。

```bash
almide run                              # src/main.almd を実行
almide run app.almd                     # 指定ファイルを実行 (native)
almide run app.almd --target wasm       # wasm をビルドして埋め込み wasmtime ホストで実行
almide run -- --flag value              # -- 以降はプログラムの引数
almide run app.almd -- arg1 arg2        # ファイル指定 + プログラム引数
```

| オプション | 説明 |
|---|---|
| `--target rust\|wasm` | 実行ターゲット。`rust`（既定、ネイティブバイナリ）または `wasm`（構造的エミッタが WASM を生成し、埋め込み wasmtime ホストで実行。外部の `wasmtime` CLI・rustc のインストールは不要）。未対応のプログラムは診断付き wall になり、別レンダラへフォールバックしない。クロスターゲット等価性の範囲と制約は [WASM-OUTPUT](../wasm/WASM-OUTPUT.md) を参照 |
| `--no-check` | 型チェックをスキップ |
| `--locked` | `almide.lock` に無い依存のフェッチと、ロックを変える解決を拒否し、ロックを書かない(#4093)。`[native-deps]` を宣言するビルドでは、`almide-native.lock` が無いことと、`[native-deps]` の解決がそれと食い違うことも拒否する([package-system.md §6.2](package-system.md#62-native-rust-dependencies-native-deps))。CI 向け |
| `--buf-memory[=32\|64]` | `--target wasm` 専用: モジュールのトップレベルの `var X: Buf` を、1 つずつ専用の wasm メモリに置く（#5598）。値を書かないか `=32` なら 32 ビットのメモリ、`=64` なら 64 ビットのメモリ（#5599）。メモリは `buf:X` の名前で export する（ふたつのモジュールが同じ名前を使うときは `buf:モジュール名.X`）。上限は 65536 ページ。`Buf` の頭（参照カウント・長さ・容量）は 1 つめのメモリに残り、バイトは専用のメモリの、1 つめのメモリなら置かれていた番地（頭の番地 + 12）に置く。そのため `@extern` に `Bytes` として貸したときにホストが受け取る数は 1 つめのメモリのときと同じで、読む先のメモリだけが変わる。`bytes.try_grow` はその場で `memory.grow` で伸び、ホストが断れば false を返して長さを変えない。そうした `var` を受け取る呼び出しは、ビルドのときに読み書きの命令まで展開する。その結果、置いた `var` に使えるのは `bytes.len`・`get`・整数の `try_get_int` / `get_int` / `put_int`（全形式）・`copy_from`（どちら向きも）・`copy_within`・`zero`・`try_grow` と、それらだけを呼ぶ関数、それに `@extern` への `Bytes` としての貸し出しになる。それ以外の使い方（代入、`swap`、`push`、浮動小数点の読み書き、`to_list` などバイトを 1 つめのメモリから読む関数、再帰や総称の関数への受け渡し）は、名前を挙げてビルドのときに拒否する。長さの上限は、32 ビットでは 4 GiB −（頭の番地 + 12）、ほかの `Buf` とネイティブは 2 GiB − 64 KiB のまま。`=64` では、メモリに上限を書かず、`try_grow` はホストが断ったときと 2^48 を超えるときにだけ false を返す。このときの長さは、`buf:X.len` の名前で export する i64 のグローバルが持つ（頭の 32 ビットの長さは、始めの値のまま更新しない）。番地は i64 で、ホストが受け取る数（頭の番地）は i32 のまま。64 ビットのメモリは、読み書きのたびに範囲を確かめるので、32 ビットより数 % 遅い。4 GiB を超えるときに使う。複数のメモリを持つモジュールなので、コンポーネント（`--component`、p2 / p3）としては組めない。ネイティブターゲットでは拒否する |
| `--gpu` | `fan.map` のうち GPU で正確に計算できるものを GPU で動かす（#1331、契約 C-502）。結果は付けないときと同じで、変わるのは速さだけ。対象は `List[Int]` に `(x) => ok(expr)` を適用する形で、`expr` は `+ - *`、比較、`if`、`let`、同じモジュールの同様で再帰しない関数の呼び出しから成るもの。載せられない `fan.map` は、位置と理由を警告で示して CPU で動かす（エラーにはしない）。ビルドの前に知りたいときは `almide check --gpu`。実行時に使える GPU がなければ、警告を 1 行出してすべて CPU で動く。GPU のライブラリ（wgpu）を使うため、初回のビルドは時間がかかる。対象の `fan.map` が 1 つもないプログラムには組み込まない。`--target wasm` では効果がなく、その旨を警告する |
| `--release` | 最適化ビルド。opt-level=3、fat LTO、codegen-units=1。ターゲットが x86_64 なら **`x86-64-v3`（AVX2・FMA。Intel は 2013 年の Haswell 以降、AMD は 2017 年の Zen 以降）に合わせて調整する**（#3604）。実測（spectralnorm、実行時の `n`）では汎用 → v3 が AMD Zen3 で 87.8 → 67.2 ms、Intel Xeon 8581C で 57.1 → 45.4 ms。`native` は Zen3 で 109.8 ms と逆に遅く、一度既定にして取り消した（#3727 → #3734）。AVX2 を持たない CPU では `SIGILL` で落ちるので、そこに配るなら `--target-cpu portable`。aarch64 などほかのターゲットは汎用のまま。x86_64 Linux で rustup の `llvm-tools` が入っていれば、std のバックトレース表示部（gimli・addr2line・デマングラ。パニック時の `RUST_BACKTRACE` 表示にだけ使われる）をツールチェーンごとに一度だけ前もってコンパイルし、fat LTO の対象から外す（#4459）。fib のビルドが 2.2 秒から 0.8 秒になる。パニック時の表示は同じで、同じことを確かめたうえで使う。`ALMIDE_RELEASE_STD_UNSPLIT=1` で外さない従来の形に戻る |

`almide` 自身のフラグ（`--target` / `--no-check` / `--release`）は `--` の前で解釈され、`--` 以降はそのままプログラムに渡る（`cargo run` と同じ規約）。プログラム内で `env.args()` を呼ぶと `--` 以降の引数が `List[String]` で返る。

テスト: `tests/run_target_flag_test.rs`

**実行時間の上限は無い**(#2615): `almide run` はどちらのターゲットでもプログラムを最後まで走らせる。
native バイナリに時間制限が無いのと同じく、`--target wasm` の埋め込みホストも watchdog を張らない
（以前は 30 秒で `wasm trap: interrupt` になり、ループ先頭ごとに epoch 検査の費用も払っていた）。
時間制限が要るのはハーネスの側で、ハーネスが自分で張る: in-process のテストランナー
（`run_wasm` / `run_wasm_with` / `run_wasm_capped`）は 30 秒の watchdog を持ち、
`ALMIDE_WASM_WATCHDOG_SECS` で変えられる。fuzz（`tools/xtarget-fuzz` の `--timeout`）や掃引スクリプトは
プロセス単位の制限を自前で持つ。テスト: `tests/wasm_run_no_time_limit_test.rs`

**native のビルドキャッシュ**(#2500): native ターゲットは生成 Rust を共有スクラッチ dir
（`ALMIDE_RUN_PROJECT_DIR`、既定 `<cache base>/run`）でビルドし、生成コードの内容ハッシュを名前にした
`target/<profile>/almide-<hash>` にバイナリを置く。同じ生成コードは `almide run` / `almide build`
のどちらから来てもこの 1 本を再利用し、cargo を呼ばない。dir 内の書き込み（ビルド・退避・掃除）は
すべて `.almide-build.lock` の下で直列化され、キャッシュヒットだけがロック無しで走る。
別のビルドが lock を持っていて 1 秒以上待つときは、stderr が端末なら
`Waiting for another almide build to finish in <dir> (it holds <dir>/.almide-build.lock)` を 1 回だけ出す。
stderr を取り込む呼び出し（テストやパイプ）には出さないので、取り込んだ stderr の中身は待ったかどうかで変わらない
（#5251、`tests/build_wait_notice_test.rs`）。

- **置き場所**（#4180）: native のビルドキャッシュ（`run`、`build-cdylib`、ランタイムの rlib
  `almide-rtlib-<key>`、`almide test` のワーカー `test/native`）は、すべて利用者ごとの非公開の土台
  `<temp>/almide-<euid>` の下に置く。土台は mode 0700 で排他的に作る。すでにある場合は、実体の
  ディレクトリで、実行中の利用者の持ち物で、グループと他人に権限が無いときだけ使う。それ以外は直さずに
  拒否する（exit 1）。中身を他人が書いたかもしれないため。Linux の `/tmp` のような共有の temp で、
  他人が先に作った dir に置いたバイナリが自分の権限で実行される穴を塞ぐ。
- **ヒットの条件**（#4180）: ビルド時にバイナリの BLAKE3 を `almide-<hash>.blake3` に記録し、
  ヒットはその値とバイナリの中身が一致するときだけ。記録が無いか一致しなければ作り直す。
  #4682 で SHA-256（`.sha256`）から切り替えた。古い `.sha256` の記録は読まないので、その
  バイナリは作り直され、古い記録は退避で消える。
  テスト: `tests/build_cache_private_test.rs`

- **退避**: ヒットのたびにバイナリの mtime を更新し、7 日間使われなかった `almide-<hash>`
  （と `deps/` に残る同じ世代の `almide_out-*` オブジェクト。cargo 1.100 の配置では
  `build/almide-out/<hash>/` の dir ごと）を、次のミス時にロックの下で削除する。
  この掃引は 1 日 1 回（`.almide-evict-stamp`）。incremental セッションには触れない。
- **サイズ上限**(#2608): 同じ `almide-<hash>` と `almide_out-*` の合計が `ALMIDE_CACHE_MAX_BYTES`
  （既定 `4G`、`0`/`off` で無効）を超えたら、mtime の古い順に同じロックの下で削除する。直近 2 分以内に
  使われたものは残す。この掃引は 1 分に 1 回（`.almide-size-stamp`）。依存 crate の rlib と
  incremental セッションは対象外。既定値は開発機での実測（プログラムごとの成果物 2.0 GB）の 2 倍。
- **rustc ICE からの復旧**: 中断されたビルド（ENOSPC、kill）が rustc の incremental セッションを
  壊すと、以後その形のビルドは `the compiler unexpectedly panicked`（rustc 1.100 では
  `unable to copy …/incremental/…`）で毎回落ちる。失敗した
  ビルドの出力にこのどちらかがあれば、同じロックの下で `target/*/incremental` を消して 1 回だけ
  再ビルドし、成功したら stderr に
  `note: rustc failed on a stale incremental session; cleared … and rebuilt successfully` を
  1 行出す。再ビルドも失敗したら元のエラーをそのまま報告する（ループしない）。
- **`almide clean`** がこの dir を空にする（下記）。

テスト: `tests/run_cache_recovery_test.rs`

**wasm のビルドキャッシュ**: `--target wasm`（と `almide bench`）は、描画した wasm モジュールを
同じ dir の `target/wasm/almide-<key>` に置き、変わっていないプログラムの再実行ではモジュールを描画し直さない。
key は構造レグが読むもの全部: 入口ファイルのパスとソース、リゾルバがディスクから読んだ全モジュール
（自分のモジュールと依存パッケージ）のパスとソース、依存 dir、作業 dir、コンパイラ自身（バージョン行と
実行ファイルのパス・サイズ・mtime。同梱 stdlib はこの中にある）、環境の `ALMIDE_*` 変数すべて。
パース・型検査（警告も）・`[permissions]`・IR 検証・E081 は毎回ヒットの前に走るので、ヒットでも
ミスと同じ診断が出て、同じものを拒否する。飛ばすのは描画（構造レグ自身の front・emit・検証）だけ。
壁で止まった描画はキャッシュしない。ヒットの条件（BLAKE3 の記録と一致）・7 日の退避・
`ALMIDE_CACHE_MAX_BYTES` の上限・`almide clean` は native の成果物と同じ。
`ALMIDE_TIME_PHASES=1` の `[phase] render (cache hit)` 行でヒットが見える。
テスト: `tests/wasm_run_cache_test.rs`

**`main` の無いファイル**: どちらのターゲットでも、そのファイルの `test` ブロックを
`almide test <file> --target <leg>` と同じ判定で走らせる（stderr に
``note: <file> declares no `main`; running its test blocks …`` を 1 行出す）。全部通れば 0、
1 件でも落ちれば 1、`test` ブロックも無ければ「走らせるものが無かった」の 5（`almide test` の
ゼロの扱い、#2204）。以前は native が libtest のハーネスをそのまま実行し、wasm は拒否していた。
`--` 以降のプログラム引数は使わない。テスト: `tests/wasm_run_cache_test.rs`

**stdout のバッファリング**(#2245): native バイナリの `println` / `io.print` /
`io.write(io.stdout()!, …)` は 1 つの 64 KiB バッファを通る(順序はプログラム順)。stdout が端末なら書き込み
ごとに flush。パイプやファイルでも改行を含む書き込みは flush する。その他の flush 点は終了時・panic 時・`main` が err を返した
時・子プロセス起動前・stdin 読み取り前、そして常に flush する `io.print`(`io.print("")` が明示
flush)。stderr(`eprintln`)は無バッファなので、端末以外では stdout との相対順序は保たれない。
詳細は [docs/stdlib/io.md](../stdlib/io.md)。

### 実行可能なスクリプト

ファイル先頭に shebang を書き、実行権限を付ければ直接実行できる。
`/usr/bin/env -S` に対応した環境で、`almide` が PATH に必要。

`-S` は飾りではない。Linux のカーネルは shebang の残りを**一つの引数**として
`env` に渡すので、`-S` 無しの `#!/usr/bin/env almide run` は `almide run` という
名前のプログラムを探して死ぬ。macOS は空白で分割するので通ってしまう。
`almide check` は `-S` の無い二語以上の `env` shebang を E062 として警告する。

```almd
#!/usr/bin/env -S almide run

fn main() -> Unit = {
  println("shebang ok")
}
```

```bash
chmod +x script.almd
./script.almd
```

shebang は先頭（任意のUTF-8 BOMの直後を含む）だけで認識される。
行番号を保ち、`fmt` は shebang を imports や dialect stamp より前に保持する。
ほかの位置の `#` は従来どおりエラー。

テスト: `spec/cli/shebang.almd`, `tests/hot_native_regressions_test.rs`


---

### `almide build`

コンパイルしてバイナリを生成。

```bash
almide build                            # src/main.almd → パッケージ名のバイナリ
almide build app.almd -o myapp          # 出力ファイル名指定
almide build app.almd --target wasm     # WASM バイナリ（直接 emit、rustc 不要）
almide build app.almd --target linux-musl -o app  # Linux の静的 musl バイナリ（#2772）
almide build app.almd --target x86_64-unknown-linux-musl  # 任意の rustc ターゲット三つ組
almide build app.almd --target wasm --host js -o dist/app.wasm  # + dist/app.js, dist/app.d.ts (JS ホスト、#2265)
almide build app.almd --target wasm --debug   # + DWARF 行テーブル（.debug_* カスタムセクション、#1315）
almide build app.almd --target wasm --explain-copies   # 実行中にブロック全体を複製しうる場所の一覧（#5509、=all ですべて）
almide build app.almd --target wasm --buf-memory   # モジュールの var の Buf をそれぞれ専用のメモリに置く（#5598）
almide build app.almd --target wasm --buf-memory=64   # 同じく、64 ビットのメモリに置いて 4 GiB を超えられるようにする（#5599）
almide build --release                  # 最適化ビルド (opt-level=3, fat LTO, x86_64 は x86-64-v3 向け)
almide build --release --target-cpu portable -o app  # AVX2 の無い CPU にも配るバイナリ（rustc の汎用 CPU）
```

| オプション | 説明 |
|---|---|
| `-o <path>` | 出力ファイルのパス。どのネイティブ経路（バイナリ / `--cdylib` / `--repr-c` / その組み合わせ）でも同じ意味で、書いたパスそのものに出力し、親ディレクトリが無ければ作る（#3349）。拡張子や `lib` 接頭辞は付け足さない |
| `--target wasm` | WASM バイナリを生成（直接 emit） |
| `--target <triple>` | ネイティブバイナリのターゲット（#2772）。`rust` / `native`（既定、このホスト）、`linux-musl`（ホストのアーキテクチャの `<arch>-unknown-linux-musl`。x86_64 と aarch64）、または rustc のターゲット三つ組。cargo に `--target` を渡し、`target/<triple>/<profile>/` から成果物を拾う。ターゲットの標準ライブラリは `rustup target add <triple>` で入れる。musl ターゲットは Rust の既定（`crt-static`）で**静的リンク**になり、almide は追加のリンクフラグを付けない（glibc ターゲットは従来どおり動的）。依存の無いプログラムは rustc 同梱の musl crt で x86_64 ホスト上なら追加ツール無しにリンクできる。別アーキテクチャ向けや C を含む `[native-deps]` には、そのターゲットのリンカ / C コンパイラ（`musl-tools` 等）が要る。未知の値（三つ組の形をしていないもの）と `wasm32-*` は、ホスト向けに黙ってビルドせず終了コード 2 で拒否する |
| `--host js` | `--target wasm` 専用: モジュールの隣に JS ホスト `<mod>.js`（依存なしの ES module）と `<mod>.d.ts` を書く（#2265）。`init(source?, hooks?)` がインスタンス化、`run()` が `main`、`pub fn` ごとに 1 つのラッパ（glue 内の `$<name>` として定義して元の名前で export するので、`process` / `fetch` / `view` / `memory` や JS の予約語の名前でも glue と衝突しない。glue 自身の export（`init` など、そのビルドで glue が出すもの）と同名の `pub fn`、およびモジュール自身が使う export 名（`memory`・`_start`・`__` で始まる名前、#3490）の `pub fn` はビルド時に名前を挙げて拒否 — #4943）。`@extern(wasm, "js", "name")` は `init({ js: { name } })` で結線（`effect fn` か `Result[T, String]` で宣言した extern は hook の throw / reject を err として受け取り、Almide 側で `!` 伝搬できる。それ以外の extern で hook が throw するとインスタンスは放棄され、`init()` し直すまで呼べない — #3356）。Promise を返す hook は extern 側に `@extern(wasm, "js", "name", returns: promise)` と書く（#3353 / #3371）: glue がそれを `WebAssembly.Suspending` で包み、そこへ到達しうる export（と `run()`）だけを呼び出しグラフから推論して `WebAssembly.promising` 経由の async 関数（`.d.ts` は `Promise<T>`）にする。インスタンスへの呼び出しは 1 つずつ呼んだ順に直列化され、async 呼び出しが中断中の同期 export は入らずに例外。JSPI の無い実行系では `init()` が理由を挙げて拒否。言語の型・効果・呼び出し側は変わらず、native は無視する。印の無い hook が thenable を返すと `almide: hooks.js.<name> returned a Promise; mark its @extern with returns: promise` を throw してインスタンスを放棄する（fallible extern でも err にはならない）。develop にあった暫定フラグ `--async-import` は v0.67.0-rc1 より前に削除され、どのリリースにも入っていない。設計: docs/wasm/JS-HOST-ASYNC-IMPORTS.md。マーシャルは Int（`number`、±2^53 の範囲検査）/ Float / Bool / String / Unit、export ではさらに Bytes（`Uint8Array`）/ List[T]（配列、入れ子可）/ Option[T]（`T | undefined`）/ レコード（宣言順のフィールドを持つ plain object）を引数・戻り値の両方で（#3354、レイアウトとビルド側の所有権はエミッタが export ごとに記録したものに従う）— それ以外の型（バリアント / Map / Set / タプル / 関数）を境界に持つ `pub fn` はビルド時に型名を挙げて拒否。`effect fn`（と `Result[T, String]` を返す fn）の戻り値はモジュール上では Result ブロックで、ラッパはエミッタが記録した戻り ABI から作る: ok は `T` の値、err は message を持つ `AlmideError`（`Error` の派生）を throw する。ただし `@export(wasm, ..)` で宣言した `effect fn` のうち戻り値が Int / Float / Bool / Unit のものは、モジュール上でも値そのもの（Unit は戻り値なし）を返し、err は stderr に message を書いて trap する（#4376、C-451）: ラッパは plain fn と同じく値を読み、err では trap がそのまま投げられる。記録とソースの型が合わない export もビルド時に関数名を挙げて拒否（#3352）。出荷物はプログラムが使う分だけ（#2276）: `__alloc`/`__release` の export と glue の String ヘルパは境界に `String` がある時だけ、WASI shim は出荷モジュール（`--wasm-opt` 後）が import する名前だけ。`init()` の `args`（argv[0] 込み）/ `env` は WASI の引数・環境変数になり、fs の import を持つモジュールには `preopens`（`{ files?, writable? }` を名前ごと。既定は読み取りのみ）のメモリ上のフォルダと、実行後に書いた中身を返す `files(name)` が付く（#4438。errno は wasmtime の `--dir` と同じ、外への `..` は EPERM、読み取りのみへの書き込みは EACCES）。ゲート: `scripts/check-js-host.sh`（`spec/wasm_host_js/` を node で実行し、期待出力と native 出力に一致させ、モジュールのバイト同一性・shim 集合・`glue-ceiling.txt` の上限を検査）。仕様: docs/wasm/WASM-OUTPUT.md「JS host」節 |
| `--debug` | `--target wasm` 専用: 出荷するモジュール（`to_wasi` 後）の末尾に DWARF 4 の `.debug_info` / `.debug_abbrev` / `.debug_line` / `.debug_str` / `.debug_ranges` をカスタムセクションとして足し、コードオフセット（Code セクション内容先頭からのバイト位置、LLVM/Emscripten と同じ "DWARF for WebAssembly" 規約）から `.almd` の file:line:col を引けるようにする（#1315）。ソースファイルごとに compile unit 1 つ、関数ごとに `DW_TAG_subprogram`（名前・`low_pc`/`high_pc`）1 つ。Chrome DevTools と wasmtime + lldb がフラグ無しで読む。行はエミッタが命令ごとに IR の span から記録し（span を持たない合成ノードは最も近い祖先の span を継ぐ、祖先にも無い命令 — 関数の出口の解放など — は line 0）、コード自体は変えない: 既定（`--debug` 無し）の出力はバイト同一で、`size-baseline*.txt` の対象外。`--component` / `--wasm-opt` とは併用不可（どちらも出荷バイトを書き換え、表が指すアドレスが変わるため、終了コード 2 で拒否）。ネイティブターゲットでも拒否 |
| `--explain-copies[=top\|all]` | `--target wasm` 専用: 出力したモジュールが実行中に `Bytes`・list のブロック全体を複製しうる場所を標準エラーに並べる。必ず複製する場所（連結、`slice`、ソースを使い回せない編集、呼ぶ先がグローバル変数からも届く `mut` 引数）はファイル名・行・列と理由つきで 1 か所ずつ。共有されていたときだけ複製する確認（書き込み、`mut` 引数、フィールドを通した書き込み）は関数ごとの数を多い順に 15 個まで、`=all` ですべての場所。コンパイラが一意だと証明して確認を省いた書き込みは出ない。出荷する回の出力だけを数え、同梱の stdlib の中は出さない。モジュール自体は変わらない（#5509） |
| `--gpu` | `fan.map` のうち GPU で正確に計算できるものを GPU で動かす（#1331、契約 C-502）。結果は付けないときと同じで、変わるのは速さだけ。対象は `List[Int]` に `(x) => ok(expr)` を適用する形で、`expr` は `+ - *`、比較、`if`、`let`、同じモジュールの同様で再帰しない関数の呼び出しから成るもの。載せられない `fan.map` は、位置と理由を警告で示して CPU で動かす（エラーにはしない）。ビルドの前に知りたいときは `almide check --gpu`。実行時に使える GPU がなければ、警告を 1 行出してすべて CPU で動く。GPU のライブラリ（wgpu）を使うため、初回のビルドは時間がかかる。対象の `fan.map` が 1 つもないプログラムには組み込まない。`--target wasm` では効果がなく、その旨を警告する |
| `--release` | 最適化ビルド。opt-level=3、fat LTO、codegen-units=1。ターゲットが x86_64 なら **`x86-64-v3`（AVX2・FMA。Intel は 2013 年の Haswell 以降、AMD は 2017 年の Zen 以降）に合わせて調整する**（#3604）。実測（spectralnorm、実行時の `n`）では汎用 → v3 が AMD Zen3 で 87.8 → 67.2 ms、Intel Xeon 8581C で 57.1 → 45.4 ms。`native` は Zen3 で 109.8 ms と逆に遅く、一度既定にして取り消した（#3727 → #3734）。AVX2 を持たない CPU では `SIGILL` で落ちるので、そこに配るなら `--target-cpu portable`。aarch64 などほかのターゲットは汎用のまま。x86_64 Linux で rustup の `llvm-tools` が入っていれば、std のバックトレース表示部（gimli・addr2line・デマングラ。パニック時の `RUST_BACKTRACE` 表示にだけ使われる）をツールチェーンごとに一度だけ前もってコンパイルし、fat LTO の対象から外す（#4459）。fib のビルドが 2.2 秒から 0.8 秒になる。パニック時の表示は同じで、同じことを確かめたうえで使う。`ALMIDE_RELEASE_STD_UNSPLIT=1` で外さない従来の形に戻る |
| `--target-cpu <cpu>` | `--release` のネイティブビルドを調整する CPU（#3604）。既定はターゲットの系統で決まり、x86_64 なら `x86-64-v3`、それ以外は rustc の汎用 CPU（クロスビルドでもターゲットの三つ組で決まる）。`portable` は汎用 CPU、それ以外の値は rustc の CPU 名としてそのまま渡す（`native`、`x86-64-v4`、`neoverse-n1` など）。クロスビルドに `native` を指定するとエラー、`--target wasm` に指定してもエラー（wasm は CPU に依存しない）。ランタイムの rlib も同じ CPU でビルドし、ビルドキャッシュの鍵に CPU が入る |
| `--fast` | `--release` と同じ（互換のために残す） |
| `--unchecked-index` | 配列の境界チェックを無効化（unsafe） |
| `--no-check` | 型チェックをスキップ |
| `--locked` | `almide.lock` に無い依存のフェッチと、ロックを変える解決を拒否し、ロックを書かない(#4093)。`[native-deps]` を宣言するビルドでは、`almide-native.lock` が無いことと、`[native-deps]` の解決がそれと食い違うことも拒否する([package-system.md §6.2](package-system.md#62-native-rust-dependencies-native-deps))。CI 向け |
| `--repr-c` | struct/enum に `#[repr(C)]` を付与（C ABI 互換） |
| `--cdylib` | 共有ライブラリ（`.so` / `.dylib` / `.dll`）を生成。`-o` 省略時はカレントディレクトリの `lib<名前>.<拡張子>`（Windows は `<名前>.dll`）。Cargo の crate 名は `-o` ではなくパッケージ名（`almide.toml` の `[package].name`、無ければエントリファイル名）から作る（#3349） |

**`CARGO_BUILD_TARGET`**(#2772): `--target` が無いとき、環境変数 `CARGO_BUILD_TARGET` はターゲットの指定として
`--target <triple>` と同じに扱う（`--target rust` はそれを打ち消してホスト向けにする）。どちらの場合も almide は cargo に
ターゲットを明示し、子プロセスの環境からは `CARGO_BUILD_TARGET` を除く。以前はこの変数が cargo に漏れて成果物が
`target/<triple>/` に出る一方、almide は `target/<profile>/almide-out` を拾っていたため、前回のホスト向けバイナリを
黙って出力するか `expected binary not found` で落ちていた。ビルド前にその場所の古い成果物を消すので、cargo 設定の
`build.target` などで出力先がずれても古いバイナリは出ず、`expected binary not found` で止まる。ビルドキャッシュの鍵には
三つ組が入る。`almide run` / `almide test` はバイナリをこのマシンで実行するので、常にホスト向けにビルドする
（`CARGO_BUILD_TARGET` は子の cargo に渡さない）。

出力ファイル名のデフォルト:
- `almide.toml` があれば `[package] name`
- なければソースファイル名から `.almd` を除いた名前

#### rustc の下限（#4110）

ネイティブビルド（`almide run` / `build` / `test` / `bench`、cdylib と install の経路）は、
rustc や cargo を起動する前に `rustc --version`（PATH の rustc と、設定されていれば `$RUSTC`）を読み、
**rustc 1.97.0** 未満なら何もビルドせず終了コード 1 で拒否する。エラーには見つかった版、必要な版、
直し方（`rustup update`）が出る。下限は `src/cli/rustc_floor.rs` の `MIN_RUSTC` 一か所に書かれ、
max(1.77.2, CI が生成コードを検証する `RUST_TOOLCHAIN`) である。1.77.2 は CVE-2024-24576
（Windows の `Command` が `.bat` / `.cmd` への引数を cmd.exe で無害化しなかった）の修正版で、
古い rustc で作ったバイナリでは `process.exec` 経由のシェル注入が再び開く。
`--target wasm`（直接 emit）は rustc を使わないので対象外。

---

### `almide test`

`.almd` ファイル内の `test "name" { ... }` ブロックを検出・実行。

```bash
almide test                             # カレントディレクトリ以下を再帰スキャン
almide test spec/lang/                  # ディレクトリ指定
almide test spec/lang/expr_test.almd    # ファイル指定
almide test --run "pattern"             # テスト名でフィルタ
almide test --target wasm               # WASM ターゲットでテスト
almide test --json                      # the --json envelope; per-file results in .result.files
almide test --update-snapshots x_test.almd  # スナップショットの受理(期待値リテラルを書き換え)
```

| オプション | 説明 |
|---|---|
| `-r, --run <pattern>` | テスト名のパターンフィルタ(下記) |
| `--no-check` | 型チェックをスキップ |
| `--locked` | `almide.lock` に無い依存のフェッチと、ロックを変える解決を拒否し、ロックを書かない(#4093)。`[native-deps]` を宣言するビルドでは、`almide-native.lock` が無いことと、`[native-deps]` の解決がそれと食い違うことも拒否する([package-system.md §6.2](package-system.md#62-native-rust-dependencies-native-deps))。CI 向け |
| `--json` | The [`--json` envelope](#the---json-envelope); `result` is `{"files":[…]}`, one object per test file |
| `--target wasm` | wasm レグだけで実行（native fallback なし） |
| `--update-snapshots` | `testing.assert_snapshot` の不一致を受理し、呼び出し側の期待値リテラルをソース内で書き換える(`ALMIDE_UPDATE_SNAPSHOTS=1` でも同じ) |
| `--ci` | CI モード: スナップショットを一切書かない(`CI=true` でも同じ)。新規・乖離はどちらも失敗 |
| `--allow-no-tests` | 実行すべきテストが 0 件でも 0 で終了する(既定は 5) |
| `--show-output` | 通ったテストも含め、全テストが stdout / stderr に書いたものを表示する |

実行のたびに **実行テスト数**を報告する: `2 tests in 1 file`。`--run` が何かを除外した
ときは `0 tests in 1 file (2 filtered out)` のように除外数も付く。`--json` では
`result.files[]` の各要素が `"tests"` と `"filtered_out"` を持つ。

**ゼロの扱い**(#2084, #4264):

| 状況 | 終了コード | 理由 |
|---|---|---|
| `--run` が 1 件も一致しなかった | **5** | 何も走っていない。CI のフィルタの打ち間違いが緑に見えないように。メッセージはパターンが一致しなかったと言う。`--allow-no-tests` で opt-out |
| 実行すべきテストが 1 件も無かった | **5** | 事故。`--allow-no-tests` で opt-out |
| テストはあったが、全ファイルがスキップされ 1 件も走らなかった | **5** | 何も走っていない（#4325）。メッセージは `no test ran: N file(s) were skipped` と言う。`--allow-no-tests` で opt-out |

「テストが無かった」は**テストファイルが見つからなかった場合と、名指ししたファイルに
`test` ブロックが無かった場合の両方**に適用される。5 は 1(テスト失敗)と区別するための
専用コードで、呼び出し側が出力を読まずに判別できる。

この表は**ターゲットを問わない**: 同じファイル・同じ引数なら `--target wasm` も同じ終了
コードと同じ件数行(`0 tests in 1 file`)を返す。`main` も `test` ブロックも無いファイルは
レンダラの壁(WALL、そのレグが辞退した)ではなく「走らせるものが無かった」であり、両レグで
5 になる(#2204)。

**スキップは、同じ実行で 1 件以上のテストが走ったときだけ緑**(#4325)。`--target wasm`
のスキップは 3 種あり、要約行に種類ごとの数が出る（`1 passed, 0 failed, 2 skipped: 1 walled,
1 declared `// wasm:skip` (of 3 files)`、件数行は `1 test in 3 files, 2 files skipped`）:

| スキップ | 意味 |
|---|---|
| declared（先頭 3 行の `// wasm:skip`） | 作者が「wasm ではこのファイルを走らせられない」と理由付きで宣言した |
| walled（`WALL` 行） | wasm レグがそのプログラムを lower できなかった（E082 と同じ判定） |
| host unavailable | レーンを起動できない環境（`ALMIDE_TEST_WASM_RUNNER=wasmtime` で CLI が無い等） |

どれも「テストはあるが、このレグでは走らなかった」であって合格ではない。そこで規則は
1 つ: **実行全体で走ったテストが 0 件なら、スキップの有無にかかわらず 5**。宣言済みの
`// wasm:skip` ファイルも、そのファイル単独で `--target wasm` にかければ 5 になる（走らせた
ものが無い）。ディレクトリ実行で他のファイルのテストが 1 件でも走れば、宣言スキップは
緑のまま。以前はスキップがあると 0 件でも 0 で終わり、wasm で lower できない負の対照が
`0 passed, 0 failed, 1 skipped` で通っていた。

**組み込みホストに無い `@extern(wasm)` import はミスコンパイルではない**(#4324)。
`@extern(wasm, "m", "f")` を import するプログラムは、`almide run --target wasm` と同じ
文言（`this program imports `m.f` … has no host for it` と `--host js` の hint）で断られる:

- 既定の `almide test`（wasm 先行 + native fallback）: そのファイルは native で走り、
  `note: <file>: the wasm leg cannot run this file; its tests run on the native fallback`
  と理由が出る。「wasm-only miscompile」の WASM TRAP にはならない
- `--target wasm`: `almide run --target wasm` と同じく **FAIL**（終了 1）。そのホストを
  前提とするファイルは `// wasm:skip <理由>` で宣言する

テスト: `tests/test_zero_outcomes_test.rs`、両ターゲット一致は `tests/test_zero_exit_parity_test.rs`、
スキップと無ホストの判定は `tests/wasm_test_skip_verdict_test.rs`

**失敗したテストの出力は失敗報告の下に付く**(#2538)。`println` / `eprintln` で途中の値を
出したテストが落ちたとき、その出力が捨てられないようにするため:

```
FAILED: e.almd
  test: eprintln inside a failing test
  at:   e.almd:4
  expected: 2
  found:    1
  stdout:
    STDOUT: value is 42
  stderr (whole file — stderr carries no per-test boundary):
    DEBUG: value is 42
```

- **stdout はテスト単位**。native(libtest を `--test-threads=1` で実行)も wasm のランナーも
  テストの前後を stdout に印字するので、その間がそのテストの出力になる。
- **stderr はファイル単位**。どちらのハーネスも stderr にはテストの境目を書かないため分割
  できず、同じファイルの通ったテストの stderr も含む。ラベルがそう言う。
- 通ったテストの出力は既定で黙る。`--show-output` で全テスト分を表示する。
- native・wasm・既定レーン(wasm 先行、失敗は native で再実行)のどれでも同じ。

テスト: `tests/test_failure_shows_output_test.rs`

**ファイルのテスト実行は、そのファイル自身の `test` だけを走らせる**(#2550)。import した
モジュールの `test` は import 元のビルドには入らず、そのモジュールのファイル自身の実行で走る。
したがってディレクトリを渡した `almide test` では、どのテストもちょうど 1 回走り、落ちた
テストはそれを書いたファイルのパスとソース上の名前で報告される。native・wasm・既定レーンの
どれでも同じ。

テスト: `tests/imported_module_tests_not_rerun_test.rs`

`--run <pattern>` は **テスト自身の名前（`test "…"` に書いた文字列、`where` の case は
`名前 / case`）に対する大文字小文字を区別する部分文字列一致**である（#4264）。失敗報告に出る
名前をそのまま渡せば選ばれる: `--run "beta fails"`（空白のまま）も、`--run "値が無ければ"` の
ような ASCII 以外の名前も一致する。生成された関数名（`__test_almd_0001_beta_fails`、
`almide_ir::test_fn_name`）には一致させない — 以前はそちらに一致させていたため、空白や記号を
含む名前、ASCII 以外の文字で書いた名前（関数名では畳まれてハッシュが付く）を自分の名前で
選べなかった。

この規則は **native レグと wasm レグで同一**である（#2085）。述語は
`almide_base::names::test_name_matches_filter` の一つだけで、wasm はランナー合成の時点で
これで絞り、native は同じ述語で選んだテストの完全なパスを `--exact` で Rust のテスト
ハーネスに渡す。1 件も一致しないパターンは上の表のとおり 5 で終わる。

**ファイルの判定は終了コードだけでは決めない**(#4255)。テストの中で `process.exit(0)` を
呼ぶとプロセスは 0 で終わるが、残りのテストは走っていない。native は各テストが本体の
最後まで到達したときに `ALMIDE_TEST_LEDGER` の指すファイルへ自分の名前を追記し
（`test_module` テンプレート。プログラムの stdout ではないハーネス自身の記録）、選んだ
全テストの完了記録があるときだけ通し、wasm は組み込みホストがランナーの `main` が最後まで戻ったことを確かめる。
stock ランタイム(`ALMIDE_TEST_WASM_RUNNER=wasmtime`)は終了コードしか返さないので、ランナーが最後に出す完了の記録で確かめる。
足りなければそのファイルは失敗し、最初に終わらなかったテストの名前を出す。

wasm のランナーは、開始と完了の記録をテストと同じ stdout に出す。記録にはモジュールごとに乱数で作る
128 ビットの印が付き、ハーネスは印のある行だけを記録として読み、表示からは取り除く(#5290)。
プログラムは自分のモジュールを読めないので、テストが `test: x ... ok` のような行を出しても、
判定も、止まったテストの名前も、終わらなかった数も変わらない。stock ランタイムにはモジュールを
ファイルではなく stdin で渡す(wasmtime CLI が stdin から読めるのは unix だけで、Windows ではスクラッチのファイルを渡す)。

テスト: `tests/wasm_test_filter_parity_test.rs`、`tests/wasm_test_progress_report_test.rs`

wasm レグは `almide` バイナリに組み込まれた wasmtime ホスト（`almide run --target wasm` と同じもの）で動くので、PATH に `wasmtime` は要らない（#3046）。`ALMIDE_TEST_WASM_RUNNER=wasmtime` のときだけ、`almide build --target wasm` が出す stock 成果物（`to_wasi` 済み）を `wasmtime` CLI で動かす（比較用の経路）。どちらの経路でも、wasm レグが起動できなかったファイルがあれば、原因ごとに一度 `note: the wasm leg could not start for N file(s) (<原因>); they run on the native fallback` を出す。件数だけが痕跡になることはない。

テスト: `tests/test_wasm_leg_runner_test.rs`

スクラッチ成果物（CLI 経路で wasm レグが wasmtime に渡す `.wasm` モジュール）は実行ごとに固有の
`<cache base>/test-run-<pid>-<nonce>/` 配下に、ファイルの**絶対パス**のハッシュで命名して
置かれ、終了時に削除される（`ALMIDE_KEEP_SCRATCH=1` で残し、場所を stderr に出す）。
同名ファイルの並列実行や別ディレクトリの同名ファイルがパスを共有することはない（#1877）。
ネイティブ fallback のビルドキャッシュは `<cache base>/test/native/` に永続（同じく絶対パス鍵）。

この worker dir は**テストファイルの絶対パス 1 本につき 1 つ**で、それぞれが自分の `target/` を持つ。
放置すると消えるものが無い（名前を変えたテスト、消した worktree、消えたブランチの分が残り続ける:
2026-09-22 に 4,510 dir / 39 GB を実測）ので、`almide test` の開始時に**7 日間誰も使っていない
worker dir を空にする**(#2504)。判定は「その dir 直下と `target/<profile>/` のファイルの mtime」
— キャッシュヒットが実行するバイナリの mtime を更新する(#2500)ので、ビルドしていなくても
「使った」dir は残る。掃引は 1 日 1 回（`native/.almide-evict-stamp`）、各 dir の
`.almide-build.lock` を**待たずに**取り、取れなければ（他プロセスがビルド中）その dir は飛ばす。
lockfile は残すので、掃引後の dir は lockfile だけの空ディレクトリになる（理由は
[`almide clean`](#almide-clean) の節）。`ALMIDE_KEEP_SCRATCH=1` のときは掃引しない。
`almide clean` は年齢に関係なく全 worker dir を空にする。

年齢の規則は**別々のファイルを大量にテストする突発負荷**の中では発火しない（2026-09-24 に 2 時間で
7,144 dir / 84.9 GB に達してディスクを埋めた、#2608）。そこで worker キャッシュ全体に**サイズ上限**を
置く: 合計が `ALMIDE_CACHE_MAX_BYTES`（既定 `4G`、`0`/`off` で無効）を超えたら、最後に使われたのが
最も古い worker dir から順に、上と同じ手順（各 dir の lock を待たずに取る・lockfile は残す・
lock の下で「最後の使用が変わっていない」ことを再確認）で空にする。直近 2 分以内に使われた dir は
上限を超えていても空にしない（ロック無しのキャッシュヒットが存在確認から exec するまでの窓を守る）。
この掃引は 1 分に 1 回（`native/.almide-size-stamp`）。既定の 4 GiB は、worktree 複数と並走
エージェント 5 本の開発機で実測した 1 週間分の作業集合（worker 65 dir / 2.0 GB）の 2 倍。

同じ規則が**ランタイム rlib キャッシュ** `<cache base>/almide-rtlib-<key>/` にも効く(#2504)。
この dir はランタイムソース × rustc バージョン × opt レベルごとに 1 つ作られ、コンパイラを
ビルドし直すたび・ツールチェーンを上げるたびに新しい鍵になって古い方は二度とリンクされない
（2026-09-22 に 31 dir / 102 MB を実測）。リンクのたびに rlib の mtime を更新し、7 日リンク
されなかった dir を（自分が今使っている dir を除いて）空にする。掃引は 1 日 1 回、
stamp は `<cache base>/.almide-evict-stamp`。

テスト: `tests/test_scratch_race_test.rs`, `tests/run_cache_recovery_test.rs`

失敗の報告は**構造化ブロック**（`FAILED: <file>` に続けて `test:` / `at:` /
`hint:` / `diff:` または `expected:` `found:`）。複数行文字列・リスト・レコードは
単位ごとの実差分になる。ファイル内の失敗は**ソース行順**に並ぶので、2回の実行を
そのまま diff できる。

`--json` prints one [envelope](#the---json-envelope) line; `result.files` holds
one object per test file (these objects were printed one per line before #4590):

```json
{"schema_version":1,"ok":false,"diagnostics":[],"result":{"files":[
 {"file":"spec/lang/x_test.almd","status":"fail","exit_code":101,
  "failures":[{"name":"string mismatch","file":"spec/lang/x_test.almd","line":4,
               "op":"assert_eq","expected":"\"a\\nB\"","found":"\"a\\nb\"",
               "diff":"      a\n    - B\n    + b\n","message":"…"}]}]}}
```

テストの書き方:

```almide
test "addition" {
  assert_eq(1 + 2, 3)
}

test "string concat" {
  assert_eq("a" + "b", "ab")
}
```

- `test` ブロックは任意の `.almd` ファイルに書ける
- `*_test.almd` サフィックスは慣習（強制ではない）
- `test` ブロック内は暗黙の effect context（I/O 呼び出し可能）

#### スナップショット (`testing.assert_snapshot`)

期待値は**ソース内のリテラル**(第 2 引数)であり、sidecar ファイルは持たない
(expect-test 型)。`""` で書き始めて `almide test --update-snapshots <file>` を
実行すると、実測値がリテラルとして書き戻される(複数行なら heredoc)。
書き換えは呼び出し行のリテラルだけで、ファイルの他の部分はバイト単位で不変。

```almide
import testing

test "render" {
  testing.assert_snapshot(render(x), "")   // → --update-snapshots で実測値に書き換わる
}
```

- 不一致は通常の失敗として報告される(`expected:` / `found:` または `diff:` と、
  `accept:` 行に受理コマンド)。実行時の停止ブロックは両ターゲットで同一
  (`Error: snapshot mismatch` / `at: line N` / `expected:` / `found:`、exit 1、契約 C-336)
- `--update-snapshots` は 1 ファイルにつき「実行 → 書き換え → 再実行」を収束まで
  繰り返す(停止は最初の不一致で起きるため)。第 2 引数がリテラルでない
  (変数・補間文字列)場合は書き換えず失敗する
- CI モード(`--ci` / `CI=true`)では `--update-snapshots` は何も書かず、新規
  (`""`)・乖離とも失敗する。スナップショットはコードと同様にコミットして
  レビューする

---

### `almide check`

型チェックのみ実行。バイナリ生成なし。CI やエディタ統合用。

```bash
almide check                            # パッケージ内: src/ 配下の .almd を全部チェック (#2165)
almide check app.almd                   # 指定ファイルをチェック
almide check --deny-warnings            # 警告をエラーとして扱う
almide check --json                     # 診断を --json envelope の diagnostics で出力(パッケージ内なら src/ 全部、#2253)
almide check --effects                  # 各関数のエフェクト分析を表示
almide check --timings                  # フロントエンドの phase 別内訳
almide check app.almd --profile critical --allow IO  # critical profile (#567)
```

| オプション | 説明 |
|---|---|
| `--deny-warnings` | 警告をエラー扱い |
| `--profile critical` | 全関数に bounded profile を適用、capability は deny-all から(下記) |
| `--allow <CAP>` | `--profile critical` で capability を 1 つ許可(複数回指定可) |
| `--json` | The [`--json` envelope](#the---json-envelope): one row per diagnostic in `diagnostics`, `result` = `{"errors":N,"warnings":M}` (editor / agent integration) |
| `--budget NAME=N` | コンパイルコストの予算を 1 つ設定(下記、複数回指定可。`--profile critical` では拒否) |
| `--effects` | 各関数のエフェクト/ケイパビリティ分析。受け取ったクロージャを呼ぶ関数は `{} + whatever f (arg 1) does` と表示され pure に数えない(#3268)。クロージャのカテゴリ集合は値と一緒に流れ、呼ぶ側の呼び出し地点に課される(ADR-0026 D1、`docs/specs/effect-system.md`)。`[permissions]` 違反は `path:` 行で経路を示す(D4) |
| `--timings` | lex / parse / check の phase 別 wall time（#1311） |

`./almide.toml` にその節が宣言していないキー(`brnach = "main"` など)があると、
`check` / `check --json` / `build` / `run` / `test` / `bench` / `emit` を含む全コマンドが
何もする前にエラーで止まる(#3382 では警告、dialect epoch 17 からエラー):
行(`almide.toml:LINE`)・キー・その節が宣言するキー・1 編集距離の候補を出す。
エディタ(LSP)では文書のエラー診断になる。節ごとの宣言キーは
[package-system.md §6](package-system.md#6-dependency-declaration)、その一覧は
`src/project.rs` の `MANIFEST_SCHEMA` 1 つ。`git` も `path` も書かない依存の行だけは
警告のままで、終了コードは変わらない。

`almide check --explain CODE` was removed in #4590: it exits 2 with an error naming
[`almide explain CODE`](#almide-explain).

#### コンパイルコストの予算（ADR-0030, #4136）

コンパイラは信頼できない入力（PR の CI、ファイルを開いた瞬間の LSP、採点器、playground）を処理するので、
入力に比例して仕事が増えるフェーズにはそれぞれ名前付きの**予算**がある。予算は数える（ノード数・インスタンス数・
バイト数・段数）もので、秒や空きメモリでは測らない。だから同じ入力は、どの機械でも、native でも wasm 上の
コンパイラでも、CLI でも LSP でも同じ判定になる。超えたら定義済みの診断で終わり、クラッシュ・OOM・ハングにはならない。

- **ソースは予算を上げられない。** 属性・`almide.toml`・`almide.lock`・環境変数のどれも予算を読まない。
- **上げられるのはコマンドラインだけ**: `--budget NAME=N`（複数回指定可、全サブコマンド共通）。
  `--profile critical` は `--budget` を拒否する（既定の予算で判定する）。
- `almide budgets` が一覧、`almide budgets --md` が下表そのもの（`tests/compile_budget_test.rs` が一致を検査）。
- 隠しフラグ `--budget-report` は、終了時に各予算の観測最大値と数えた仕事量を stderr に出す
  （`scripts/measure-compile-budgets.sh` と上記ゲートが読む）。

<!-- almide budgets --md: begin -->
| Budget | Default | Counts | Exceeding it |
|---|---|---|---|
| `nesting` | 500 levels | depth of the tree one expression, pattern or type parses into, counted by the parser as it builds it: a level per bracket, block or branch, and per link in a run of operators, calls, field accesses or pipes | parse error `expression nesting too deep (max N)` |
| `type_size` | 256 nodes | nodes of one inferred type, counted as the checker builds an expression's type and as it resolves an inference variable — `let t1 = (t0, t0)` doubled 22 times was 3.7 GB (#4114) | E111 |
| `generic_instances` | 1000 instances | specialized instances of protocol-bounded generic fns one program monomorphizes, each instance's type arguments also held to `type_size`; polymorphic recursion would add a larger one per round without end | E112 |
| `manifest_bytes` | 1048576 bytes | size of one `almide.toml` or `almide.lock` read, the project's own or a dependency's, checked before and while it is read (#4194) | error `<file> is larger than N bytes` |
| `dependency_count` | 1000 packages | distinct packages one dependency resolution visits, the transitive closure included, counted before each is fetched | error `too many dependencies (N, max M)` |
| `dependency_depth` | 64 levels | length of the chain of dependencies from the root package to the one being resolved, counted before it is fetched | error `dependency chain too deep (N, max M)` |
| `exhaustiveness_steps` | 400 steps | recursive steps of the exhaustiveness and reachability check of one `match` (pattern-matrix usefulness is exponential in the worst case) | E113 |
<!-- almide budgets --md: end -->

#### `--profile critical`

`--profile critical`(#567)は bounded profile(ALS §B、E070–E078)を **全関数** に
適用する。`@bounded` 属性は要らない。critical で通るコードは通常モードでも必ず通る
(部分集合であって方言ではない)。高階呼び出しやクロージャ生成は E074 になる。

capability は deny-all から始まる。host に触れる stdlib 呼び出しは E076 になり、
`--allow` で許可した分だけ通る。`--allow` の語彙と、それぞれが許可する module は
`crates/almide-frontend/src/check/bounded.rs` の `CAPABILITY_GRANTS`:

| `--allow` | 許可する module |
|---|---|
| `IO` | `io`, `fs` |
| `Net` | `http`, `net`, `unix` |
| `Env` | `env`, `args` |
| `Time` | `datetime`, `duration` |
| `Rand` | `random`, `uuid` |
| `Process` | `process` |

`Fan` は無い。`fan.*` は critical profile の外にある(#1628)。この語彙は
`almide.toml` の `[permissions].allow` の leaf / parent capability 語彙とは別物。
たとえば critical の `Process` に対し manifest は `Proc`、manifest には `Fan` もある。
正確な leaf と parent 展開は `docs/specs/effect-system.md` §8 を参照。

```
$ almide check rd.almd --profile critical
error[E076]: an effect outside the declared capability is not admissible under `--profile critical`
  hint: capabilities start deny-all — grant one with --allow IO|Net|Env|Time|Rand|Process
$ almide check rd.almd --profile critical --allow IO
No errors found
```

`--profile critical` は `ffi.*` の memory-unsafe 呼び出しと `@extern` fn の
宣言を E100 で拒否し、`--allow` では許可できない。通常モードでも `ffi` の
使用は明示 import を要する。現在の surface は不透明な `Handle` と長さ・所有者を
持つ `Region` であり、削除された `RawPtr` や `bytes.from_raw_ptr` を使う例ではない。
詳細は [ffi](../stdlib/ffi.md) と `stdlib/ffi.almd`（ADR-0031）。

profile に関係なく、`almide build` は `@extern` や foreign pointer の使用を
`Built` 行に列挙する。これは保証境界の表示であって、その表示が無いだけで
完全なメモリ安全性の証明が得られるという意味ではない。

テスト: `tests/build_outside_guarantee_test.rs`

拒否されるもの(いずれも終了コード 1):

- 語彙に無い名前: ``error: unknown capability `io` in --allow — grantable capabilities are IO, Net, Env, Time, Rand, Process``
  と ``hint: did you mean `IO`?``。文面は `[permissions].allow` の拒否と同じ(#3247)
- `--profile` 無しの `--allow`: `error: --allow requires --profile critical`
- `critical` 以外の profile 名: ``error: unknown profile `strict` — the only profile is `critical` ``
- `--effects` との併用: `error: --profile is not supported with --effects`

`--json` とパッケージ全体の形(FILE 省略)も同じ profile で判定する。

テスト: `tests/critical_profile_test.rs`、`tests/manifest_permissions_test.rs`
(`critical_allow_suggests_the_nearest_capability`)

#### `--timings`

フロントエンドの時間を lex / parse / check に分解して stderr に 2 行出す。
1 行目は人間向け、2 行目は機械可読（キー名は API — `scripts/check-edit-loop-scale.sh`
の per-phase ratchet が読む）:

```
$ almide check --timings spec/lang/expr_test.almd
timings: lex 1.8ms (16.9%, 2443k lines/s) parse 1.6ms (15.3%, 2692k lines/s) check 3.9ms (35.9%, 1149k lines/s) | other 3.4ms | total 10.7ms over 4426 lines in 43 sources
almide-timings {"lex_ns":1812250,"parse_ns":1644211,"check_ns":3851626,"total_ns":10717583,"lines":4426,"bytes":109057,"sources":43}
```

- 計上は `--timings` を付けた時だけ有効。付けない実行は clock を一切読まない
  （計測が計測対象を動かさないため — 実測 A/B は `research/benchmark/editloop/scale.py` の冒頭）。
- `lines` / `sources` は **実際に lex したもの全部**。エントリと自プロジェクトの
  モジュールに加え、どのチェックも必ず払う auto-import 済み bundled stdlib を含む。
  lines/sec の分母はこれ。
- `other` は 3 phase 以外の残り（ファイル I/O、import 解決、canonicalize、
  unused 警告用の lowering）。残余に名前を与えないと任意の回帰を吸ってしまう。
- エラーで終了した check では出さない。時間が診断レンダラに行っているため。

テスト: `tests/check_timings_test.rs`（キー一式、各 phase 非ゼロ、二重計上なし、
`--timings` なしでは無出力）。ratchet 側は `scripts/check-edit-loop-scale.sh`。

`--json` の `diagnostics` の各行は
`{level, code, message, hint, here, try, try_replace, applicability, suggestions, repair?, context, file, line, col, end_col, secondary}`。
`try` は貼り付け可能な修正スニペット、`try_replace` はそれが置換するスパン、
`suggestions[]` は `{line, col, end_col, replacement, applicability}` の構造化された同じ修正。

**`repair`**(#2149): 修復の構造化フィールド。修正を持つ診断にだけ出る(持たない診断の
バイト列は従来どおり)。形は
`{"primary": Edit|null, "alternatives": [Edit], "example": "…"|null}`、
`Edit` は `suggestions[]` の要素と同じ `{line, col, end_col, replacement, applicability}`。

- `primary` — 診断が責任を持つ 1 つのスパン厳密な編集。`applicability` が
  `"machine-applicable"` のものだけを `almide fix` は無人で適用する。
  `docs/diagnostics/<CODE>.md` の `## Fix-it verdict` が **mechanical** のコードは、
  必ずこれを machine-applicable で出す(`tests/diagnostic_coverage_test.rs` が
  バイナリで判定し、`almide fix` 後に `almide check` が通ることまで確かめる)。逆に
  mechanical でないコードが machine-applicable を出すのも失敗(`diagnostic_harness_test.rs`)。
- `alternatives` — 別の読みに基づく編集。常に `"maybe-incorrect"`、決して自動適用しない。
- `example` — スパン厳密な編集が無いときの表示専用スニペット(プレースホルダ可)。

`suggestions[]` は `primary` と `alternatives` を順に並べたもの。`almide fix --json` の
`suggestions` と LSP の quickfix も同じ `repair` から作られる(machine-applicable な
`primary` は LSP で preferred になる)。

**位置の単位**(#2250): `line` は 1 始まりの行、`col` / `end_col` は **1 始まりの文字数**
(Unicode スカラー値の個数)。バイトでも表示幅でもない — CJK を含む 66 文字(98 バイト)の行の
末尾挿入は `col = 67`。`end_col` は排他的(その列の直前まで)で、`col == end_col` は
ゼロ幅の挿入点。バイトで数えるハーネスは UTF-8 を壊す。

**位置は必ずファイル上の実在する場所を指す**: heredoc の 3 行目にある `${…}` はその行・その列で
報告される(かつては文字列の先頭行に、デコード済みテンプレート全体を数えた列で出ていた)。
`)` が後続行にある呼び出しは `Span` が終端行を持たないため `(` のスパンだけを運ぶ —
その場合 E041/E042 の `!` 修正は `try` にだけ出て、`try_replace` / `suggestions` は付かない
(式の途中に `!` を挿す位置を渡すより、位置を出さない)。
テスト: `tests/fixit_span_on_line_test.rs`、`tests/interpolation_span_parity_test.rs`。

**構文エラーも JSON で出る**: トップレベル宣言が 1 つも成立しないファイルは
`Parser::parse` が `Err` を返し、共有の `parse_file` は人間向けテキストを stderr に出して
終了する。`--json` はパーサから診断を直接取り出してこの経路でも JSON を出す
（LLM が最も多く出すエラー種別が唯一テキストのままだった）。

**終了コードは素の `almide check` と一致する**(#2350): パースエラーまたは
`level` が `error` の診断が 1 つでもあれば `1`、警告だけなら `0`。かつては
「パースできたファイルは一律 `0`」で、型エラーは JSON 行に出したうえで終了
コードからは捨てていた。`--json` を読むのは人間ではなくエディタ・CI・ハーネス
であり、その消費者は終了コードで分岐して失敗時だけ payload を見る — つまり
拒否したプログラムが全部「合格」として通っていた。`fmt --json` が最初から
`--check` と同じ終了コードを返しているのと同じ規則で、`check --json` だけが
例外だった。

テスト: `tests/mcp_test.rs`（`json_check_reports_a_total_parse_failure_as_json`）

**パッケージ全体の JSON**(#2253): FILE を省いた `almide check --json` は、素の `almide check`
と同じ `src/` 配下の全エントリを同じ順で判定し、全診断を 1 つの envelope の `diagnostics` に並べる。各行の `file`
がどのエントリの診断かを言うので、それ以外の複数ファイル向けの形はない(エントリごとの
`: ok` 行も出ない — 行は診断だけ)。終了コードは単一ファイル形の集約: clean でないエントリが
1 つでもあれば `1`。判定は短絡させない — 最初の不合格エントリで止めると、その後ろの診断が
レポートから丸ごと消えるため、全エントリを判定してから集約する。
`--effects` は関数ごとのレポートなので従来どおり単一エントリ解決のまま。

テスト: `tests/check_package_entries_test.rs`（`json_judges_every_entry_and_each_row_names_its_file`、
`json_exit_code_is_one_when_an_entry_does_not_parse`）、
`tests/check_json_exit_code_test.rs`（両モードの終了コード一致、および
「終了コードが赤 ⇔ error 行を出した」の同値）

エラーコード:

| コード | 説明 |
|---|---|
| E001 | 型の不一致 |
| E002 | 未定義の関数 |
| E003 | 未定義の変数 |
| E004 | 引数の数が違う |
| E005 | 引数の型が違う |
| E006 | 純粋関数から effect 関数を呼んでいる |
| E007 | 純粋関数内の fan ブロック |
| E008 | fan 内での var キャプチャ |
| E009 | let/パラメータへの代入 |
| E010 | 非網羅的 match |

診断コードの解説は [../diagnostics/](../diagnostics/) を参照（上表は代表例）。

---

### `almide explain`

Explains a diagnostic code, or lists every code (formerly also reachable as
`almide check --explain CODE`; that spelling exits 2 with an error naming
`almide explain CODE`).

```bash
almide explain E001              # the reference page of one code (markdown)
almide explain E001 --json       # result = {"code":"E001","text":"…"}
almide explain --list            # one line per code
almide explain --list --json     # result = {"codes":[{code, mnemonic, severity, since, verdict}, …]}
```

`almide explain --list`(#2149)は全コードを 1 行ずつ出す(`--json` では `result.codes` の要素):
`{code, mnemonic, severity, since, verdict}`。`mnemonic` は `docs/diagnostics/<CODE>.md`
の題、`verdict` はその `## Fix-it verdict`(mechanical / conditional / not-fixable)、
`severity`(error / warning / error|warning)と `since`(そのコードを初めて出したリリース)は
`docs/diagnostics/codes.toml`。行の集合はコンパイラが出すコードの集合と一致し
(`with_code` の 77 + ビルド経路が `error[EXXX]` を直接出す E081–E083)、
severity はフィクスチャ全件で実際の level と照合される(`tests/explain_list_test.rs`)。

Tests: `tests/explain_list_test.rs`, `tests/explain_docs_test.rs`

---

### `almide fmt`

ソースファイルのフォーマット。

行長の上限は **100 字** (#2161)。呼び出しの引数リストと record リテラルは、
次のどちらかなら 1 メンバー 1 行 (末尾カンマ付き、閉じ括弧は元のインデント) に
並べる:

- 書き手が既に行を分けている (メンバーがソース上で別々の行にある)
- 1 行にした形が、その開始位置から 100 字を越える

どちらでもなければ 1 行のまま。メンバーが 1 つの容器は積まない。どちらの
配置も不動点 (整形結果をもう一度整形しても変わらない)。

```bash
almide fmt                              # src/**/*.almd を整形
almide fmt app.almd                     # 指定ファイルを整形
almide fmt --check                      # 差分があれば非ゼロで終了（CI 用）
almide fmt --check --json               # the same gate as one --json envelope (machine-readable)
almide fmt --dry-run                    # 書き込みせず差分表示
almide fmt --no-import-edit stdlib/     # import 行を一切触らず整形(splice-context ソース用)
```

| オプション | 説明 |
|---|---|
| `--check` | 比較のみ。未整形ファイルを stderr に列挙し、あれば終了コード 1 |
| `--json` | `--check` の機械可読版（`--check` を含意）。stdout に [envelope](#the---json-envelope) 1 行、終了コードは同じ |
| `--dry-run` | 整形結果を stdout に出すだけ。書き込まない |
| `--no-import-edit` | import 行を一切編集しない |

`--json` の出力（`result` が fmt のレポート）:

```json
{"schema_version":1,"ok":false,"diagnostics":[],"result":{"checked":2,"unformatted":["src/a.almd"],"unreadable":[],"verify_failed":false,"ok":false}}
```

`--json` も `--check` も書き込みは一切しない。整形の適用は `almide fmt <path>`。

テスト: `tests/mcp_test.rs`（`fmt_check_json_reports_drift_and_keeps_the_gate_exit_code`）

#### コメントの付け先

fmt は整形後に再パースして AST 同一性とコメント数を検証し（E054、#1309）、置き場のないコメントがあればファイルを触らず拒否する。置き場は次の 4 つ（`ExprComments`、#1404 / #1714 / #1326）:

| 書かれた位置 | 付け先 | 再出力 |
|---|---|---|
| `f(/* c */ a)` — ノードの前、同一行 | 後続ノードの leading | `/* c */ a`（ノードが動けば随伴） |
| `f(a /* c */, b)` / `1 /* c */ + 2` — ノードの後、区切り・閉じ括弧・演算子の前 | 直前ノードの trailing | `a /* c */`（カンマを越えない） |
| `1 + // c` ↵ `2` / `xs // c` ↵ `\|> f` / `x // c` ↵ `.m()` — 行末、式は次行に継続 | **行を終えるオペランド**の line_trailing | `1 // c` ↵ `  + 2` — オペランド直後で改行し、演算子・`\|>`・`.` が継続行を先導（`...` だけは行末に残す） |
| `xs` ↵ `  // c` ↵ `  \|> f` — 継続の合間の独立行 | 直前オペランドの line_between | 継続インデントで独立行のまま |

行末 `//` を演算子より前に書いても後に書いても同じ出力になる（正規形は演算子先導）。キーワードや区切りで終わる行の `//`（`then // c`、末尾 `.`、`match { // c`）には付け先がなく、引き続き拒否される。

---

### `almide query`

Semantic queries for agents and tools (#4590; formerly `almide ide` and the
interface view of `almide compile`). Each subcommand takes `--json`, which prints
one [envelope](#the---json-envelope) line.

```bash
almide query outline app.almd           # one line per public decl (fn / type / let)
almide query outline @stdlib/string     # a stdlib module's API
almide query outline app.almd --filter to_   # only names containing a substring
almide query doc string.to_upper        # signature + doc comment for one symbol
almide query doc helper --file app.almd # a user-defined symbol, looked up in a file
almide query interface                  # the project's module interface, human-readable
almide query interface parser           # one module by name (or a file path)
almide query interface app.almd --json  # the interface object in `result`
almide query stdlib                     # concatenated outlines of the core stdlib modules
almide query stdlib --modules string,list --json
```

| Subcommand | `result` under `--json` |
|---|---|
| `outline [FILE\|@stdlib/<mod>] [--filter S]` | the outline object (`module`, `source`, `types`, `constants`, `functions`) |
| `doc SYMBOL [--file F]` | `{"stdout":"…","stderr":"…"}` (the rendered text; no structured form) |
| `interface [MODULE]` | the interface object below |
| `stdlib [--modules m1,m2]` | `{"modules":[…]}` (the default set is string, list, int, option, result, map, set) |

`query interface --json` — the module interface for external tools (binding
generators etc.):

```json
{
  "module": "mathlib",
  "types": [{
    "name": "Point",
    "kind": { "kind": "record", "fields": [{"name": "x", "type": {"kind": "float"}}] },
    "abi": { "size": 16, "align": 8, "fields": [{"name": "x", "offset": 0, "size": 8}] }
  }],
  "functions": [{
    "name": "distance",
    "params": [{"name": "a", "type": {"kind": "named", "name": "Point"}}],
    "return": {"kind": "float"},
    "effect": false
  }],
  "constants": [],
  "dependencies": []
}
```

`abi` フィールドは具象型（ジェネリックでない）にのみ付与。C ABI のレイアウト（size, align, field offset）。


The `.almdi` artifact writer `almide compile MODULE [-o DIR]` (default
`target/compile`) still exists but is hidden from `--help`. The old interface
spellings `almide compile [MOD] --json` and `almide compile [MOD] --dry-run` exit 2
with an error naming `almide query interface`.

Tests: `tests/ide_outline_snapshot_test.rs`, `tests/ide_cache_only_test.rs`,
`tests/interface_stability_test.rs`, `tests/removed_spellings_stay_removed_test.rs`

---

### `almide mcp`

Model Context Protocol サーバを stdio で起動する。エージェント（Claude Code 等）が
コンパイラを **型付きツール呼び出し** として使うための口。人間向け出力を
モデルに読み解かせる工程を挟まないことが目的で、この工程こそが精度の漏れ口。

```bash
almide mcp                              # stdio で JSON-RPC 2.0（改行区切り）を待つ
```

対応メソッド: `initialize` / `tools/list` / `tools/call` / `ping`。
それ以外は JSON-RPC `-32601`（`capabilities` は `tools` のみを宣言する）。

ツール（6 つ。すべて CLI の `--json` envelope を経由する。返すのはその `diagnostics` / `result`）:

| ツール | 実体 | 返すもの |
|---|---|---|
| `almide_check` | `almide check --json` | 構造化診断の配列（`try`/`try_replace` 込み） |
| `almide_test` | `almide test --json` | ファイル単位の pass/fail + ランナー生出力 |
| `almide_api` | `almide query outline --json` / `query stdlib --json` | 公開宣言のシグネチャ一覧 |
| `almide_explain` | `almide explain <CODE>` | 診断コードの解説（markdown） |
| `almide_fmt_check` | `almide fmt --check --json` | 未整形ファイル一覧（書き込みなし） |
| `almide_survive` | `almide apply --with - --dry-run --json` | 編集を書き込む前の生存デルタ（下の `almide apply`） |

設計上の制約:

- **コンパイラへの入口は 1 本**。各ツールは `current_exe()`（= 自分自身）を
  サブプロセスとして起動し、CLI が既に出している `--json` envelope を読む。MCP 専用の
  出力経路を作らない（作れば必ず CLI とドリフトし、しかも誰も目で読まないので
  ドリフトが見えない）
- **人間向けテキストは決してパースしない**。機械可読な形が無い箇所
  （テストの個別失敗詳細 = #1313）は `*_unstructured` という名前のフィールドに
  そのまま入れて返す
- **書き込みツールは無い**。`fmt` は `--check` 形のみ。`almide_survive` は編集を
  判定するだけで書かない。適用は CLI（`almide apply --if-survives` / `almide fmt` /
  `almide fix`）で行う — エージェント自身のトランスクリプトに編集が残る

Claude Code プラグイン定義（MCP + LSP）: `tools/claude-plugin/`、
マーケットプレイス: `.claude-plugin/marketplace.json`、導入手順: [../mcp.md](../mcp.md)

テスト: `tests/mcp_test.rs`

---

### `almide apply`

Judges a proposed edit **before it is written** (#2147), and with a write gate
writes it. `--dry-run` only judges (this was `almide survive` before #4590; the old
spelling exits 2 with an error naming `almide apply --dry-run`).
編集をメモリ上で当て、
check・その編集に届くテスト・契約 fixture を編集の前後で走らせ、診断 / テスト /
契約ごとに `{unchanged, newly_broken, newly_fixed, removed}` を返す。`--dry-run` では
ファイルを決して書かない。

```bash
almide apply src/calc.almd --with fix.patch --dry-run --json   # unified diff, judge only
almide apply src/calc.almd --with new.txt  --dry-run --json    # ファイル全文
git diff src/calc.almd | almide apply src/calc.almd --with - --dry-run --json
almide apply src/calc.almd --with fix.patch --if-survives        # 生き残るときだけ書く
almide apply src/calc.almd --with fix.patch --force               # 判定に関わらず書く（判定は報告する）
```

- `--with <PATH|->` — 編集。unified diff（`--- ` / `@@ ` で始まる）か、ファイルの
  新しい全文。`--as auto|patch|text` で読み方を固定できる（既定 `auto`）。
  diff の hunk は文脈行と削除行が完全一致しなければ適用しない（あいまい適用は
  別の編集を判定することになるので、exit 2 で拒否）
- **到達集合**: 編集したファイル自身と、プロジェクト根（`./almide.toml` があれば `.`、
  無ければファイルのディレクトリ）以下の `.almd` のうち import の閉包がそれを読むもの。
  check は全到達ファイル、テストは `test` ブロックを持つ到達ファイル、契約は
  `// @contract: C-NNN` を持つ到達ファイル（native と `--target wasm` の stdout と
  exit code のバイト一致）
- **メモリ上で当てる仕組み**: 各レッグは子 `almide` プロセスで、編集後側だけ
  隠し引数 `--survive-overlay <PATH> --survive-overlay-text <FILE>` を渡す（#4129 で
  環境変数から引数に移した。環境変数だと、開発者が管理していない環境がどのビルドにも
  ディスク上と違うテキストをコンパイルさせられたため）。コンパイラの
  `.almd` 読み取りはすべて `almide::source_overlay::read_to_string` を通り、対象
  ファイルの読み取りだけが提案テキストを返す。提案テキストはツリーの外（システムの
  一時ディレクトリ）に置く
- `--timeout <秒>`（既定 600）— 子プロセス 1 本ごとの上限。超えたらプロセス
  グループごと kill し、テストは `timeout`、契約は `timeout` と報告する
- exit（`--dry-run`）: `0` = 生き残る、`1` = 生き残らない、`2` = 判定できない（読めない / hunk が
  当たらない）。`--json` 時は `2` も envelope（`ok: false`、エラー文を `message` に持つ診断 1 行）を stdout に出す

**生き残る** = error の診断・テスト・契約のどれも `newly_broken` に無く、
テスト・契約のどれも `removed` に無いこと（#4267）。テストを消せば何も
`newly_broken` にならないので、消すことは生き残ることではない。意図した削除は
`--allow-removed`（`--dry-run` でも書き込み時でも）で通す。MCP の `almide_survive` は
これを渡さない。名前は残ったまま、値を読むアサーション（`assert` / `assert_eq` /
`assert_ne` / `testing.assert_*` で、引数のどれかがリテラルでないもの）を全部失った
テスト（`assert(true)` や空の本体）は `newly_broken`（`after: "hollowed"`）になる。

warning の `newly_broken` は報告するが判定には入れない（`almide check` 自体が
warning で失敗しない。また未使用変数 lint は error の無いファイルでしか走らない
ので、最後の error を直すと元からあった warning が表に出る — これで拒否すると
直す編集ほど拒否される）。

**診断の同一性**（編集で行がずれる — ここが要）: 編集ファイルの前後テキストの
行 diff（LCS）で、変わらなかった行を編集前の行番号から編集後の行番号へ写す。
編集された行はどこにも写らない。編集ファイル以外は恒等写像。

1. `position` — 同じ check 対象・同じ `file`・同じ level / code / message で、
   編集前の位置を写した先が編集後の位置（行も列も）と一致
2. `position_renumbered` — 1 と同じだが、message は数字列を消すと一致
   （「first defined at line 12」のように行番号を引用する message は、同じ挿入で
   番号がずれる）
3. `content` — 前後どちらかが編集された行の上にあるとき、同じ対象・file・
   level / code / message なら同一（行を書き換えても error が残ったなら直っていない）

対にならなかった編集前の診断は `newly_fixed`、編集後の診断は `newly_broken`。
診断はそれ自体が悪い状態なので、check の `removed` は常に空。

**テストと契約の分類**（同一性はファイル + テスト名 / fixture + 契約 ID）:

| 編集前 | 編集後 | 分類 |
|---|---|---|
| あり | なし | `removed` |
| なし または 不良 | 良 | `newly_fixed` |
| なし または 良 | 不良 | `newly_broken` |
| 良 | 良 | `unchanged` |
| 不良 | 不良 | `unchanged` |

テストの状態は `pass` / `fail` / `ignored` / `not_run`（バイナリがそこまで
走らなかった）/ `compile_error` / `timeout`（良 = `pass` と `ignored`）。
契約は `holds` / `diverges` / `timeout`（良 = `holds`）。

**JSON（`schema_version: 1`、envelope の `result`）**:

```json
{
  "schema_version": 1,
  "file": "calc.almd",
  "edit": { "kind": "patch", "lines_before": 3, "lines_after": 3 },
  "written": false,
  "survives": false,
  "reach": { "root": ".", "checked": ["calc.almd", "calc_test.almd"], "tests": ["calc_test.almd"], "contracts": [] },
  "summary": { "check": {"unchanged":0,"newly_broken":0,"newly_fixed":0,"removed":0}, "tests": {"…": 0}, "contracts": {"…": 0} },
  "check": {
    "unchanged":    [ { "checked": "…", "matched_by": "position", "before": {…}, "after": {…} } ],
    "newly_broken": [ { "checked": "…", "before": null, "after": {…} } ],
    "newly_fixed":  [ { "checked": "…", "before": {…}, "after": null } ],
    "removed": []
  },
  "tests":     { "newly_broken": [ { "file": "calc_test.almd", "name": "add adds", "before": "pass", "after": "fail", "failure": {…} } ], "…": [] },
  "contracts": { "unchanged": [ { "fixture": "…", "contract": "C-NNN", "before": "holds", "after": "holds", "detail": {…} } ], "…": [] }
}
```

check の `before` / `after` は `almide check --json` の `diagnostics` の行を
**そのまま** 運ぶ（`almide check --json` に増えるフィールドは変更なしで届く）。
`failure` は `almide test --json` の失敗レコードと同じ形。JSON 化されずに失敗した
check 実行は `check.unstructured` に stderr ごと残す（黙って clean 扱いにしない）。
形を変える（名前・型・分類規則の変更）ときは `schema_version` を上げる。

**Writing** (without `--dry-run`, verify-then-write):

- `--if-survives[=true|false]` — 値は `true` / `false` のみ。それ以外
  （`maybe`、`1` など）は評価もせず書かずに exit 2（fail closed）。
  `--if-survives=false` は `--force` と併用したときだけ意味を持つ
- `--if-survives` も `--force` も `--dry-run` も無い `apply` は exit 2（書き込みには明示の門が要る）
- `--dry-run` は `--if-survives` とも `--force` とも併用できない（usage error）
- `--force` は値を取らないフラグ（`--force=yes` は usage error）
- 書き込みは原子的（同じディレクトリの一時ファイルに書いて fsync、元の権限を
  写して rename）。判定中にファイルが変わっていたら書かずに exit 2
- exit: `0` = 書いた、`1` = 生き残らないので書かなかった、`2` = 判定前に拒否
- `--json` の `result` は上の JSON に `written` と `forced` を足したもの

LSP からは独自リクエスト `almide/survive`
（params `{textDocument: {uri}, text?, patch?}`、どちらも無ければ開いているバッファを
提案とみなす）、MCP からは `almide_survive` で同じ JSON が返る。どちらも CLI を
子プロセスで走らせる。

テスト: `tests/survive_test.rs`（`tests/survive/` の golden delta 4 本 — テストを
壊す patch / 行挿入をまたいで残る error と直る error の全文編集 / 注釈だけの中立
patch / `repair`（#2149）付きの E031 をそのまま `newly_broken` に運ぶ patch — と、
`--dry-run` が書き込まないこと・書き込みの拒否と受理）、`tests/mcp_test.rs`、
`tests/lsp_test.rs`

---

### `almide init`

新しいプロジェクトを作成。

```bash
almide init
```

生成物:

```
almide.toml               [package] name, version, edition
src/
  main.almd               effect fn main テンプレート
tests/                    テスト用ディレクトリ
CLAUDE.md                 AI 向けプロジェクト説明
```

`name` はカレントディレクトリ名から自動生成。

---

### `almide update`

ロック済み git 依存を、その ref の**現在の remote head** へ前進させる(#1131)。

```bash
almide update almai      # 指定の依存だけ
almide update            # tag 固定でない全依存(依存の先も含む)
```

- `almide.lock` は意図的に sticky(`fetch_all_deps` が pin を再利用して再現性を守り、
  既存依存への `almide add` も同じ pin を書き戻す)。前進の唯一の正規手段が本コマンド。
- **tag 固定の依存は動かさない**(マニフェストの要求そのものが変わるため。skip を報告)。
- 名前は `almide.toml` の依存名か、`almide.lock` の entry 名(他のパッケージを通じて入る依存。`"<name>@<ref>"` の形も可)。
  名前を省くと、直接の依存に続けて、依存の先で tag 固定でないものも前進させる(#5203)。
- 選ばれなかった pin は動かさない。前進した結果、新しく要るようになったパッケージは entry を足し、要らなくなった entry は落とす。
- 前進先のコミットを取得し、その tree の `sum` も lock に書く(ADR-0035。[package-system.md §6.5](./package-system.md))。
- ref の解決はプロセス内 git クライアントの ref 一覧 1 回(`git` プロセスは起動しない)。
- ネットワークに触れる前に所有者を `[trust] owners` と照合する(#4093)。
- `almide.toml` の `git` がロックと違う依存(ソース変更)は、tag 固定でも古い pin を捨てて新しいソースから
  ロックし直す。ビルドはソース変更を拒否し、本コマンドを案内する([package-system.md §6.3](./package-system.md))。

出力は `name <old12> -> <new12>`(初回ロックは `name -> <new12>`)。

`almide update --sums` は何も前進させない。tree sum 以前に書かれた lock の `sum` のない entry それぞれについて、
pin されたコミットを remote から取得し(キャッシュは読まない)、すべてのオブジェクトを pin に対して再ハッシュし、
その tree の `sum` を書く。ソース・ref・コミットは変えない。`sum` のある entry はそのまま、信頼していない所有者は
通常のフェッチと同じく拒否、remote にないコミットも拒否。どれか 1 つでも失敗すれば lock は書かない。
`sum` のない entry は他のすべてのコマンドで拒否され、そのエラーがこのコマンドを案内する(#5102、[package-system.md §7](./package-system.md))。
出力は entry ごとに `name sum = <sum>`。

### `almide add`

依存パッケージを追加する。順序は「解決 → ソースの型付き読み取り(ADR-0035 D1)→ 所有者の信頼確認 → 存在確認(ref 一覧)→ フェッチ →
`almide.toml` と `almide.lock` の書き込み」(#4093)。拒否・失敗はすべて終了コード 1 で、両ファイルを一切変えない。

```bash
almide add bindgen                      # github.com/almide/almide-bindgen(パッケージ一覧のスナップショットで解決)
almide add almide/almide-bindgen        # 同上(パッケージ名 bindgen)
almide add user/repo@v0.1.0 --trust github.com/user   # github.com/almide 以外の所有者は --trust が要る
almide add --git https://example.com/team/repo.git --tag v1.0 --trust example.com/team mylib
almide add almide/almide-ui@v0.1.0 --subdir almide_ui  # サブディレクトリのパッケージ
almide add user/repo --dry-run          # 解決・信頼判定・存在確認だけを表示し、何も書かない
```

| フラグ | 意味 |
|---|---|
| `--trust <owner>` | ソースの所有者(`host/owner`、github.com なら `owner` だけでも可)を信頼し `[trust] owners` に書く。解決した所有者と一致しなければエラー |
| `--dry-run` | 解決結果・信頼判定・存在確認を表示して終了。フェッチも書き込みもしない(拒否される追加なら終了コード 1) |

`--yes` / `--force` や、すべてを信頼する環境変数は存在しない。所有者を書いた許可だけが通る
([package-system.md §6.3](./package-system.md))。存在しないリポジトリは not found として報告し、近い
almide パッケージがあれば実行できる `did you mean \`almide add <x>\`` を添える(提案だけで置き換えない)。

短縮記法:
- `almide add name` → github.com/almide の `name` パッケージ(パッケージ名とリポジトリ名が違う場合は
  埋め込みスナップショット `src/almide_packages.txt` で引く。無ければ `https://github.com/almide/{name}`)
- `almide add user/repo` → `https://github.com/{user}/{repo}`
- `@v0.1.0` → `tag = "v0.1.0"`
- `--subdir <dir>` → `subdir = "<dir>"`(#3381、[package-system.md §6.1](./package-system.md))。パッケージ名は
  subdir の最後の要素(`--git` 指定時は第 1 引数)。

フェッチと検査(subdir の存在・`almide.toml` の package name が依存名と一致・推移的依存の所有者)が
通ってから `almide.toml` と `almide.lock` に書き込む。失敗時は両方を元に戻す。

---

### `almide trust`

所有者を `almide.toml` の `[trust] owners` に加える(#4093)。`almide add` を経ない依存(推移的依存、
手書きのマニフェスト行)が拒否されたとき、その拒否メッセージが示す 1 手。

```bash
almide trust github.com/bob     # [trust] owners = ["github.com/bob"]
almide trust bob                # github.com/bob と同じ
```

---

### `almide grant`

プログラムが届くものと `almide.toml` が許しているものを、`check` と同じ判定で比べ、許可の行を
届くものとちょうど同じになるように `almide.toml` に書く(ADR-0041 D4・D14)。足りない行は足し、
どの入口も届かない行は消す。`check`・`build`・`run`・`test` は設定ファイルを書き換えない。
書き換えるのはこのコマンドだけで、書いたあと差分を人が確かめる。

```bash
almide grant                    # プロジェクトの入口を全部判定して書く(main のあるファイル・src/mod.almd・テストのあるファイル)
almide grant src/main.almd      # 入口を名指す
almide grant --dry-run          # 書く内容を出すだけで、書かない
```

- 書くのは葉(`Net.fetch` など)と、ソースに文字列リテラルで書かれた場所。親(`Net`)と `"*"` は書かない。
- 表は届いたパッケージごと: プログラムは `[permissions]`、依存は `[permissions.of.<package>]`、テストだけが届く分は
  `[permissions.test]`。すでにある一覧には足し、どの入口も届かない種類は消す。種類が消えた場所の一覧も消す。
  `native` の一覧は消さない。
- 入口が複数あるとき、テストのファイルが `[permissions.test]` に求める行は、ほかの行を書いたあとの表でテストを判定し直してから
  書く。プログラムの表が持つ種類を `[permissions.test]` に書いて消すことはしない。プログラムの表からテストの表へ移す種類
  (`only tests reach it`)は、場所の一覧と一緒に 1 度で書く。`--dry-run` では、先に書く行を出し、
  `[permissions.test] is judged again once the lines above are written` と出す。
- 入口を名指さないとき、コンパイルできない入口は判定から外し、`note: <file> does not compile, so no line is written
  or removed on its account` と出して続ける。その入口が届くものは分からないので、どの種類も「届かない」とは判定しない
  (`check` の決まりと同じ)。名指した入口がコンパイルできなければ、そのエラーで止まる。
- 実行時に決まる場所は人が書く。コマンドは `… is yours to finish` と出して非ゼロで終わる。
- 依存の場所が実行時に決まるとき、その依存の `almide.toml` が同じ種類の場所を書いていれば、それを提案に入れ、
  `as stated by <package> in its own almide.toml` と出す(D17)。`"*"` は入れない。
- 足す行も消す行もなければ `Nothing to grant` と出して 0 で終わる。

テスト: `tests/package_grants_test.rs`、`tests/permission_table_attack_test.rs`

---

### `almide remove`

Undoes `almide add` (#4590): drops the dependency NAME (the key as declared in
`almide.toml`) from `almide.toml` `[dependencies]` and from `almide.lock`.
`[trust] owners` is left as it is — `almide trust` is its own verb.

```bash
almide remove bindgen
almide remove bindgen --json   # envelope; result = {"stdout":"…","stderr":"…"}
```

Tests: `tests/dep_git_subdir_test.rs`

---

### `almide tool install`

Formerly `almide install` (#4590); the old spelling exits 2 with an error naming
`almide tool install`. The flags are unchanged.

```bash
almide tool install github.com/almide/<repo>          # 既定のブランチの最新コミット
almide tool install <spec> --tag v1.2.0               # タグ
almide tool install ./path/to/project                 # ローカルのディレクトリ
almide tool install <spec> --name tool --bin-dir ~/bin
```

パッケージを取得し、そのパッケージをルートプロジェクトとして `--release` でビルドして、bin ディレクトリ
（`--bin-dir`、`ALMIDE_INSTALL`、既定 `~/.local/bin` の順）に置く。

- **信頼**（#4184）: 取得元の持ち主（`host/owner`）は、既定で信頼される `github.com/almide` か、
  `--trust <owner>` で名指ししたものに限る。それ以外は**取得する前に**拒否する。`almide add` と同じ規則。
  ローカルのディレクトリには信頼は要らない。
- **ネイティブコード**（#4184）: パッケージ自身のネイティブコード（`native/` の Rust、`[native-deps]`
  のクレートとその build script、`@extern(rust|c)`）は、ビルド時に利用者の権限で動く。
  `[permissions] native` が見るのは依存だけなので、install はそれを列挙し、`--allow-native`
  が無ければ拒否する。純 Almide のパッケージはフラグ無しで入る。
- **置き場所**（#4183）: 名前（`[package] name` か `--name`）は 1 つの素の識別子
  （英字・数字・`_`、数字で始まらない）でなければならない。出力は bin ディレクトリ内の一時名に作ってから
  rename で置くので、宛先の symlink の先には決して書かない。almide が入れていない既存のファイル
  （bin ディレクトリの `.almide-installed` に記録が無いもの）や symlink は、`--force` が無ければ置き換えない。

テスト: `tests/install_destination_test.rs`、`tests/install_native_gate_test.rs`

---

### `almide upgrade`

Updates almide itself to the latest release, or to the named one (formerly
`almide self-update`; the old spelling exits 2 with an error naming
`almide upgrade`). The archive's checksum is checked and its Sigstore attestation
is verified with `gh attestation verify`; without `gh`, or when verification fails,
the upgrade is refused unless `--skip-attestation` is given (#4127, the same rule
as `tools/install.sh` / `tools/install.ps1`).

```bash
almide upgrade                        # the latest release
almide upgrade v0.69.1                # a named release
almide upgrade --skip-attestation     # checksum only (proves integrity, not origin)
```

Tests: `scripts/check-installer-attestation.sh` (the installers' twin of the rule)

---

### `almide deps`

依存パッケージの一覧を表示（`--path NAME` は下記）。依存を取得し、各パッケージ(直接依存の後に、それらを通じて
入る依存)について version、ケイパビリティ集合(`[permissions].allow` が検査するカテゴリ。
`@extern` fn は全カテゴリ)、持ち込むネイティブコード(`native/`、`[native-deps]`、
`@extern(rust|c)` fn)と、それが `[permissions].native` で許可されているかを表示する(#4093)。
許可の無いネイティブコードを持つ依存は `build` / `run` / `test` / `bench` が拒否する
(`docs/specs/package-system.md` §6.4)。
別のパッケージを通じて入る依存のうち、求めたパッケージの `almide.lock` に中身の記録が無いものには
`unchecked:` の行が付く(ADR-0045、同 §7)。
直接の依存のうち、コンパイラに同梱した台帳に無いもの(枝、台帳より新しい版、`subdir` のパッケージ、
`github.com/almide` の外)には `outside the ledger:` の行が付く(ADR-0047)。

```bash
almide deps
# bindgen = https://github.com/almide/almide-bindgen (v0.1.0)
#   version: 0.1.0
#   capabilities: none
#   native code: none
# nat = path ../nat
#   version: 0.1.0
#   capabilities: Abort, Env.read, Env.write, FS.read, FS.write, Fan, IO.stderr, IO.stdin, IO.stdout, KV, Net.fetch, Net.listen, Proc, Rand, Time
#   native code: native/natval.rs; @extern fn `number` (src/mod.almd:2) (granted by [permissions].native)
# almide_ui = https://github.com/almide/almide-ui (v0.1.0) subdir almide_ui
#   ...
```

---

### `almide deps --path`

Prints a dependency's local cache directory (formerly `almide dep-path NAME`; the
old spelling exits 2 with an error naming `almide deps --path NAME`). Every
dependency is fetched first, then NAME (the key as declared in `almide.toml`) is
looked up; an unknown NAME is `Dependency 'NAME' not found in almide.toml`.

```bash
almide deps --path bindgen
# ~/.almide/cache/trees/<sum>/src
almide deps --path almide_ui     # subdir 依存: 共有 tree 内のパッケージディレクトリ
# ~/.almide/cache/trees/<sum>/almide_ui/src
almide deps --path bindgen --json
# {"schema_version":1,"ok":true,"diagnostics":[],"result":{"name":"bindgen","path":"/abs/dir"}}
```

用途: 依存パッケージの `.almd` ファイルを `process.exec("almide", ["run", path])` で実行する場合のパス取得。

Tests: `tests/dep_git_subdir_test.rs`, `tests/dep_relative_transitive_path_test.rs`

---

### `almide clean`

キャッシュをクリアする。対象は 6 つ:

| 対象 | 場所 |
|---|---|
| 依存キャッシュ | `~/.almide/cache/` |
| インクリメンタルキャッシュ | `./.almide/cache/` |
| コンパイルキャッシュ | `./target/compile/` |
| native ビルドスクラッチ(#2500) | `ALMIDE_RUN_PROJECT_DIR`（既定 `<cache base>/run`）と `<cache base>/build-cdylib` |
| `almide test` の worker dir(#2504) | `<cache base>/test/native/<key>/` を 1 つずつ |
| ランタイム rlib(#2504) | `<cache base>/almide-rtlib-<key>/` を 1 つずつ |

**ビルドスクラッチの「空にする」は完了形の振る舞いであって、やり残しではない。** 各 dir の
`.almide-build.lock` を取ってから中身を消す（進行中のビルドは完了してから消える）ので、
dir は lockfile だけを持つ空ディレクトリとして残る。lockfile を消さないのは意図的で、消すと
「その lockfile を開いて待っている builder」と「次に来て新しい lockfile を作る builder」が
**別 inode をロックして排他が壊れる** — 同じ dir で 2 つのビルドが同時に走り、片方のバイナリが
もう片方のものになる(#1877 と同じ壊れ方)。消えるのは容量（worker dir なら 1 本あたり数 MB）、
残るのは 0 バイトのファイル 1 つ。

空にした dir ごとに `Cleaned <path>` を stderr に 1 行出す（worker dir と rlib dir はそれぞれ
`Cleaned <native> (N test worker dir(s))` / `Cleaned <temp>/almide-rtlib-* (N runtime rlib dir(s))`
と 1 行にまとめる）。何も無ければ `No cache to clean`。

```bash
almide clean
```

テスト: `tests/run_cache_recovery_test.rs`

---

### `almide verify`

`almide build --target wasm` が出荷する wasm モジュールの証明書（ownership / call-modes / bounds / init / fields / names / caps / caps-transitive の witness）を、**独立版数の別バイナリ `almide-verify`** に再検査させる (#2152, #4011)。`almide verify` 自身は検査器を持たない subprocess shim で、`almide-verify` を **almide 実行ファイルの隣 → PATH** の順に探して起動し、標準入出力と終了コードをそのまま返す。見つからなければ **linked fallback は無く**、名前付きエラー `error[verifier-missing]` で終了コード 127。

```bash
almide build app.almd --target wasm               # app.wasm を書く
almide verify app.almd                            # 証明書 bundle を生成し、app.wasm の SHA-256 に結びつけて almide-verify bundle に渡す
almide verify app.almd --artifact out/app.wasm    # 結びつける成果物を明示する（無ければ・一致しなければエラー）
almide verify app.almd --emit app.bundle          # bundle をファイルに残す（almide-verify が無くても書く）
almide verify --mir app.almd --emit m.bundle      # MIR lowering の witness（coverage.sh 用、ビルドとは無関係）
almide verify ownership w.cert                    # .almd 以外の引数は almide-verify にそのまま渡る
almide-verify --version                           # 検査器自身の版数（コンパイラとは独立）
```

- `almide` 側で走るのは **untrusted な producer** だけ。`almide build --target wasm` と同じ経路（structural leg）でプログラムをビルドし、そのビルドが emit 時に記録した witness を bundle に書く（`crates/almide-wasm/src/witness_bundle.rs`。CI の `proofs/structural-wall.sh` が判定する bundle と同じ producer）。判定は常に `almide-verify`。
- **成果物への結びつけ**: `--artifact` の名指し、または `almide build` の既定出力（`app.almd` なら `app.wasm`）が在れば、そのバイト列がこのビルドの出すモジュールと一致することを確かめ、SHA-256 を bundle（version 2 の `artifact` 行）に書く。`almide-verify` はファイルから digest を計算し直し、不一致なら REJECT。一致しない（古い）ファイルは producer が拒否する（終了コード 1）。ファイルが無ければ version 1 の bundle（ビルドが出すモジュールについての判定）になり、その旨を note で出す。
- `http.serve` などで component として出荷されるプログラムは対象外（終了コード 1、理由を表示）。対象はプレーンな `almide build --target wasm` が書く core module。
- `almide-verify` はコンパイラの crate を一切リンクしない（`crates/almide-verify`、依存ゼロ）。各性質の判定は `proofs/` の Coq 検査器（`check_xc` / `check_names_cert` / `check_caps_cert` / `check_prog_cert` / `check_modes_cert` / `check_bounds_cert`）の転写で、定理は Rocq kernel が検査する。
- witness を記録できなかった frame は bundle に `uncertified` として名前つきで載る（黙って飛ばさない）。
- `./almide.toml` の `[permissions].allow` があれば `effect fn` の宣言 capability をそれに絞る（caps witness が reject できるようになる）。plain `fn` の上限は console 出力（ADR-0022）で、manifest では広がらない。
- `almide verify --mir app.almd [--emit b]` は #4011 以前の挙動: MIR lowering の witness（関数ごとの ownership / names / caps と call-modes）を書く。#2761 以降 MIR から出荷される wasm バイトは無いので、これはビルドではなく MIR についての判定。残している理由は `proofs/coverage.sh` がこの経路で MIR の証明書 producer を駆動し、その coverage floor が ratchet だから（`--artifact` とは併用できない）。MIR の witness を判定する gate は `proofs/gate.sh` / `proofs/corpus-wall.sh`。

`almide-verify` の終了コード: 0 = 全 witness ACCEPT（CERTIFIED）、1 = REJECT あり、または witness が 0 件、3 = 全 ACCEPT だが uncertified な関数あり（INCOMPLETE）、2 = 使い方の誤り・読めない入力・不正な bundle。

テスト: `tests/verify_shim_test.rs`（shim の委譲・不在時の名前付きエラー・終了コード転送・成果物への結びつけと古いファイルの拒否・manifest を超える capability の REJECT）、`crates/almide-verify/tests/coq_examples.rs`（Coq の全 `Example` と `build-checker.sh` の固定行）、`crates/almide-verify/tests/cli.rs`

---

### `almide repl`

Starts the interactive REPL. A bare `almide` (no subcommand) no longer starts it:
it prints the grouped help and exits 0 (#4590).

```bash
almide repl
```

- An input is read to its end: while a `{` `(` `[` or `"""` is open, or a line ends in `=`, `then`,
  `else`, `,` or an operator, the next line belongs to it (the prompt is `... `). A pasted line that
  starts with `|`, `|>`, `else` or `.`, or an indented line after a declaration, continues it too.
  A line starting with `:` drops what is open and is taken as a command.
- A pasted `main` is run at once, with the session's declarations around it. It is not kept, and it does
  not see the session's `let`s.
- An expression of type `Unit` is run and prints no answer of its own.

Tests: `tests/repl_test.rs`

---

## Legacy Mode

ファイル名が `.almd` で終わる引数を最初に指定すると、`emit` コマンドとして扱われる:

```bash
almide app.almd --target rust           # → almide emit app.almd --target rust
almide app.almd --target rust --repr-c  # #[repr(C)] 付き Rust 出力
almide app.almd --emit-ast              # AST を JSON で出力
almide app.almd --emit-ir               # 型付き IR を JSON で出力
```

`--target rust` の出力は、使う標準ライブラリのランタイムを含む 1 本の Rust ソースで、`rustc` 単体でコンパイルできる。ただし外部クレートに頼るモジュール（`zlib` は `flate2`）を使うプログラムはそのクレートが要るため、`almide build` / `almide run`（cargo 経由）でビルドする（#4750）。

---

## Exit Codes

| コード | 意味 |
|---|---|
| 0 | 成功 |
| 1 | コンパイルエラー、テスト失敗、依存解決失敗、fmt --check の差分など |
| 2 | コマンド固有の使い方・入力・判定不能エラー（各節参照）。clap の usage error と、#4590 で改名された旧綴り（[Renamed commands](#renamed-commands)） |
| 3 | almide verify: witness は ACCEPT だが未認証関数が残る INCOMPLETE |
| 5 | almide test: 実行対象が 0 件（--allow-no-tests で変更可） |
| 127 | `almide verify`: 独立検査器 `almide-verify` が見つからない（`error[verifier-missing]`） |

---

## Global Options

| オプション | 説明 |
|---|---|
| `-h, --help` | ヘルプ表示（各コマンドにも付く） |
| `-V, --version` | バージョン表示（例: `almide 0.34.2`） |

---

## 環境変数

`ALMIDE_*` の環境変数は `almide_base::env::SWITCHES`（`crates/almide-base/src/env.rs`）が
唯一の台帳で、`almide switches` で列挙できる（#2205）。下表は `almide switches --md` の出力
そのもので、`scripts/check-env-switches.sh`（CI `checks`）が台帳に無い名前・コンパイラ側の直接の
`std::env::var("ALMIDE_…")` 読みを、`tools/almide-gates env-switches-doc` がこの表と台帳の差分を拒否する。

- 真偽値の意味は一つ: 未設定・空・`0`・`false`・`off`・`no` が OFF、それ以外は ON。
- 種別 `route`（実行するレッグを強制する）と `gate`（既定の検査を迂回する）のスイッチが ON のときは、
  そのプロセスで最初に読まれた時点で stderr に 1 行（`[almide] ALMIDE_X is set: …`）が出る。
  強制されたルートで出た verdict は、そう名乗る。
- **スイッチ錠**（#4129）: 種別 `route` / `gate` / `ablation` / `trap` / `instrument` は「何をコンパイルするか・どの検査を走らせるか」を
  変える。リリースビルド（`almide --version` が `(release…)` と名乗るもの）は、こうしたスイッチを環境から
  受け継いでも無視し、stderr に `[almide] ALMIDE_X is set but IGNORED: …` と 1 行出す。効かせるには
  コマンドラインで `--allow-switch ALMIDE_X` と名指しする（複数回可）。CI、`.envrc`、devcontainer、
  エディタのタスクなど、開発者が管理していない環境が、レビューしたものと別のソースをコンパイルさせたり
  検査を飛ばさせたりできないようにするため。ツールが自分で立てるスイッチ（`almide test` の
  `ALMIDE_NO_RTLIB`、`--time-report` の `ALMIDE_FUEL_PROBE`）は錠の対象外。開発ビルドは従来どおり
  環境を読み、隠しフラグ `--lock-switches` でリリースと同じ錠をかけられる。
  錠が何を抑えるかは各スイッチが宣言した種別で決まるので、その宣言を検査する: 錠の外の種別
  （`debug` / `tool` / `runtime` / `harness` / `ci`）のスイッチは、どれを ON にしても生成される
  Rust・wasm・ネイティブプログラムの出力が変わってはならない（`tests/switch_scope_test.rs`）。
  リリースビルドが既定で錠をかけることは `almide_base::env::lock_engaged_by_default` の単体テストと、
  リリースワークフローが成果物そのものに走らせる `scripts/check-release-switch-lock.sh` で確かめる。
- `--profile critical` は、こうしたスイッチが環境から 1 つでも ON で渡ると、`--allow-switch` の有無に
  関係なく拒否する（exit 1）。
- `instrument` は生成物に計測（割り当てカウンタ、固定・毒入れアロケータ）を足すもの: プログラムの
  計算は同じだが出荷物とは別物なので錠の対象。
- `harness` はテストハーネス（`tests/`, `crates/*/tests`, `tools/`）が読むフック、`ci` はワークフローと
  `scripts/` だけが使うもの、`runtime` はコンパイルされたプログラム自身が実行時に読むもの。

<!-- almide switches --md: begin -->
| 変数 | 種別 | 説明 |
|---|---|---|
| `ALMIDE_ABORT_SITE=value` | runtime | the testing.assert_aborts site a native test child runs (ADR-0029): set by the parent when it re-executes the test binary; never set by hand |
| `ALMIDE_ALLOC_COUNT` | instrument | build the native program with a counting allocator that prints `__ALMD_ALLOC allocs=N deallocs=N reallocs=N peak=N` on stderr when `__almide_main` returns (the native borrow oracle's allocation lane, tests/native_borrow_oracle_test.rs) |
| `ALMIDE_BANG_RETURN` | ablation | turn OFF the per-position `!` desugars of the v1 lowering so every `!` reaches the bind-position rule or walls loudly (the decline-matrix probe) |
| `ALMIDE_BASELINE_BIN=value` | harness | a compiler from before the sockets route: tests/net_wasm_default_route_test.rs byte-compares a socket-free program's preview 1 module against it |
| `ALMIDE_BENCH_DIR=value` | harness | the fixture directory of the structural leg's perf probe (default `crates/almide-wasm/tests/perf`) |
| `ALMIDE_BENCH_MAIN_NS=value` | harness | the file `almide bench` points a benched native binary at: the spliced `main` timer writes its elapsed nanoseconds there (#2980, the main-only boundary) |
| `ALMIDE_BIN=value` | harness | path of the `almide` binary the test harnesses, scripts and workflows drive (default: `target/release/almide`, then PATH) |
| `ALMIDE_BORROW_OWN_ALL` | ablation | make BorrowInsertion own every borrow-eligible param, as before inference existed — the ablation the ownership certifier's C4 sensitivity test drives, and the borrow-inference perf knob |
| `ALMIDE_BOUNDED_DEBUG` | debug | print why a bounded-loop bind declined (v1 lowering) |
| `ALMIDE_BUF_ASSERT` | trap | make a write through a `Buf` trap when its block is shared, so a run checks the checker's claim that a `Buf` has one owner (#5509); off, nothing is emitted |
| `ALMIDE_BUILD_PROVENANCE=value` | ci | read by `build.rs` at BUILD time: `release` makes `almide --version` say `(release)`, anything else (including unset) says `(dev)`. Set only by `.github/workflows/release.yml`, the one thing that builds from a tag, so a binary claiming to be a release had to come from there (#2384) |
| `ALMIDE_BUILD_SHA=value` | ci | read by `build.rs` at BUILD time: the commit `almide --version` names beside the build kind, truncated to 9 characters. Passed in by `make install` and the release workflow rather than read from git in the build script, which would rebuild the root crate after every commit (#2384) |
| `ALMIDE_CACHE_MAX_BYTES=value` | tool | the size bound of each native build cache under the private per-user cache base — the `almide test` worker cache (`<cache base>/test/native`, least recently used worker dirs emptied first) and a build scratch dir's per-program binaries and objects (`<cache base>/run`): `4G` (default), `512M`, a byte count, or `0`/`off` for no bound (#2608) |
| `ALMIDE_CAPTURE_MOVE_OFF` | ablation | make CaptureClone clone every capture again, as before #2231, instead of moving a value whose sole user is the closure — the ablation the ownership certifier's sensitivity test drives |
| `ALMIDE_CERTIFY_OWNERSHIP=value` | debug | run the native ownership certifier after the pass pipeline (#2231): `report` prints every violation, `fail` aborts the build on one, `off` skips it; unset = `fail` in a debug build, `off` in a release build |
| `ALMIDE_CI_BASE=value` | harness | the commit a sliced CI run diffs HEAD against to find the change's own files (a PR's base sha, a merge group's base_sha): every fixture the change touches joins the `ALMIDE_CI_SLICE` slice; scripts/ci-slice-prepare.sh resolves it into `ALMIDE_CI_TOUCHED` |
| `ALMIDE_CI_SEED=value` | harness | the commit sha whose first 7 hex digits rotate the `ALMIDE_CI_SLICE` residue class, so consecutive commits judge different slices (CI passes `github.sha`); unset = offset 0 |
| `ALMIDE_CI_SLICE=value` | harness | `k` > 1 makes every corpus-iterating test and script judge a commit-rotated 1-in-k slice of its fixtures plus the ones the change touches, skip its whole-corpus staleness / completeness checks and never rewrite a ledger (crates/almide-corpus/src/ci_slice.rs, scripts/lib/ci-slice.sh); CI sets it on PRs and merge groups whose base is not main; unset or 1 = the full run, unchanged |
| `ALMIDE_CI_TOUCHED=value` | harness | a file listing the repo-relative paths the change touches, one per line (written by scripts/ci-slice-prepare.sh); read instead of running `git diff` against `ALMIDE_CI_BASE` |
| `ALMIDE_COMPILER_STACK=value` | tool | stack size in bytes of the compiler driver thread (default 256 MiB); a deep input that overflows it is the regression test's subject |
| `ALMIDE_COMPONENT_ADAPTER` | route | route `--component` through the preview1 adapter instead of the direct component emission |
| `ALMIDE_COMPONENT_P3` | route | emit a WASI 0.3 component (stdio over component-model streams, the async canonical ABI) under `--component` (a program whose op set names a tcp / udp / name-lookup op or an http client op builds as this component without the switch, since preview 1 has neither sockets nor http); runs on a stock wasmtime 46+ with no feature flag (`wasmtime run app.wasm`, `-S http` for an http client — ADR-0023 step 1) |
| `ALMIDE_CONTROL_ADMIT_CODEC_AT_INPUT` | ablation | make an `@input_sink` parameter (`http.decode_json[T]`) admit a type that is also `Encode` (a `Codec` type) instead of E110: the negative control of the row-22 input-type gate (tests/input_sink_test.rs), whose over-post cell must flip from E110 to `is_admin=true`; never set otherwise |
| `ALMIDE_CONTROL_ADMIT_HAND_DECODE` | ablation | make the request-decode flow gate (E110's flow half, #4232) admit request data decoded by hand into a type that is also sent out (`User.decode(json.parse(http.body(req))!)` into a `Codec` type): the negative control of tests/input_sink_test.rs, whose hand-decode program must flip from E110 to `is_admin=true`; never set otherwise |
| `ALMIDE_CONTROL_BIN=value` | harness | an `almide` binary the security route tests (`tests/effect_value_laundering_test.rs`, `proc_category_test.rs`, `permissions_routes_test.rs`) run INSTEAD of the one under test — the negative control: a build without the check fails their assertions (#4151, #4155) |
| `ALMIDE_CONTROL_IGNORE_SKIP_DECODE` | ablation | make the Codec derive read a `@skip_decode` field from input again: the negative control of the #4108 field-skip matrix gate (tests/codec_field_skip_test.rs), which must flip its `admin=false` cell; never set otherwise |
| `ALMIDE_CONTROL_NO_TYPE_SHARING` | ablation | make every clone of a type copy its whole tree instead of sharing its element lists (ADR-0030 D5): the negative control of the type-sharing gate (tests/compile_budget_test.rs), whose doubling chain with the type-size budget lifted must then build exponentially many type lists; never set otherwise |
| `ALMIDE_CORPUS_FILTER=value` | harness | substring filter over the fixture paths the 3-way oracle test evaluates |
| `ALMIDE_CORPUS_SHARD=value` | harness | `k/N` (1-based) walks the k-th modulo slice of the SORTED spec/wasm_cross corpus in the six corpus giants (#2381), read after the sort; `merge/N` reads the N shards' partials from `ALMIDE_CORPUS_SHARD_DIR` and judges the whole-corpus ceilings and the name-keyed bridge ledger; unset = the unsharded gate |
| `ALMIDE_CORPUS_SHARD_DIR=value` | harness | directory where a sharded corpus gate writes its walked-fixture list and its partial counts / bridge names, and where `merge/N` reads them; unset = a local slice that writes nothing |
| `ALMIDE_CORPUS_WEIGHTS_DIR=value` | harness | directory where a corpus gate records the wall it measured per fixture (`weights/<column>.<gate>[.<k>-of-<N>].txt`, `stem<TAB>ms`) for scripts/gen-corpus-weights.sh to render into proofs/corpus-weights.txt, the table the balanced `k/N` slices read (#2457); CI points it at the shard-partials dir so the committed table is rendered from the runner's own ratios (#2502); unset = nothing recorded |
| `ALMIDE_COVERAGE_CONDITION=value` | ci | the coverage ratchet's condition tag (which baseline row a push is judged against) |
| `ALMIDE_COVERAGE_NATIVE_LEG=value` | ci | `1` makes proofs/coverage.sh also run `almide test spec/ --target rust`, the native codegen workload (#3195); defaults to ALMIDE_COVERAGE_CONDITION |
| `ALMIDE_CWD=value` | runtime | the writer's working directory, set by `almide run` for the wasm host so relative fs paths resolve as on native (C-137); never set by hand |
| `ALMIDE_DBG_ANF` | debug | print why a lambda lift or statement inline declined (v1 lowering) |
| `ALMIDE_DBG_BANG` | debug | print the `!` unwrap decisions of the v1 bind lowering |
| `ALMIDE_DBG_BORROW=value` | debug | dump every native borrow-inference signature key containing the value, per fixed-point iteration, and the keys each call site consults |
| `ALMIDE_DBG_CELLS` | debug | print the captured / mutated / celled variable sets (v1 lowering) |
| `ALMIDE_DBG_CERT=value` | debug | print the ownership certificate lines of the named function, by value (v1) |
| `ALMIDE_DBG_CONTLIFT` | debug | print why a poison-oracle continuation lift rolled back (v1 lowering) |
| `ALMIDE_DBG_DESUGAR_FN=value` | debug | print the fully desugared body of the fn named by the value (v1 lowering; was `DBG_DESUGAR_FN` before #2205) |
| `ALMIDE_DBG_DESUGAR_RAW` | debug | with `ALMIDE_DBG_DESUGAR_FN`, print the raw pre-desugar body too (was `DBG_DESUGAR_RAW`) |
| `ALMIDE_DBG_ELEM` | debug | print why a list-literal Block element declined (v1 lowering) |
| `ALMIDE_DBG_FAN` | debug | print the fan lowering's prefetch, pattern and instance-parallel decisions (structural leg and embedded host) |
| `ALMIDE_DBG_FAN_ESTIMATE_NS=value` | ablation | plan every `fan` offer of the embedded wasm host that has a measurement from the value (ns per element) instead of what the previous offer measured: the test hook that pins the cost model's verdict on a known cost whatever the machine's speed (tests/wasm_fan_par_test.rs, #4910); never set otherwise |
| `ALMIDE_DBG_GINIT` | debug | print the eager top-let init runner's admission set and why an extended runner declined (v1 lowering, C-007) |
| `ALMIDE_DBG_INOUT` | debug | print why a `mut` param keeps the move-mode convention instead of the in-out lend (native v1) |
| `ALMIDE_DBG_LINK` | debug | dump the wasm link demand set and what each key resolves to |
| `ALMIDE_DBG_LOWER_FN=value` | debug | print the fully desugared body the v1 lowering actually lowers, for the fn named by the value (was `DBG_LOWER_FN`) |
| `ALMIDE_DBG_NESTED_MATCH` | debug | print why a nested-match chain was refused (v1 lowering) |
| `ALMIDE_DBG_QQ` | debug | print which path lowered each `??` (match-first vs route fallback, v1 lowering) |
| `ALMIDE_DBG_ROUTER` | debug | print a stdlib call name refused for its registered signature, with the mismatch and the argument types (v1 lowering) |
| `ALMIDE_DBG_TCO` | debug | print the tail-call-to-loop admission decisions (v1 lowering) |
| `ALMIDE_DBG_TRAP` | debug | print the wasm trap's backtrace and host state when the embedded host catches one |
| `ALMIDE_DBG_WHILE` | debug | print the while-loop lowering decisions (v1 lowering) |
| `ALMIDE_DEBUG_CALL_OPS` | harness | print the call ops of every lowered fn (the classify_corpus example) |
| `ALMIDE_DEBUG_EFFECTS` | debug | print the effect inference pass's per-function results (native codegen) |
| `ALMIDE_DEBUG_MIR_OPS` | harness | print every MIR op with its index (the classify_corpus example — the certificate-bisection instrument) |
| `ALMIDE_DEBUG_STD_SPLIT` | debug | say why a `--release` native build links with the plain fat-LTO profile instead of the backtrace split (#4459): the missing tool, the moved std symbol, the probe whose panic output differed |
| `ALMIDE_DECISION_SITES_TSV=value` | harness | a file the decision-site detector (tests/decision_sites_test.rs) writes its found keys to, `key<TAB>item<TAB>owner`, for the Almide judge `tools/almide-gates decision-sites`; unset = nothing written |
| `ALMIDE_DEFAULTS_DEBUG` | debug | print the record-default resolution when no default keys were found (native codegen) |
| `ALMIDE_DEPS_CACHE_ONLY` | tool | resolve dependencies only from what is already on disk: a dependency not in the cache is an error, nothing is cloned and `almide.lock` is never written. Set by `almide mcp` on every tool child (#4179) |
| `ALMIDE_DISABLE_OPT` | ablation | run the optimiser pipeline with every optional pass off (ablation; the always-on enabler passes still run) |
| `ALMIDE_DUMP_IR=value` | debug | dump the IR after the named passes (comma-separated, or `all`) on the native pipeline, and the post-chain body of every fn whose name contains the value on the v1 pipeline |
| `ALMIDE_DUMP_MIR` | debug | print every lowered fn's op stream before the native render runs |
| `ALMIDE_DUMP_VERIFY` | debug | print the native render's verification transcript |
| `ALMIDE_DUMP_WMIR=value` | debug | print the lowered wasm-leg op stream of every fn whose name contains the value |
| `ALMIDE_DWARF_FIXTURES=value` | harness | the DWARF line-table span-resolution measurement (`crates/almide-wasm/tests/dwarf_lines.rs`, ignored test): the `.almd` files to measure, comma-separated (#1315) |
| `ALMIDE_ENFORCE_PERMISSIONS` | tool | refuse a project whose almide.toml writes no `[permissions]` table, as the next release does, where this release warns with the table to write (ADR-0041 review answer 7); it only makes the build stricter |
| `ALMIDE_EXPECT_BASELINE` | harness | make tests/net_wasm_default_route_test.rs fail instead of skipping the byte comparison when ALMIDE_BASELINE_BIN is unset |
| `ALMIDE_EXPECT_TOOLS` | harness | make a harness test FAIL instead of skipping when an external tool (wasmtime, wasm-tools) is missing; CI sets it |
| `ALMIDE_F32_SWEEP_N=value` | harness | how many xorshift32 bit patterns the Float32 printer sweep prints (`${x}` and `float32.to_string`) and compares with Rust f32 Display on each leg (default 100000; tests/float32_to_string_cross_target_test.rs) |
| `ALMIDE_FAKE_RUSTC_VERSION=value` | harness | the version a fake `rustc` reports in tests/rustc_floor_test.rs, which forwards every other invocation to `ALMIDE_REAL_RUSTC` (the rustc-floor refusal's probe) |
| `ALMIDE_FALLBACK_NAMES` | tool | make `almide test` print one `FALLBACK <file>` line per file the wasm leg did not pass — the wasm coverage ratchet's data feed |
| `ALMIDE_FAN_COST_OFF` | ablation | go parallel on every `fan` offer the cost model (#3341) would keep sequential — the pre-#3341 behaviour, on both legs (native threads and the embedded wasm host's instances); the ablation the crossover measurement and the parallel-path tests use |
| `ALMIDE_FAN_PAR_OFF` | ablation | keep `fan` chunk maps off the structural leg's instance-parallel offer (#3003): every chunk runs sequentially in the run's own instance |
| `ALMIDE_FAN_SEQUENTIAL` | runtime | run `fan.*` sequentially in the native runtime, and build a `--host js` fan over async hooks with one suspension per element instead of the overlap protocol (#3383) — a determinism lever for measurement; the observable result is the same by contract |
| `ALMIDE_FAN_THREADS=value` | runtime | cap the worker count of `fan`'s parallel maps on both legs — native threads and the embedded wasm host's chunk instances (#3003; a measurement lever for thread-scaling curves, the observable result is the same by contract; default: available parallelism) |
| `ALMIDE_FLAGS_BIN=value` | tool | the compiler research/benchmark/perf/bench.py asks for the native `--release` rustflags (`almide build --print-release-rustflags`) when the measured one predates that flag (#3883); it must share the measured build's release flags; unset asks the measured compiler |
| `ALMIDE_FLOAT_SWEEP_N=value` | harness | how many xorshift64 bit patterns the float printer sweep prints and compares with Rust `format!` on each leg (default 100000; tests/float_to_string_cross_target_test.rs) |
| `ALMIDE_FMOD_SWEEP_N=value` | harness | how many xorshift64 bit-pattern pairs the float `%` sweep compares with Rust `%` on each leg, as Float and as Float32 (default 20000; tests/float_fmod_cross_target_test.rs) |
| `ALMIDE_FN_ESCAPE_OFF` | ablation | make BorrowInsertion borrow EVERY fn-typed param as `&dyn Fn`, escaping or not (#2288) — the ablation the ownership certifier's C5 sensitivity test drives |
| `ALMIDE_FORCE_METER_CODEGEN` | route | build a metered (fan.bounded / fan.min / fan.timeout) native program through the standard codegen with its own deterministic meter, even when the whole program renders on v1 or its regions splice — the differential that holds the codegen meter to the v1 render (#3673) |
| `ALMIDE_FORCE_METER_SPLICE` | route | build a metered (fan.bounded / fan.min / fan.timeout) native program through the standard codegen with the v1-rendered regions linked in, even when the whole program renders on v1 — the differential that holds the two routes' spends equal (#3669) |
| `ALMIDE_FUEL_PROBE` | route | insert fuel charges into the native render (the charge probe); `almide run --time-report` sets it internally. Native-only: the wasm leg carries no charge trace (#2752) |
| `ALMIDE_FUZZ_BASE=value` | harness | the first seed of the differential fuzz's fixed seed range (default 0) |
| `ALMIDE_FUZZ_HOST_ORACLE` | harness | run the differential fuzz in host-oracle mode (arm selection is deterministic per seed and mode) |
| `ALMIDE_FUZZ_ITERS=value` | harness | how many seeds the differential fuzz's fixed range covers (default 200) |
| `ALMIDE_GPU_REQUIRED` | harness | fail the GPU leg's parity tests when no wgpu adapter is found instead of printing SKIP (#4236; the `gpu-parity` CI job sets it over lavapipe; crates/almide-gpu-run/tests/int_map_parity.rs) |
| `ALMIDE_HEAP_TRACE` | debug | print the interpreter's heap-block allocations and frees |
| `ALMIDE_HTTP_MAX_RESPONSE_BYTES=value` | runtime | the http client's cap on a buffered response in bytes, read by the compiled program (default 1 GiB; 0 = no cap, #2825) |
| `ALMIDE_HTTP_TIMEOUT_SECS=value` | runtime | the http client's connect and read timeout in seconds, read by the compiled program (default 30; 0 = none) |
| `ALMIDE_INLINE_OFF` | ablation | turn the structural leg's small scalar-fn inliner off (#2980): every call kept, for an A/B |
| `ALMIDE_INSTALL=value` | tool | the directory `almide tool install` installs binaries into (overrides the default `~/.local/bin`) |
| `ALMIDE_INTERP_SWEEP_THREADS=value` | harness | interp sweep thread count; 1 = serial (#2381) |
| `ALMIDE_IR_FAULT=value` | route | inject an IR violation after the named optimiser pass, so the per-pass verifier can be watched turning red in the release binary (a release build honours it only with `--allow-switch ALMIDE_IR_FAULT`, #4129) |
| `ALMIDE_KEEP_BUNDLED_FNS` | ablation | keep every function of a loaded bundled stdlib module instead of only the ones the program reaches (#4328) — the A/B switch for the reach pruning |
| `ALMIDE_KEEP_SCRATCH` | tool | keep the `almide test` scratch build directory instead of deleting it |
| `ALMIDE_LINK_ALL_SELF_HOST` | instrument | link EVERY registered self-host body into a structural wasm build (src/wasm_leg.rs `link_self_host`), so the emitter lowers them all — the census of what any program could link (#4005, with `ALMIDE_PRIM_SHAPE_LOG`); the program's reachability still prunes what ships |
| `ALMIDE_LIN_DEBUG` | debug | print the linear prover's contract rounds: each table function's result, its call sites' arguments and facts, and the inferred preconditions (crates/almide-lin-prove, #4005 A4) |
| `ALMIDE_LIN_PIVOTS=value` | tool | the linear prover's simplex-pivot budget per module (default 2000000): past it the bodies left unproven stay in the counted class; it changes which certificate is written, never what a program computes (#4005 A4) |
| `ALMIDE_LSP_TRACE` | debug | print every LSP request and response the language server handles |
| `ALMIDE_MANIFEST_TREE_CHECK=value` | ci | the parity-manifest generators' stale-tree refusal (#2405, scripts/lib/oracle-header.sh): `strict` (default) refuses an ORACLE that is not `<Cargo.toml version> (dev…)`, is stamped with a commit other than HEAD, or is unstamped and older than the sources; a worktree behind its upstream; and an untracked spec/ fixture. `gate` keeps only the untracked-fixture check (scripts/check-parity-goldens.sh vouches for CI's artifact). `off` is the deliberate override |
| `ALMIDE_MIGRATE_PRECEDENCE_WRITE` | harness | rewrite every tracked `.almd` whose `??` reads differently since dialect 16 with `almide fix`'s migration instead of failing (#4531, tests/precedence_regroup_corpus_test.rs) |
| `ALMIDE_MONO_DEBUG` | debug | print the monomorphisation discovery and instantiation decisions |
| `ALMIDE_MP_PROBE` | debug | print the mut-param analysis decisions (IR) |
| `ALMIDE_MUTATION_BASE=value` | ci | the base ref the mutation gate diffs against |
| `ALMIDE_MUTATION_BUDGET_SECS=value` | ci | the mutation gate's time budget in seconds: past it no new mutant starts and the rest are named as deferred (0 / unset = none) |
| `ALMIDE_MUTATION_SCOPE=value` | ci | which mutation set the mutation gate runs |
| `ALMIDE_MUTATION_SHARD=value` | ci | this job's shard index of the mutation gate |
| `ALMIDE_MUTATION_SHARDS=value` | ci | how many shards the mutation gate is split into |
| `ALMIDE_NAMES_DEBUG` | debug | print the native name-verification map and its scoped shadowing decisions |
| `ALMIDE_NATIVE_DRILL_COND_I64` | ablation | make the certified native render keep every comparison an i64 0/1 tested with `!= 0`, never a branch-only `bool` — the negative control of the branch-only comparison render in scripts/check-native-v1-perf-small.sh (recursion_depth_within_limits) |
| `ALMIDE_NATIVE_DRILL_FORCE_MOVES` | ablation | make the certified native render move every copy whose source it does not already know is dead, ignoring the MIR liveness verdict — the negative control of the copy-to-move liveness rule (#4006) |
| `ALMIDE_NATIVE_DRILL_NO_MOVES` | ablation | make the certified native render keep every copy it would elide (no in-place `list.push`, a clone for each last-use Dup/SetLocal) — the negative control of scripts/check-native-v1-perf.sh (#4006) |
| `ALMIDE_NATIVE_WALL_LOG=value` | tool | a file each verified native render wall appends one `wall<TAB>route<TAB>source-hash<TAB>reason<TAB>caller` line to (#4006): how scripts/check-native-walls.sh --cli-log counts the walls of the programs the CLI test files build |
| `ALMIDE_NO_AVAIL_CHECK` | gate | bypass the E081 stdlib availability check (the measurement escape the availability probe builds through) |
| `ALMIDE_NO_RTLIB` | route | build the native runtime inline instead of linking the prebuilt runtime crate (the self-contained cargo path; `almide test` sets it for the harness build) |
| `ALMIDE_NO_VERIFIED_OK` | gate | re-enable the retired `--no-verified` legs (the v0 fallback) instead of refusing the flag |
| `ALMIDE_OMEGA=value` | route | the baked ω ordinal for deterministic wall-deadline replay: the artifact cuts at the n-th wall check without reading the clock (`-1` / unset = live) |
| `ALMIDE_OMEGA_RECORD` | route | make the native artifact print `__ALMD_OMEGA <ord>` at each region exit whose deadline fired (record on native, replay anywhere) |
| `ALMIDE_ONLY_PASS=value` | ablation | run the optimiser with ONLY the named optional pass (plus the always-on enablers); an unknown name is a hard error |
| `ALMIDE_ORACLE_KEEP` | harness | keep the programs the native borrow-mode oracle generates (tests/native_borrow_oracle_test.rs) instead of deleting them after the run |
| `ALMIDE_ORG_DIR=value` | ci | the checkout directory of the org repos the cross-repo verification scripts walk |
| `ALMIDE_P3_HTTP_STOP=value` | ablation | make the p3 http shim answer its static error right after stage N of the request build (1..=5), to localise a hang |
| `ALMIDE_PASS_EDGES=value` | harness | extra `A<B` pass-order edges (comma-separated) the shuffle honours — the bisection instrument that names the pair a shuffle divergence needs declared |
| `ALMIDE_PRIM_SHAPE_LOG=value` | debug | append the address shape of every self-host `prim` load and store the structural wasm emitter lowers or declines to the file named by the value (crates/almide-wasm/src/prim_shape.rs, #4005) |
| `ALMIDE_PROBE_DUMP=value` | harness | the path the heap probe writes its emitted wasm to |
| `ALMIDE_PROBE_IR=value` | harness | the path the heap probe writes its lowered IR to |
| `ALMIDE_PROBE_OUT=value` | harness | the file a charge-probed native program writes its `__ALMD_PROBE` meter line to; `almide run --time-report` sets it to a fresh temp path so the program's own stderr is never read as the reading (#3489). Unset = the line goes to stderr |
| `ALMIDE_PROBE_SRC=value` | harness | the source file the heap probe compiles (unset = the probe is skipped) |
| `ALMIDE_PROFILE` | debug | print per-pass and per-phase timings of the native pipeline |
| `ALMIDE_REAL_RUSTC=value` | harness | the real `rustc` the fake one in tests/rustc_floor_test.rs runs for anything but `--version` |
| `ALMIDE_REGION_DEBUG` | debug | print the region-window pass's decisions (native and structural leg) |
| `ALMIDE_REGION_OFF` | ablation | turn the region-window allocation pass off (native and structural leg) |
| `ALMIDE_REGION_TRAP_STALE` | trap | arm the native region prelude's stale-reference trap (#2200) |
| `ALMIDE_RELEASE_STD_UNSPLIT` | ablation | link a `--release` native build with std's backtrace printer inside the fat-LTO module, as before #4459, instead of the precompiled split sysroot + object: the negative control of scripts/check-release-build-time.sh and the A/B switch of the perf rows |
| `ALMIDE_REPO=value` | ci | the repository slug a release script targets |
| `ALMIDE_RUN_PROJECT_DIR=value` | tool | the scratch dir `almide run` / `almide build` compile native binaries in, instead of `<temp>/almide-run` (the content-keyed binary cache, its cargo target, its rustc incremental sessions); `almide clean` empties it |
| `ALMIDE_SCOPED_CLOSURE_OFF` | ablation | make BorrowInsertion treat every `let`-bound closure as a closure value, never as a non-escaping scope (#3455) — its captures are owned again, as before the scope rule |
| `ALMIDE_SELF_INLINE_OFF` | ablation | turn OFF the native legs' one-level self-recursive inlining (`almide_ir::self_inline`, #4456), so a pure scalar recursion gets the accumulator loop again: the ablation leg of the fib row in scripts/check-perf-ratio.sh |
| `ALMIDE_SELF_PEEL_OFF` | ablation | turn OFF the wasm legs' one-level inlining of an accumulator loop's own call (`almide_ir::self_peel`), so a binary recursion keeps the plain accumulator loop: the ablation leg of the peeled/unpeeled differential |
| `ALMIDE_SEMLAW_CASES=value` | harness | how many cases the semantic-laws property test draws |
| `ALMIDE_SHUFFLE_PASSES=value` | gate | run the native passes in the seeded random order the declared dependency edges permit — a pass-dependency probe: the emitted Rust must not change (#2186) |
| `ALMIDE_SIZE_ALONE=value` | harness | the one fixture a child process of the size ratchet measures alone, for its isolation check (#2309); the ratchet sets it on the processes it spawns |
| `ALMIDE_SIZE_PRESSURE=value` | harness | the allocation pressure (`plain` / `quarantine` / `ballast`) a size-ratchet child builds its one fixture under, for the determinism check (#3143); the ratchet sets it on the processes it spawns |
| `ALMIDE_SKIP_PASS=value` | ablation | skip the named optional passes (comma-separated) — a pass-dependency probe: output must not change |
| `ALMIDE_SKIP_VERSION_CHECK` | gate | skip the project's `almide` version requirement check |
| `ALMIDE_STDLIB_COVERAGE_PROBE=value` | harness | the one program (its repo-relative path) tests/stdlib_test_coverage_test.rs measures, for probing a single fixture |
| `ALMIDE_STDLIB_COVERAGE_REPORT=value` | harness | where tests/stdlib_test_coverage_test.rs writes its per-function coverage table (scripts/check-stdlib-test-coverage.sh) |
| `ALMIDE_STREAM_FUSION_OFF` | ablation | turn the stream-fusion pass off |
| `ALMIDE_SURVIVE_OVERLAY=value` | harness | RETIRED (#4129): no longer read. `almide apply` hands its overlay to a child run as `--survive-overlay` / `--survive-overlay-text` arguments, so an environment cannot make the compiler read other text than the disk file; kept registered so the regression test can set it and watch nothing change |
| `ALMIDE_SURVIVE_OVERLAY_TEXT=value` | harness | RETIRED (#4129) with `ALMIDE_SURVIVE_OVERLAY`: no longer read |
| `ALMIDE_TCO_DEBUG` | debug | print the native tail-call loop rewrite decisions |
| `ALMIDE_TEST_ABORT_PROBE` | runtime | marks a native testing.assert_aborts child (ADR-0029) so `panic` takes the C-219 abort path there; set by the parent, never by hand |
| `ALMIDE_TEST_LAX_WASM` | gate | let the default `almide test` lane (wasm first, native fallback) PASS a file whose wasm leg diverged — trapped where the native re-run passed; without it a diverged leg fails the run |
| `ALMIDE_TEST_LEDGER=value` | runtime | the completion-ledger file a native `almide test` binary appends each finished test's name to (#4255): set by the runner, never by hand |
| `ALMIDE_TEST_MODULE=value` | runtime | the prefix a test file's tests carry in the native test run's one binary (#4441), so a testing.assert_aborts child finds its entry: set by the runner, never by hand |
| `ALMIDE_TEST_SIGNALLED_CALL_URL=value` | harness | the loopback URL that turns the almide-rt-core http test's re-run of itself into the signalled-call child (#3857): it spawns a missing command while a call waits on that URL; set by the parent test, never by hand |
| `ALMIDE_TEST_VERBOSE` | tool | show the full cargo / rustc output of the `almide test` harness build |
| `ALMIDE_TEST_WASM_RUNNER=value` | tool | `wasmtime` runs the wasm leg of `almide test` on the `wasmtime` CLI (the stock `to_wasi` artifact) instead of the embedded host every `almide` binary carries (#3046) — the comparison route; unset is the embedded host |
| `ALMIDE_TIME_PHASES` | debug | print the wall-clock time of each `almide run` phase |
| `ALMIDE_TMPDBG` | debug | print the temporary-drop decisions of the v1 lowering |
| `ALMIDE_TOPLET_DEBUG` | debug | print the cross-module top-let type writes and reads of the checker |
| `ALMIDE_TRACE_PASSES` | debug | name each optimiser pass BEFORE it runs, so a pass that never returns is identifiable |
| `ALMIDE_UPDATE_ALLOC` | harness | regenerate the structural leg's allocation baseline |
| `ALMIDE_UPDATE_DECISION_SITES` | harness | rewrite each decision-site row's `keys` to what the detector finds, append every unowned site as an UNCLASSIFIED row and every unmapped CLI route as `unknown` (tests/decision_sites_test.rs); the test still fails until those are classified |
| `ALMIDE_UPDATE_DUMPS` | harness | regenerate the structural leg's section-dump goldens |
| `ALMIDE_UPDATE_GAUNTLET` | harness | regenerate the gauntlet manifest |
| `ALMIDE_UPDATE_INSPECTION` | harness | add the missing rows to the stdlib inspection ledger and reset the stale ones |
| `ALMIDE_UPDATE_INTERP_LEDGER` | harness | regenerate the interpreter abstain and bridge-fallback ledgers |
| `ALMIDE_UPDATE_NAME_SITES` | harness | remove stale rows from the name-keyed property ledger and append the new sites (each still needs its `why`) |
| `ALMIDE_UPDATE_NATIVE_OWN` | harness | regenerate the native result-ownership ledger |
| `ALMIDE_UPDATE_NATIVE_VERIFIED_FLOOR` | harness | regenerate proofs/native-verified-floor.txt, the spec/wasm_cross fixtures the verified native renderer covers (#4006, tests/native_verified_floor_test.rs) |
| `ALMIDE_UPDATE_SIZES` | harness | regenerate the structural leg's size baselines |
| `ALMIDE_UPDATE_SIZE_LADDER` | harness | regenerate the stdlib-linking size ladder ledger (#2141) |
| `ALMIDE_UPDATE_SNAPSHOTS` | tool | same as `almide test --update-snapshots` |
| `ALMIDE_UPDATE_STDLIB_COVERAGE` | harness | rewrite the stdlib test-coverage ledger's rows from the measured run |
| `ALMIDE_UPDATE_SURFACE` | harness | regenerate the exercised-surface golden |
| `ALMIDE_UPDATE_WITNESS_FLOOR` | harness | regenerate the certificate witness floor |
| `ALMIDE_VALUE_FUSE_OFF` | ablation | turn the Value fusion pass off (the directed JSON reader and the direct JSON writer) |
| `ALMIDE_VERBOSE` | debug | same as `almide -v`: surface the native wall-and-fallback notes that a quiet run hides |
| `ALMIDE_VERIFIED_DEBUG` | debug | name the wasm leg that rendered, and why the other declined (the route oracle) |
| `ALMIDE_VERSION_LINE=value` | ci | NOT read from the environment at run time: `build.rs` EMITS it as `cargo:rustc-env`, and `src/main.rs` reads it with `env!` at compile time. It is the string `almide --version` prints — `<version> (<kind>[, <sha>])` — assembled from ALMIDE_BUILD_PROVENANCE and ALMIDE_BUILD_SHA (#2384) |
| `ALMIDE_VERSION_PROBES=value` | harness | the file the fake `rustc` in tests/rustc_floor_test.rs appends one line to per `--version` / `-vV` probe, so the test can count how often one compiler process asks |
| `ALMIDE_WALL_REASON` | debug | make `almide test` say WHICH stage of the wasm leg declined a fallback file, not just `v1 wall` |
| `ALMIDE_WASM_ALLOC_COUNT` | instrument | emit the structural wasm leg's allocation counters (#2407: five i64 globals `$alloc`/`$free`/a region restore bump, exported as `__alloc_count` / `__alloc_reused` / `__alloc_bytes` / `__free_count` / `__region_reclaimed`; `main` also releases its top-let globals before returning) and make `almide run --target wasm` print `__ALMD_WASM_ALLOC allocs=N reused=N bytes=N frees=N reclaimed=N live=N heap_end=N` on stderr after the run, `live` being the heap blocks never released; off, the module is byte-identical to a build without the switch (the wasm twin of `ALMIDE_ALLOC_COUNT`; the ledgers are crates/almide-wasm/tests/golden/alloc-count-baseline.txt and live-at-exit-baseline.txt) |
| `ALMIDE_WASM_CANONICAL_ALLOC` | instrument | emit the structural wasm leg's `$alloc` without its free-list paths, so every request bumps (the stdlib inspection meter's fixed allocator, owner ruling 2026-10-15): a measured bytes-moved series then depends on the program's requests alone, not on which freed blocks the heap holds, and is an upper bound of the shipped module's copies; off, the module is byte-identical to a build without the switch (crates/almide-wasm/src/canonical_alloc.rs) |
| `ALMIDE_WASM_CHECKED_ALLOC` | instrument | emit the structural wasm leg's `$free` poisoning a freed size-class block with 0xA5 and `$alloc` checking that poison before reusing the block, trapping on a write that landed while it was free (#4009: the wasm leg's use-after-free and stray-write detector; scripts/wasm-checked-alloc.sh runs the corpus under it); off, the module is byte-identical to a build without the switch (crates/almide-wasm/src/checked_alloc.rs) |
| `ALMIDE_WASM_FREES` | ci | the frees-churn gate's switch; its compiler reader retired with the v0 emitter (#782), the gate that still sets it is #2207's |
| `ALMIDE_WASM_SKIP_STOCK_AUDIT` | route | skip the stock-WASI host-op audit on `almide build --target wasm` (the emitter-frontier probe the parity, diff-fuzz and availability gates build under); named ALMIDE_WASM_STRUCTURAL until #2934 |
| `ALMIDE_WASM_WATCHDOG_SECS=value` | harness | the wall-time seconds the IN-PROCESS test runner's epoch watchdog (`run_wasm` / `run_wasm_with` / `run_wasm_capped` in almide-wasm-run) lets a module run before it traps with `interrupt` (default 30); `almide run --target wasm` and `almide bench --target wasm` arm no watchdog on any setting, as native has none (#2615) |
| `ALMIDE_WITNESS_DUMP` | harness | print every fixture's certificate witness in the witness-floor test |
| `ALMIDE_WRITE_FUZZ_CORPUS` | harness | write the generated fuzz programs to disk |
<!-- almide switches --md: end -->

`ALMIDE_*` 以外:

| 変数 | 説明 |
|---|---|
| `CI` | `true` で `almide test --ci` と同じ(スナップショットを書かない) |

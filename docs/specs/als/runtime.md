# ALS — 実行時規範（Runtime）

> Last updated: 2026-12-07

プログラム実行の観測規範（エラー終了・文字列補間の表示形・並行コンビネータ）。
参照方法は [strings.md](strings.md) 冒頭と同じ。

## ALS-R1 effect-main のエラー終了形

`effect fn main` が Err で終わるとき、stderr に `Error: <メッセージ>` を1行
出力し **exit code 1** で終了する。Ok 終了は exit 0。パニック級の異常
（ALS-T6 の abort を含む）も同じ `Error:` 接頭辞と exit 1 に統一される。
Contracts: C-035。

> **適用範囲の補足（非規範）**: 上記を任意のプロセス障害すべての終了規約に
> 広げない。明示 `panic` は C-219、ホール等は ALS-E30、子の raw panic / trap
> の識別は ALS-T30 を参照。それぞれが固有の見出し・exit status を記録する。

## ALS-R2 補間の表示形

文字列補間 `"${v}"` の表示形は型ごとに規範化される:

- **コンテナ**（List/Map/Set/タプル/Option/Result）: Almide リテラル形
  （`[1, 2]`、`("a", 1)`、`some(3)` 等）。ネストも再帰的に同形。
- **レコード/変種**: `TypeName { field: v, … }` — フィールドは**宣言順**。
  anonymous record はフィールド名の辞書順。再帰・ジェネリック ADT は
  インスタンス化ごとに同じ規則。
- **裸の Float**: Display は整数値の `.0` を落とす（`3`）。`float.to_string`
  は保持する（`3.0`）。この2形の区別は規範である。
Contracts: C-008, C-009, C-010, C-011。

## ALS-R3 fan 並行コンビネータの決定性

**受理形**(構文要素方向: `ExprKind::Fan` / `FanBounded` / `FanRace` /
`FanRaceMap` / `FanSettle` / `FanTimeout`): リスト形 `fan.map(xs, (x) =>
…)`、ブロック形 `fan.settle { … }` / `fan.min(clock) { … }`。全形が
**effect fn 文脈必須**。`fan.map` の mapper は **Result を返す契約**
(裸の値は検査時拒否、`(x) => ok(…)` へ誘導 — any/settle の thunk は
auto-wrap、map の mapper はしない)。`fan.settle { a; b }` の返りは
**Result のタプル**(要素数 = thunk 数、ALS-DT4)。

`fan.map`・`fan.settle` の結果は**リスト順で決定的**(最初に
完了したものではなく、引数リストの先頭から評価した最初の該当)。エラーは
ALS-R1 の統一 abort 形で表面化する。

`fan.map` と `fan.settle` の観測(stdout・stderr・終了コード・返り値)は、
**全要素をリスト順に一つずつ評価した逐次評価**の観測と同一でなければならない。
実行基盤(逐次・スレッド・非同期 subtask)の選択はこの観測を変えてはならない
(C-004)。`fan.map` はある要素が Err を返した後も**残りの全要素を評価し**、
Err が複数あれば**最小 index の Err** を結果とする — ブロック形 `fan { }`
と同じ規則(C-005、C-199、`spec/wasm_cross/fan_map_err_runs_every_element.almd`)。
要素 k の trap は、要素 0..k-1 が完了して出力がリスト順に現れ、要素 k の
trap までの出力の後に abort する観測となり、k より後の要素の出力は現れない
(C-200、`spec/wasm_cross/fan_trap_waits_for_elements_below.almd`)。

旧名 `fan.race` と `fan.timeout` は 0.42.0 / 0.29.0 でいったん削除された後、
**決定的意味論を得て 0.47.0 で復活した**: race は (spend, index) 辞書式
最小の勝者則(ALS-DT3、C-205 — mapper 形 `fan.min(clock, xs, f)` を含む)、
timeout は charge site 協調チェックの壁時計期限(ALS-DT5、C-208)。
`fan.bounded(c) { … }` は決定的予算(ALS-DT2、C-204)であり、mapper 形は
持たない。旧 tombstone 裁定(C-004/C-006)はこの復活で SUPERSEDED。
現在の最小 spend の綴りは `fan.min`（dialect epoch 14）。`fan.race` は
上記の復活時点の名前であり、現在の呼び出し名ではない。
Contracts: C-004, C-005, C-006。

## ALS-R4 非有限浮動小数の定数表示

const 畳み込みで生じた非有限値（inf / -inf / NaN）は名前付き定数として
表示される（`inf`・`-inf`・`NaN`）。ビットパターンや `1e999` 形は不適合。
Contracts: C-012。

## ALS-R5 プロセス環境

`env.args` は argv[0]（プログラム名）を**除いた**引数列を返し(0.59.1 実測:
引数 2 個で長さ 2)、両ターゲットで一致する。`env.get(name)` はホストプロセスの環境変数を
観測し、存在すれば some(値)、無ければ none を両ターゲットで同一バイトで
返す（wasm は WASI environ + ランナーの環境継承）。`random.int(a, b)` は
WASI entropy 下でも常に [a, b] 範囲内。

`env.secret(name)` は `env.get(name)` と同じ値を `Secret[String]` で返す。
`env.get(name)` が some(v) のときだけ some(secret.new(v))、none のときは none
である。`secret.reveal` で取り出した値は `env.get` の値とバイト単位で同じで、
空の値も同じ。値はどの描画でも `Secret(***)` と表示し（C-425）、`==` は
取り出した文字列の定数時間比較である（C-426）。両ターゲットで一致する。
テスト: `spec/wasm_cross/env_secret.almd`。Contracts: C-438。

`env.os()` と `fs.temp_dir()` は等価性則の**唯一の適用除外**である。両者は
実行中のホストを報告するため、native は実 OS 名と実 temp ディレクトリを、
wasm レグは WASI サンドボックス（`wasi` / `/tmp`）を返す。両ターゲットで
一致させることこそが欠陥であり、「今どのプラットフォームか」を問う
プログラムには真を返さねばならない。除外は無制限ではなく、両レグで同一の
決定的不変量（os は閉じた集合 {macos, linux, windows, wasi} の要素、
temp_dir は非空かつ posix ホストでは絶対パス）が証明対象となる。除外は現在
2 関数(env.os・fs.temp_dir — C-189)。第三の関数を
除外に加えるには C-189 の statement とその fixture の改訂を要する。

`process.output` と `process.start` の起動失敗は、
操作名とコマンド名を含む err とする。接頭辞は
`process.output(<quoted cmd>): `（`process.start` も同じ形）とし、
作業ディレクトリ `dir` を指定したときは
`process.output(<quoted dir>, <quoted cmd>): ` とする。
続けてホストのエラー説明を付ける。コマンド名は二重引用符で囲み、内部の
引用符・バックスラッシュ・制御文字をエスケープする。引数列は含めない。
存在しない実行ファイルは起動失敗であり、タイムアウトと報告してはならない。
期限が発火した場合の err は従来どおり `exec timed out after <ms>ms` とする。
テスト: `spec/stdlib/process_timeout_test.almd`

wasm ターゲットでは、埋め込みホスト（`almide run --target wasm` と `almide test`
の wasm レグ）が子プロセス族（`process.exec`・`output`・`run`・`kill`・`pid`）と、
`process.start` の子とその `poll`・`wait`・`stop`・`read_new_stdout`・
`read_new_stderr`・`child_pid` を native と同じ観測で提供する。捕捉した stdout と
stderr、各逐次読み取りが返す文字列、終了コード（シグナルで終わった子は -1）、
期限の err、その他の err の文字列は同一バイトである。pid は
ホストの値であり、レグ間で比べない。単体の成果物（`almide build --target wasm`）
は、プログラムが子プロセス操作を含むときに限り、非公開インターフェース
`almide:process/spawn` の `call` をインポートする。含まないプログラムの成果物は
このインポートを持たない。このインポートを定義しないランタイムは、`_start` を
実行する前の読み込み時にモジュールを拒否する。したがって子プロセス呼び出しが
実行時に誤った答えを返すことはない。そのようなプログラムのコンポーネント
（`--component`）としてのビルドは E081 で拒否する。
テスト: `spec/embedded_cross/process_spawn_family.almd`、
`spec/embedded_cross/process_start_family.almd`

`http.start(http.new_request(method, url, body, headers), limits)` は、
要求を始めてすぐに呼び出しハンドル（`HttpCall`）を返す。上限は呼び出しごとに `limits = { total_ms,
idle_ms }`（ミリ秒、0 は上限なし）で渡す。`total_ms` は `start` から測る壁時計で、
接続・最初の 1 バイトまでの待ち・本文をすべて含む。`idle_ms` はバイトが届く間隔の
上限で、最初の 1 バイトまでの待ちも含む。発火した上限は、自分の名前を示す err
`request timeout: total_ms <n> exceeded` または
`request timeout: idle_ms <n> exceeded` で呼び出しを終わらせる。
`ALMIDE_HTTP_TIMEOUT_SECS` は上限を取らない呼び出しの既定値であり、上限を持つ
呼び出しには効かない。`poll` と `read_new` は待たない。`wait` は呼び出しが終わる
まで待つ。`cancel` と、ハンドルの最後の写しが捨てられることは、走っている呼び出しを
err `request cancelled` で終わらせて接続を閉じる。以後 `read_new` は空文字列を
返し、サーバーは接続が閉じたことを観測する。上限が発火するかどうかはホストの性質で
ある（C-214 と同じ規律）。固定するのは、発火したときの err の形である。wasm
ターゲットでは、埋め込みホスト（`almide run --target wasm`）が `start`・`poll`・
`read_new`・`wait`・`cancel` を native と同じ
観測で提供する。err の文字列、`cancel` で接続が閉じること、ハンドルの最後の写しを
捨てると呼び出しが取り消されることも同じである。単体の成果物
（`almide build --target wasm`）はこの族を持てず、`almide check --target wasm` は
E081 で拒否する。OpenAI と Anthropic のストリーミングクライアントは
dialect epoch 14 でパッケージ almide/llm に移った（C-270）。
テスト: `spec/stdlib/http_call_test.almd`、`spec/embedded_cross/http_call_handle_errs.almd`

`http.serve(port, handler)` は埋め込み wasm レーン（`almide run --target wasm`）でも
native と同じ答えを返す。埋め込みレーンでは、1 回の実行のすべての要求を 1 つの
インスタンスが、受理順に 1 件ずつ処理し、ホストは解析済みの要求を 1 件ずつゲストに
渡す。native では、ハンドラは最大 `max_in_flight` 件の要求について同時に走り、
ワーカーのスレッドごとにアプリのインスタンスを 1 つ持つ（下の「同時に処理する要求と
出力」、C-474）。1 件の要求への答えはどちらでも同じで、同時に処理中の要求が
答えられる順序と時間は規定しない。main は 1 回だけ走り、どちらのレーンでも
`http.serve` を呼ぶ。ホストは `0.0.0.0:<port>` に bind する。
`serve` の前の main の効果は 1 回だけ起こる。`serve` に渡すアプリはインスタンスに
閉じている（main の局所変数を読まない。almide/almide#2698）。したがって main が
`serve` の前に計算した値については何も規定せず、アプリを評価するインスタンスの数は
観測できない。要求の読み取りは両レグで同じコードが行う。
要求行のメソッドとターゲット、最初のコロンで分けて前後の空白を除いたヘッダ行
（到着順）、Content-Length の本文（UTF-8、不正バイトは置換文字）を読む。
どの要求にも両レグは同じ status コード・ヘッダ集合・本文で答える。ヘッダ集合は
応答のヘッダフィールドを (名前, 値) の組として見たもので、名前は ASCII の大小を
区別せずに比べる。名前の異なるフィールドの順序は問わず、同じ名前のフィールドは
互いの相対順序を保つ（RFC 9110 §5.3）。ホストが管理するフィールド `date`・
`connection`・`keep-alive`・`transfer-encoding`・`content-length` は除く（これは
フレーミングであり、本文はフレーミングを外して比べる）。理由句は規範に含まない。
HTTP/2 と HTTP/3 は理由句を持たず（RFC 9113 §8.3.2、RFC 9114 §4.3.2）、ホストの
HTTP ライブラリは自分の理由句を書く（native コアは `418 OK`、hyper は
`418 I'm a teapot`。almide/almide#2659 の試作で測定）。`method`・`path`・
`body`・`header`（最初の一致、ASCII 大小無視）・`query_params`（最初の
`?` 以降を `&` で分け、各組を最初の `=` で分け、`=` の無い組は捨て、`+` と `%XX`
を復号し、後のキーが勝つ）は同じ値を返す。ハンドラの `err(m)` は本文
`Internal error: <m>`、`Content-Type: text/plain` の `500` になる。export ホスト
（C-375 の成果物を走らせる `wasmtime serve`）では、ハンドラの trap や中断には
ホスト自身の `500` が答え、そのインスタンスは捨てられる。ソケットホスト（native と
埋め込みレーン）では、bind の失敗は、呼び出しがどの位置にあっても実行を中断し、stderr に
`Error: bind failed: <os message>` を書いて終了コード 1 で終わる。`http.serve` は
err を返さない型なので、呼び出し側の `!` は何もしない（この規範以前、native
ランタイムが返す err が現れるのは呼び出しが関数の末尾にあるときだけで、それ以外の
位置ではプログラムはサーバー無しで先へ進んでいた）。ソケットホストでは、サーバーが
走る間もレーンは native のストリーム規則を保つ。stderr はバッファしないので、実行が stderr に書く行はどれも
両レグでストリームに届き、2 つの記録は同じ行を持つ（要求をまたぐ行の順序は規範に
含まない。`wasmtime serve` の行頭 `stdout [req_id] :: ` のようなホストのログ装飾は
記録に含まない）。stdout は端末なら書き込みごとに、それ以外は行を終える書き込みごとに flush する（C-162）。
ソケットホストでは、シグナルはサーバーの出力を失わせずに止める（almide/almide#2692）。`http.serve` が
動いている間に最初の SIGTERM か SIGINT（Windows では Ctrl-C か Ctrl-Break）が届くと、
ホストは受理をやめ（まだ受理していない接続は答えずに閉じる）、処理中の要求をすべて
最後まで処理して答え、stdout を flush し、`http.serve` から戻る。したがって後続の
文が走り、終了コードは main のものになる。二つ目のシグナル（この後始末の間でも、
`serve` が戻った後でもよい）、または要求タイムアウト（`http.serve` は 30 秒、
`http.serve_with_limits` は `request_timeout_ms`）を過ぎても後始末が待っている
ことは、stdout を flush して終了コード 1 で終わらせ、処理中の要求には答えない。
stdout はプロセス全体で 1 つのバッファなので、どのワーカーが書いた行もこの flush で
ストリームに出る。
ここで述べた serve の停止は 128+シグナル番号では終わらない。
一般の `process.exit` の範囲と preview-1 の制限は ALS-R9 / C-350 を参照。
対象外: HTTP のフレーミングと接続の再利用（ホストが決める）。その他のシグナル。
標準の成果物（`almide build --target wasm`）は待ち受けソケットを持たない。
serve 形のプログラムは `wasi:http/handler@0.3.0` を export するコンポーネントになり、
その形は次の段落（C-375）が記述する。それ以外の `http.serve` に届くプログラムは、
標準の成果物では check 時にもビルド時にも拒否される（E081。どちらも
almide/almide#2659）。
テスト: `spec/serve_cross/http_serve_replay.almd`（終了しないサーバー fixture で、
汎用ランナーは実行しない。実装側のドライバが両レグで起動し、同じ要求列を再生して
各応答の status コード・ヘッダ集合・フレーミングを外した本文と、行の多重集合としての
stderr の記録を比べ、使用中のポートで起動して中断を比べる）、
`spec/serve_cross/http_serve_shutdown.almd`（同じドライバが stdout をファイルに
向けて両レグで起動する終了しないサーバー fixture。ハンドラが眠っている要求の最中に
SIGTERM を 1 回送ると、その要求に答え、`http.serve` の後に main が書く行まで
すべての行をファイルに残し、終了コード 0 で終わる。止まった要求の最中に SIGTERM を
2 回送ると、停止前に書いたすべての行を残して終了コード 1 で終わる）

**同時に処理する要求と出力**（C-474、almide/almide#2665）。native では、
`http.serve` と `http.serve_with_limits` はハンドラを最大 `max_in_flight` 件
（`http.serve` は 64 件）の要求について同時に走らせる。ワーカーのスレッドは
それぞれ、`serve` に渡した式を自分で 1 回評価して、アプリのインスタンスを持つ。
そのため、眠っているハンドラや計算中のハンドラは、そのあいだに届いた要求を
待たせない。`/slow` で 2 秒眠るサーバーに `/slow` を送り、0.3 秒後に `/fast` を
送ると、`/fast` の答えが先に返る。埋め込みレーンではハンドラは 1 件ずつ走るので、
後から来た要求は前の要求を待つ。答えは同じで、違うのは時間だけである。

アプリはインスタンスに閉じていて `var` に届かない（E095、E008）ので、インスタンスが
いくつあるかは観測できない。要求どうしが共有できるのは `kv` の置き場に置いた値で、
その `update`・`incr`・`take` は不可分である（ALS-R10）。同時に処理中の 64 件の
要求がそれぞれ `kv.incr(s, k, 1)` を呼ぶと、どちらのレーンでも値は 64 になる。

出力には次の規則がある。

- `print`・`println`・`eprint`・`eprintln` の 1 回の呼び出しが書くバイト列は、
  途切れずにストリームへ届く。ほかの要求の出力が 1 行の途中に割り込むことはない。
- 1 件の要求が書く行は、プログラムの順序を保つ。
- 同時に処理中の別々の要求が書く行どうしの順序は規定しない。
- stdout はプロセス全体で 1 つのバッファである。どのワーカーが書いた行も、
  `http.serve` が戻るまでに、また実行が終わるまでに（強制停止を含む）ストリームへ出る。

ハンドラの中の `random.*` は、ワーカーごとに違う種から始まる。2 つのワーカーが
同じ乱数列を引くことはない（乱数は再現性を約束しない）。

対象外: どのワーカーがどの要求を処理するか、同時に処理中の要求が答えられる順序、
上の `/slow` と `/fast` の例より細かい時間、export ホスト（並行度はホストの設定。
C-375）。
テスト: `spec/serve_cross/http_serve_concurrent.almd`（終了しないサーバー fixture
で、汎用ランナーは実行しない。実装側のドライバ `tests/http_serve_concurrent_test.rs`
が native と埋め込みレーンで起動し、要求を同時に送る。native で `/slow` の最中に
送った `/fast` が先に返ること、同時の 64 件の `/hit` のあとカウンタが 64 であること、
同時の `/log/<tag>` が書いた行がどれも途中で切れず、tag ごとに順序を保つこと、
同時の 2 件の `/rand` が違う数を返すことを確かめる）

**上限と待ち受けアドレス**（C-475、almide/almide#2829）。
`http.serve_with_limits(port, app, limits)` は、`ServeLimits` の値のもとで
`http.serve(port, app)` と同じように serve する。

```almide
import http

effect fn handle(req: HttpRequest) -> HttpResponse = http.response(200, "ok")

effect fn main() -> Unit = {
  let limits = { ...http.serve_limits(), host: "127.0.0.1", max_body_bytes: 65536 }
  http.serve_with_limits(8080, (req) => handle(req)!, limits)!
}
```

| 項目 | 意味 | `http.serve_limits()` の値 |
|---|---|---|
| `max_in_flight` | 受理してまだ閉じていない接続の上限。native では同時に走るハンドラの上限でもある。それを超える接続は待ち受けソケットのバックログで待つ | 64 |
| `request_timeout_ms` | 受理から数える。そのあいだに読み終わらない要求は `503`。ハンドラがそれより遅く答えると、その答えは `503` に置き換わる | 30000 |
| `max_body_bytes` | 本文がこれより長い要求（`Content-Length` の宣言でも chunked でも）は `413`。ハンドラは呼ばれない | 1048576 |
| `host` | 待ち受けるアドレス。IPv4 か IPv6 のアドレスをそのまま書く | `"0.0.0.0"` |

- `http.serve(port, app)` は `http.serve_with_limits(port, app, http.serve_limits())`
  と同じである。待ち受けは `0.0.0.0:<port>` のままである。
- `host` が `"127.0.0.1"` なら、同じ機械からしか届かない。名前の解決はしない。
  アドレスでない `host` は bind の失敗と同じ扱いで、何も serve する前に、stderr に
  `Error: bind failed: the host is not an IP address: <引用した host>` を書いて
  終了コード 1 で終わる。
- `max_in_flight` と `request_timeout_ms` は 1 未満なら 1、`max_body_bytes` は
  負なら 0 として扱う。
- 要求の頭部の締め切りは、10 秒と `request_timeout_ms` の短いほうである（C-389）。
  停止のシグナルのあとの後始末も `request_timeout_ms` まで待つ。
- `serve` に渡すアプリは `http.serve` と同じくインスタンスに閉じている（E095、
  E008）。`limits` は main が 1 回計算するふつうの値である。
- native と埋め込みレーンは同じ答えを返す。埋め込みレーンではハンドラは 1 件ずつ
  走る。

**接続を次の要求まで残す**（C-475、almide/almide#5139）。
`http.serve_keep_alive(port, app, limits, keep_alive_ms)` は
`http.serve_with_limits(port, app, limits)` と同じように serve し、答えを書いたあと、
その接続で次の要求を `keep_alive_ms` ミリ秒まで待つ。`http.serve` と
`http.serve_with_limits` は接続を残さない。どの答えにも `Connection: close` を付けて
閉じる。`keep_alive_ms` が 1 未満のときも同じである。

- 接続を残す答えは `Connection` を持たない。閉じる答えは `Connection: close` を持つ。
- 次のときは、答えたあとに閉じる。要求が `Connection: close` を持つとき。HTTP/1.0 の
  要求のとき（`Connection` の値によらない）。サーバー自身が要求を断ったとき、または
  `503` で答えたとき。次の要求の先頭が、この要求と一緒に読まれていたとき（その要求は
  実行も応答もされない）。停止中のとき。`max_in_flight` の空きがないとき。
- ハンドラの `err`、ハンドラの中断、断られた応答（`500`）では接続を残す。
- 1 本の接続の要求は 1 件ずつ走り、来た順に答える。答えている最中に届いた要求には、
  その次に答える。
- 最初の要求の時間は受理から、2 件目からは最初の 1 バイトから数える。
- 残した接続も `max_in_flight` の 1 つを使う。最後の 1 つは残さない。新しい接続が
  最後の 1 つを取ると、いちばん長く待っている接続を閉じる。`max_in_flight` が 1 なら
  どの接続も残らない。
- `keep_alive_ms` のあいだ何も届かなければ、何も送らずに閉じる。停止のシグナルは、
  待っている接続をすぐに閉じる。
- 閉じる瞬間に届いた要求は応答されない。そのハンドラは走っていない。

対象外: `503` が出る正確な瞬間（スケジューラのゆとりの範囲）、
`http.serve_with_limits` か `http.serve_keep_alive` を呼ぶプログラムの標準 wasm
ビルド、export ホスト（アドレス・受理・タイムアウト・接続の再利用はホストの設定）。
テスト: `spec/serve_cross/http_serve_with_limits.almd`（終了しないサーバー fixture
で、汎用ランナーは実行しない。実装側のドライバ
`tests/http_serve_with_limits_test.rs` が上限を引数で渡して native と埋め込み
レーンで起動する。`max_body_bytes` が 16 のとき 17 バイトの本文が `413` で
ハンドラの行が出ないこと、`request_timeout_ms` が 500 のとき 1.5 秒眠る `/nap` が
`503` になること、`host` が `127.0.0.1` のとき loopback 以外のアドレスからは
届かないこと、アドレスでない `host` が bind の失敗として終わることを確かめる）、
`spec/serve_cross/http_serve_keep_alive.almd`（同じドライバが両方のレーンで起動し、
1 本の接続で送った 6 件の要求への答えがレーン間で一致すること、`keep_alive_ms` が 0 の
とき接続が閉じること、停止のシグナルで待機中の接続が閉じ、処理中の要求が答えられることを
確かめる）

serve の形のプログラム（`main` の本体がちょうど 1 つの `http.serve(port, app)`
呼び出しで、その前には `port` だけが読む `let` しか置かない）を
`almide build --target wasm` で作ると、`wasi:http/handler@0.3.0` を export する
コンポーネントになり、`wasmtime serve` はフラグ無しでそれを読み込んで serve する。
コンポーネントが import するのはサービス world のインターフェースだけで、
`wasi:filesystem` は含まない。`main` は走らず、`port` も評価しない（アドレスは
ホストが決める）。アプリとトップレベルの `let` はインスタンスごとに評価する。
1 つのインスタンスで同時に走るハンドラは 1 つである（バックプレッシャー）。ホストは
並行する要求をインスタンスを増やして処理する。ゲストは native の上限を適用する。
上限（1 MiB）を超える要求本文には `413`、上限（8 KiB）を超える要求行には `414` で
答え、ハンドラは呼ばない。ハンドラの trap や中断にはホストの `500` が答え、ホストは
そのインスタンスを捨てる。それ以外の受理した要求には、native と同じ status コード・
ヘッダ集合・フレーミングを外した本文で答える。比べ方は C-367 の HTTP 意味論の比較で
あり、理由句・`date`・フレーミングはホストのもので、バイトでは比べない。
対象外: ホストのアドレス、受理、並行度、インスタンスの再利用、タイムアウト、停止、
ログ装飾（どれもホストの設定）。
テスト: `spec/serve_cross/http_serve_export.almd`（終了しないサーバー fixture で、
汎用ランナーは実行しない。実装側のドライバが標準 wasm 向けに作って `wasmtime serve`
で serve し、native でも走らせ、同じ要求列を再生して各応答の status コード・ヘッダ
集合・フレーミングを外した本文を比べ、成果物に上限超えの本文と長すぎる要求行を送り、
最後に `/trap` を要求する）

Contracts: C-096, C-112, C-118, C-133, C-189, C-214, C-366, C-367, C-375。

## ALS-R6 ファイルシステムのパス解決

wasm の fs ランタイムは起動時に WASI preopen ディレクトリ表を構築し、
絶対パスを最長一致 preopen + 相対残りに解決する（`./` 正規化込み）。
同一パスへの書き込み→読み戻しは native std::fs と同じホストファイルに
到達する（CWD 非依存）。open エラー文言は ALS-T6 系の native 文言規範
に従う。

`fs.list_dir(path)` はディレクトリの**全**エントリを返す。エントリ数に
上限はなく、ホストのバッファ境界（wasm の `fd_readdir` は resumable API で
あり、1 パスで返るのは呼び出し側バッファに収まる分だけ）は観測に現れない。
`.` と `..` は両ターゲットで除外され、順序は**バイト辞書順**に正規化される
（native は `names.sort()`、wasm は同じバイト比較の挿入ソート）。ファイル
システムの readdir 順は観測できない。読み取り失敗は短いリストではなく err。
テスト: `spec/wasm_cross/fs_list_dir_multipass.almd`
Contracts: C-042, C-272。

## ALS-R7 ストリーミング行走査の可謬コールバック

ADR-0006 の 1 ビット可謬性多相は fs のストリーミング行走査にも適用される。
`fs.fold_lines` / `fs.for_each_line` のコールバック本体が `!` を使うとき、
検査器は呼び先を内部キャリア `fs.__fallible_fold_lines` /
`fs.__fallible_for_each_line` に書き換え、呼び出し全体が可謬になる
（`list.map` → `list.__fallible_map` と同型）。キャリアは綴りではない —
ソースが直接名指しすると E043。

規範となる観測量は **コールバック呼び出し列** である。最初の err を返した
行までコールバックが呼ばれ、それ以降の行では**一度も呼ばれない**
(first-err 打ち切り)。err メッセージはコールバックのものがそのまま
呼び出し側の err チャネルに乗る。この 2 つは native ⇄ wasm でバイト同一。

native レッグは加えて**読み取り自体**を失敗行で止める
(`almide_rt_fs_fold_lines_effect` が BufReader ループから return する)。
wasm 自己ホストは C-220 と同じくファイル全体を先に読むため、
「リーダがどこで止まったか」は wasm の観測量ではない — RSS と同じく
native 限定の性質であり、観測可能な約束には含まれない。

区画走査 (`fold_lines_range` / `fold_lines_chunked`) には可謬形が**ない**。
分割走査の「最初の err」はスレッド実行順の観測量になるため、
定義できる打ち切り点が存在しない — 意図的省略として
`tests/fs_streaming_family_gate_test.rs` の行列が固定する。

テスト: `spec/wasm_cross/fs_fallible_stream_callback.almd`（両レッグ）,
`spec/stdlib/fs_streaming_test.almd`（for_each_line セル — native 限定）,
`tests/fs_streaming_family_gate_test.rs`（行列ゲート）。

Contracts: C-274。

## ALS-R8 HTTP レスポンスヘッダの規範

`http` のレスポンス構築族（`response` / `json` / `redirect` / `with_headers` /
`set_status` / `body` / `set_header` / `header`）は**ネットワークに触れない純
データ操作**で、両ターゲットで走る。ヘッダ名の規範は3つ:

- **フィールド名は大小文字を区別しない**（RFC 9110 §5.1）。畳み込みは
  **ASCII のみ**（フィールド名は `token` であり、v0 の
  `eq_ignore_ascii_case` と一致させる — Unicode の `string.to_lower` を
  使ってはならない）。`header` は最初の一致を返し、無ければ none。
- **1つのフィールド名につきエントリは高々1つ。** 書き込み（`set_header`・
  `with_headers`）は大小文字を無視して既存エントリの**値をその場で上書き**
  し（名前の綴りは最初に格納されたものを保つ・位置も動かない）、無ければ
  末尾に追加する。ゆえに `header(set_header(r, k, v), k') == some(v)`
  は `k` と `k'` が ASCII 大小文字違いなら常に成り立つ。
- **`with_headers` は渡されたリストを上記の上書き規則で構成する**（C-275）。
  重複名が無い場合はリスト順を保ち、重複名は最初の位置・綴りに最後の値を置く。

  `Content-Type` を勝手に**播かない**。既定の Content-Type は、名前を与える
  手段が他にない `response`（`text/plain`）と `json`
  （`application/json`）だけが持つ。`redirect` は `Location` のみを持つ。

テスト: `spec/wasm_cross/http_response_headers.almd`,
`spec/stdlib/http_response_test.almd`。

ハンドラは `HttpRequest` を受けて `HttpResponse` を返す関数
（`HttpHandler = effect (HttpRequest) -> HttpResponse`）であり、ルーターと
ミドルウェアを掛けたアプリもまたハンドラである。`http.new_request(method,
target, body, headers)`（`headers` は `List[(String, String)]`）はソケットなしで
リクエストを作り、読み取り族
（`method` / `path` / `body` / `header` / `query_params` /
`param`）はそれに対して両ターゲットで同じ値を返す。`path` は target を
クエリ文字列ごと返す。ルーティングは両ターゲットで同じ結果になる:

- ルートは `"METHOD /path"`（メソッド省略は全メソッド）で、`{name}` は 1
  セグメントを束縛し、最後の `{name...}` は残りのパス（空でもよい）を束縛する。
  束縛値はパーセントデコードされ、`+` は `+` のまま残る。照合はクエリ文字列を
  除いたパスで行い、空のセグメントは数えない。
- 一致したルートのうち**最も具体的なもの**が応答し、登録順は結果に影響しない。
  ルート A が一致するパスをすべて B も一致するとき A は B 以上に具体的であり、
  メソッドを持つルートは同じパスのメソッドなしルートより具体的である。
- `http.router(routes)` は、あるリクエストに共に一致しどちらも他方より具体的で
  ないルートの組（同じパターンの二度書きを含む）、最後でない `{name...}`、二度
  束縛される名前、大文字英字でないメソッド、`/` で始まらないパスを持つ表を、
  問題をすべて名指す `err` で拒否する。拒否された表は応答しない。
- どのルートもパスに一致しなければ `404 Not Found`、パスに一致するルートが別の
  メソッドにしかなければ `405 Method Not Allowed` と `Allow` ヘッダ（メソッドを
  整列し `, ` で連結、GET があれば HEAD を含む）を返す。HEAD は GET のルートに
  落ち、本文を空にして返す。target が `/` で始まらない、またはパス中の `%` の
  後に 16 進 2 桁が続かないリクエストは `400 Bad Request` である。
- `http.mount(prefix, sub)` は prefix 以降のパスとクエリを `sub` に渡し、prefix
  が束縛した名前は `sub` からも読める。`http.wrap(h, [a, b])` は `a(b(h))` で
  あり、リストの先頭が最も外側になる。
- `http.decode_json[T](req)` は本文を JSON として読み、`T.decode_strict` で
  入力の型 `T`（`: Decode` だけの record か variant。C-435）に変換する。失敗の
  `err` は理由を本文に持つ `400 Bad Request` のレスポンスである。どの深さでも
  `T` の外のキー（入れ子の入力の record や variant の payload の中のキーも
  含む）は `400 Bad Request: unknown key '<k>'` に、その record の経路
  （`, at address`）を付けたものである。`T` が `Encode` でもある型（`Codec`）
  と、`Codec` の record をフィールドか variant の payload に持つ型は検査時に
  E110 である（C-436）。ハンドラの `err` は `err`
  のまま呼び出し側に返る。

テスト: `spec/stdlib/http_router_test.almd`。
Contracts: C-275, C-368, C-436。

## ALS-R9 プロセス終了コードの値域

`process.exit(code)` が受理する code は、POSIX の終了ステータスである
**0..=255** である。この範囲の値は native と埋め込みホスト
（`almide run --target wasm`）で**その値のまま**終了する。
子プロセスの 126・127・128+n をそのまま返すラッパーが書けることが、この値域の
目的である（#2780）。Rust の `std::process::exit`、Go の `os.Exit`、Python の
`sys.exit`、Node の `process.exit` も同じ値を通す。

計算された引数が 0..=255 の外なら、定義済みの領域エラーになる。stderr に
`Error: exit code must be in 0..=255` を1行出力して **exit 1** で終了する
（全ターゲットで同一バイト）。上に挙げた言語は下位 8 bit を OS に任せるため、
`exit(256)` は成功（0）を、`exit(-1)` は 255 を報告する。呼び出し元はこの
切り詰めを検出できないので、Almide はここだけそれらの言語と違う扱いにする。

| 層 | 運べる値 | 範囲外に何が起きるか |
|---|---|---|
| POSIX `exit(status)` | 下位 8 bit のみ | 親プロセスは `256` を `0` として観測する（黙った切り詰め） |
| WASI preview-1 `proc_exit`（stock ランタイム） | `[0, 126)` | ホスト trap。wasmtime 47 は `exit with invalid exit status outside of [0..126)` を出して exit 1 になり、exit 要求としての情報は残らない |
| component model `wasi:cli/exit#exit-with-code(u8)` | 0..255 | trap しない |

**WASI preview-1 のビルドは 126..=255 を届けられない。** `almide build --target
wasm` が出力する preview-1 の成果物を stock ランタイムで動かすと、その値の
`proc_exit` は trap になる（#2303）。そのためこのビルドは、その帯の値を自分で
拒否する。stderr に `Error: a WASI preview-1 build cannot exit with a code in
126..=255` を1行出力して **exit 1** で終了する。これは preview-1 の降下が持つ
診断付きの壁であり（wasm 上の `env.cwd` と同じ種類）、黙った 1 でも、原因の
分からないホスト trap でもない。0..=125 はどのレッグでもその値で終了する。

この壁は wasm の性質ではなく preview-1 の降下の性質である。終了コードとして
1 バイト全体を運べる成果物（component model の `exit-with-code(u8)`）が既定に
なれば、壁は外せる。外すことは後方互換な拡大である。

直接呼び出す `process.exit` の引数が範囲外の整数リテラルなら、checker は
引数を指す **E084** で拒否する。括弧・単項マイナス・各基数のリテラルを含み、
モジュールの別名・選択的 import・パイプ経由でも同じ規則を適用する。
`-0` は 0、二重の単項マイナスは正の値として判定する。

```almide check-fail=E084
import process
effect fn main() -> Unit = process.exit(256)
```

変数や算術式などの計算された引数は、このリテラル診断では拒否しない。
関数値を格納した変数への呼び出しも、この診断では追跡しない。
実行時の範囲チェックは引き続き適用される。
同名のユーザ関数やローカル関数値は標準ライブラリの `process.exit` ではなく、
この診断の対象外である。

テスト: `spec/wasm_cross/exit_code_out_of_range.almd`,
`spec/wasm_cross/exit_code_upper_bound.almd`,
`spec/wasm_cross/exit_code_passthrough.almd`,
`spec/embedded_cross/exit_status_passthrough.almd`,
`tests/diagnostics/e084-exit-code-domain/broken.almd`,
`tests/diagnostics/e084-exit-code-domain/fixed.almd`,
`tests/exit_literal_check_test.rs`。
Contracts: C-350, C-351。

## ALS-R10 キー・バリューの置き場（kv）

`kv` は、1 件の要求より長く残る状態を置く場所である（ADR-0020 §4）。置き場は
名前の付いた、String のキーから String の値への対応で、プロセス（埋め込み
ホストでは 1 回の実行）が終わるまで残る。`import kv` が要る。

```almide
import kv

let counts = kv.store("counts")

effect fn main() -> Unit = {
  println("${kv.incr(counts, "hits", 1)!}")
}
```

`kv.store(name)` は置き場の handle を返す。副作用が無いので最上位の `let` に
置ける。同じパッケージの中で同じ名前を渡した handle は同じ置き場を指す。名前が
違えば別の置き場で、同じ置き場の違うキーは互いに影響しない。

読み書きの関数はどれも `effect fn` で、native・埋め込みホスト
（`almide run --target wasm`）・参照評価器で同じ値を返す。

| 関数 | 返す値 |
|---|---|
| `kv.get(s, key)` | キーの値を `some(v)` で返す。値の無いキーは `none`。空文字列は値であり、`some("")` になる |
| `kv.set(s, key, value)` | 値を置く。すでに値があれば置き換える |
| `kv.delete(s, key)` | キーを消す。値の無いキーには何もしない |
| `kv.take(s, key)` | キーを消し、消す前の値を `get` と同じ形で返す |
| `kv.update(s, key, f)` | いまの値（無ければ `none`）に `f` を 1 回だけ適用する。`f` が `some(v)` を返せば `v` を置き、`none` を返せばキーを消す。返すのは `f` の結果 |
| `kv.incr(s, key, delta)` | キーの値を Int として読み、`delta` を足した数を 10 進で置いて、その数を返す。値の無いキーは 0 として扱う |

空文字列はキーとしても使える。

`kv.incr` は、置いてある値が Int として読めないとき
`kv.incr: the stored value is not an Int` の err、足した結果が Int に収まらない
とき `kv.incr: the sum does not fit in an Int` の err を返す。どちらの場合も値は
そのまま残る。Int として読めるかどうかは `int.parse` と同じである。

`update`・`incr`・`take` は 1 つのキーについて不可分である。あるキーへの
`update` が値を読んでから書くまでのあいだ、同じキーへのほかの書き込みは待つ。
同じキーに `kv.incr(s, key, 1)` を N 回、同時に呼んでも、最後の値は N になる。
`get` は待たずに、その時点で置いてある値を返す。`f` は副作用の無い関数で
ある（`kv.update` の引数は `effect` でない関数の型を持つ）。

`test` ブロックは、どの置き場も空の状態で始まる。あるブロックの書き込みは
ほかのブロックから見えない。

`almide build --target wasm` が作る stock の成果物では、置き場を読み書きする
関数（上の 6 つと ALS-R14 の 5 つ）を使えない。その呼び出しに届くプログラムは
`almide check --target wasm` と `almide build --target wasm` が **E081** で
断る。メッセージは関数の名前を挙げ（`kv.incr` なら
`` `kv.incr` is not available on --target wasm ``）、理由として
ADR-0020 §4.4 を示す。成果物は作らない。

要求をまたいで値を保ち、同時の書き込みを不可分に扱う置き場を持つ stock の
ホストがまだ無い。要求のたびに 0 へ戻るカウンタや、更新を失う成果物を黙って
作らないための拒否である。同じプログラムは native と
`almide run --target wasm` で動く。

テスト: `spec/embedded_cross/kv_store.almd`, `spec/stdlib/kv_test.almd`,
`tests/diagnostics/e081-kv-stock-wasm/broken.almd`,
`tests/diagnostics/e081-kv-stock-wasm/fixed.almd`。
Contracts: C-467, C-472, C-473。

## ALS-R11 置き場の上限と期限

置き場への書き込みは、通ってきた handle が持つ上限を必ず受ける。上限は
`KvLimits` の 6 つの Int である。

| 項目 | 意味 | `kv.limits()` の値 |
|---|---|---|
| `max_keys` | 置き場が持てるキーの数 | 65536 |
| `max_key_bytes` | 1 つのキーの長さ（UTF-8 のバイト数） | 1024 |
| `max_value_bytes` | 1 つの値の長さ（UTF-8 のバイト数） | 1048576 |
| `max_bytes` | すべてのキーと値のバイト数の合計 | 67108864 |
| `ttl_ms` | 書き込んでから値が残る時間（ミリ秒）。0 は消すまで残る | 0 |
| `max_update_ms` | 1 回の更新がキーを持っていられる時間（ミリ秒） | 30000 |

`kv.store(name)` の handle は `kv.limits()` の上限を持つ。
`kv.store_with_limits(name, limits)` は渡した上限を持つ handle を返す。

```almide
import kv

let sessions = kv.store_with_limits("sessions", { ...kv.limits(), ttl_ms: 1800000 })
```

上限を超える書き込みは err を返し、**何も変えない**。キーは書き込みの前の値
（値が無かったなら無いまま）を保つ。err の文面は次の 4 つに固定で、置き場の
名前・キー・値を含まない。判定はこの順に行う。

| 条件 | err の文面 |
|---|---|
| キーが `max_key_bytes` より長い | `kv: the key is longer than the store's max_key_bytes` |
| 値が `max_value_bytes` より長い | `kv: the value is longer than the store's max_value_bytes` |
| 書いたあとのキーの数が `max_keys` を超える | `kv: the store is full (max_keys)` |
| 書いたあとのバイト数の合計が `max_bytes` を超える | `kv: the store is full (max_bytes)` |

- すでに値のあるキーの置き換えは、キーの数を増やさない。バイト数は置き換えた
  あとの値で数える。
- `set`・`update`・`incr` は同じ上限を受ける。`update` と `incr` が上限で
  断られたとき、キーの値は呼び出しの前のままである。
- `update`・`incr`・`take` は、キーが `max_key_bytes` より長いとき、値を読む
  前に 1 行目の err を返す（`update` の `f` は呼ばれない）。
- `get` と `delete` は上限を受けない。どの書き込みも通らない長さのキーには、
  値の無いキーと同じ答え（`none`、何もしない）を返す。
- 値の無いキーへの `update`・`incr`・`take` は、終わるまでそのキーを持つ。
  置き場がこの形で持てるキーは `max_keys` 個までである。その数だけ持たれていて、
  どれも `max_update_ms` を過ぎていないとき、もう 1 つは値を読む前に 3 行目の
  err を返す。`max_update_ms` を過ぎたものは、場所を空けるために捨てる。
  終わらない `update` が、上限の数えないものを置き場に残すことはない。
- 負の上限は 0 として扱う。何も入らない置き場になる。
- 上限は handle のものである。同じ置き場を指す 2 つの handle が違う上限を
  持つとき、書き込みは通ってきた handle の上限で判定する。

`ttl_ms` が 1 以上の handle を通して書いた値は、その書き込みから `ttl_ms`
ミリ秒を過ぎると無いものになる。`get` は `none` を返し、`update` の `f` は
`none` を受け取る。期限の切れた値はキーの数にもバイト数にも数えない。値を
書き直すと期限は書き直した時点から数え直す。`ttl_ms` が 0 以下の handle を
通して書いた値に期限は無い。

テスト: `spec/embedded_cross/kv_limits.almd`。
Contracts: C-468。

## ALS-R12 置き場の名前と持ち主

`kv.store`・`kv.store_with_limits`・`kv.secrets`・`kv.secrets_with_limits` の
名前の引数は**文字列リテラル**でなければならない。使える文字は英数字と
`_`・`-`・`.` で、長さは 1〜64 文字である。計算した名前、条件を満たさない
リテラルは **E123** で拒否する。したがってプログラムが持つ置き場は、ソースに
書いてある名前の分だけである。

```almide check-fail=E123
import kv
effect fn open(name: String) -> Unit = {
  let s = kv.store(name)
  println("${kv.get(s, "k")!}")
}
effect fn main() -> Unit = {
  open("counts")!
}
```

これらの関数を値として名前で渡すこと、パイプの右辺に置くことも E123 である
（名前のリテラルが呼び出しの場所に書かれないため）。

置き場は、その名前を書いたパッケージのものである。同じリテラルを 2 つの
パッケージが書くと、2 つの別の置き場になる。アプリケーション自身のモジュールは
すべて 1 つのパッケージである。

handle（`KvStore`・`KvSecrets`）は不透明である。`kv` モジュールの外では、
フィールドを読むことも、フィールドに代入することも（直接でも、`mut` の引数でも、
長いパスの先でも）、レコードとして組み立てることもできない（E033）。
したがって、あるパッケージの置き場をほかのパッケージが使えるのは、handle を
引数として渡されたときだけである。`kv` が作っていない handle は存在しない。

テスト: `tests/diagnostics/e123-store-name-computed/broken.almd`,
`tests/diagnostics/e123-store-name-computed/fixed.almd`,
`tests/diagnostics/e123-store-name-shape/broken.almd`,
`tests/diagnostics/e123-store-name-shape/fixed.almd`,
`tests/diagnostics/e123-store-named-as-value/broken.almd`,
`tests/diagnostics/e123-store-named-as-value/fixed.almd`,
`tests/diagnostics/e033-store-handle-built-outside-kv/broken.almd`,
`tests/diagnostics/e033-store-handle-built-outside-kv/fixed.almd`,
`tests/diagnostics/e033-store-handle-field-assigned-outside-kv/broken.almd`,
`tests/diagnostics/e033-store-handle-field-assigned-outside-kv/fixed.almd`。
Contracts: C-469。

## ALS-R13 読んだキーの上書き

`kv.set`・`kv.delete`（と `kv.set_secret`・`kv.delete_secret`）は、値を読まずに
キーを書く。1 つの関数の本体の中で、同じ置き場・同じキーへの `kv.get`
（`kv.get_secret`）のあとにこれらを呼び、しかも読んだ値をプログラムが
**手元に残している**とき、checker は書き込みを **E124** で拒否する。読んでから
書くまでのあいだにほかの要求が値を変えていると、その変更が失われるからである。

読んだ値を手元に残すとは、次のどれかである。

- 読み取りが書き込みの引数の中にある（`kv.set(s, k, f(kv.get(s, k)!))`）。
- 読んだ値を名前に束縛している（`let`・`var`・代入の右辺）。
- 読み取りが条件の中にある（`if`・`match`・`guard`・`while`）。

```almide check-fail=E124
import kv
let counts = kv.store("counts")
effect fn main() -> Unit = {
  let n = int.parse(kv.get(counts, "hits")! ?? "0") ?? 0
  kv.set(counts, "hits", int.to_string(n + 1))!
}
```

- 表示・assert・関数の引数として使うだけの読み取りは、手元に残した値では
  ない。`kv.set` → `assert_eq(kv.get(…)!, …)` → `kv.set` と続くテストは通る。
- 同じ `if` や `match` の別の腕にある読み取りと書き込みは、同じ実行では
  続けて起こらない。E124 にならない。
- 置き場とキーが同じかどうかは、引数の書かれ方で判定する（名前、リテラル、
  フィールド、それらの文字列補間と関数呼び出し）。
- メソッドの形（`s.get(k)`）とパイプの形（`s |> kv.get(k)`）も、`kv.get(s, k)`
  と同じに読む。
- `kv.update`・`kv.incr`・`kv.take` は自分で値を読むので、対象でない。

拒否されるプログラムには、同時に呼ばれても正しい書き方がある。

| したいこと | 書き方 |
|---|---|
| いまの値から次の値を決める | `kv.update(s, k, (cur) => …)` |
| 数える | `kv.incr(s, k, n)` |
| 読んで消す | `kv.take(s, k)` |
| 無いときだけ置く | `kv.update(s, k, (cur) => some(cur ?? v))` |

テスト: `tests/diagnostics/e124-read-then-set/broken.almd`,
`tests/diagnostics/e124-read-then-set/fixed.almd`,
`tests/diagnostics/e124-read-then-delete/broken.almd`,
`tests/diagnostics/e124-read-then-delete/fixed.almd`,
`tests/diagnostics/e124-read-in-condition-then-set/broken.almd`,
`tests/diagnostics/e124-read-in-condition-then-set/fixed.almd`,
`spec/embedded_cross/kv_store.almd`。
Contracts: C-470。

## ALS-R14 秘密の値の置き場

`kv.secrets(name)` と `kv.secrets_with_limits(name, limits)` は、値が
`Secret[String]` である置き場の handle（`KvSecrets`）を返す。

| 関数 | 違い |
|---|---|
| `kv.get_secret(s, key)` | `Secret[String]?` を返す |
| `kv.set_secret(s, key, value)` | `value` は `Secret[String]` |
| `kv.delete_secret(s, key)` | — |
| `kv.take_secret(s, key)` | `Secret[String]?` を返す |
| `kv.update_secret(s, key, f)` | `f` は `Secret[String]?` を受けて `Secret[String]?` を返す |

答えは ALS-R10 の同名の関数と同じで、上限と期限は ALS-R11 と同じである。
`incr` に当たる関数は無い。

- 取り出した値は `Secret` なので `Secret(***)` と表示され、中身は
  `secret.reveal` でだけ読める。
- `KvSecrets` は `KvStore` と別の型である。`kv.get` に `KvSecrets` を渡す
  プログラムは型が合わない。
- `kv.secrets("tokens")` と `kv.store("tokens")` は別の置き場である。片方への
  書き込みはもう片方から見えない。

テスト: `spec/embedded_cross/kv_secrets.almd`,
`tests/diagnostics/e033-secret-store-through-plain-get/broken.almd`,
`tests/diagnostics/e033-secret-store-through-plain-get/fixed.almd`。
Contracts: C-471。

## ALS-R15 依存パッケージごとの許可

`almide.toml` の `[permissions]` の `allow` は、アプリケーション自身のコードが
届いてよい効果のカテゴリを並べる。この許可は依存パッケージに引き継がれない。
依存パッケージが届いてよいカテゴリは、パッケージごとのテーブル
`[permissions.of.<パッケージ>]` に書く。テーブルの無い依存パッケージは、どの
カテゴリにも届けない。

```toml
[permissions]
allow = ["IO.stdout", "Time"]

[permissions.of.clock]
allow = ["Time"]
```

判定するのは、プログラムが `main`、エクスポートした関数、最上位の `let` から
届くコードである。どこからも届かない関数に許可は要らない。関数を値として
取り出した場所（引数に渡す、リストに入れる）は、その関数に届いた場所である。

- 依存パッケージのコードが届くカテゴリは、そのパッケージのテーブルの `allow` に
  入っていなければならない。アプリケーションの `allow` にも入っていなければ
  ならない。
- `[permissions]` を書いていないプロジェクトでも、依存パッケージは同じように
  判定する。そのプロジェクトは自分のコードにも何も許可していない（ALS-R22）。
- ほかの依存パッケージを通して届くカテゴリは、間に立つパッケージにも数える。
- 依存パッケージの依存パッケージも、ビルドするプロジェクトの `almide.toml` が
  許可する。上のパッケージのテーブルから下へは引き継がれない。テーブルの名前は、
  ルートの `[dependencies]` に書いた名前、git の取得元、ルートから見た
  ディレクトリ（`[permissions.of."../clock"]`）のどれかである。ルートの
  `[dependencies]` に無いパッケージは、パッケージ名では指せない。
- パッケージは解決した場所で区別する。アプリケーションと同じ名前を名乗る
  依存パッケージは、その依存パッケージとして判定する。
- 依存パッケージが書いたクロージャは、どこで呼ばれてもそのパッケージに数える。
  アプリケーションが渡したクロージャは、アプリケーションに数える。
- ネイティブコード（`@extern` など）は、それを持ち込むパッケージを `native` に
  書いて許可する。依存パッケージの最上位の `let` が届くものも判定する。

拒否は `almide check`、`almide check --json`、`almide run`（native と wasm）、
`almide build` で同じであり、何も実行する前に出る。アプリケーションに 1 件、
依存パッケージごとに 1 件で、足りないカテゴリごとに 1 行と、そこへ届く経路を
1 本示し、最後に、直したあとのテーブルを全部の行で示す。

```text
error: capability violation: dependency `clock` reaches what <almide.toml のパス> does not grant it
  Time is not in [permissions.of.clock].allow
  path: clock.stamp → datetime.now
```

アプリケーション自身の拒否は `error: capability violation: the program reaches
what [permissions] does not allow` で始まり、行は
`<カテゴリ> is not in [permissions].allow` である。ほかの依存パッケージを通して
入ったパッケージの見出しは ``dependency `clock` (required by another dependency)``
で始まる。

テスト: `tests/package_grants_test.rs`。
Contracts: C-476。

## ALS-R16 テストだけが届くものの許可

テストだけが届くカテゴリと場所は `[permissions.test]` に書く。キーは
`[permissions]` と同じである。テストの実行（`almide test`、native と wasm）は、
`[permissions]` に `[permissions.test]` を足したものに対して判定する。
`almide run` と `almide build` は `[permissions.test]` を読まない。

```toml
[permissions]
allow = ["IO.stdout"]

[permissions.test]
allow = ["Time"]
```

- テストだけが届くカテゴリがどちらにも無いとき、`almide check` と `almide test`
  は `Time is not in [permissions].allow or [permissions.test].allow (only tests reach it)`
  で拒否し、`[permissions.test]` の行を示す。
- プログラムが `main` から届くカテゴリは、`[permissions.test]` にあっても
  `[permissions]` の `allow` に無ければ拒否する。`_test.almd` という名前の
  ファイルを `almide run` や `almide build` に渡しても、プログラムとして判定する。
- `[permissions.test]` の場所のリスト（ALS-R18）は、テストの実行でだけ
  `[permissions]` のリストに足される。`almide run` では、そこにだけ書いた場所は
  リストの外である。

テスト: `tests/package_grants_test.rs`。
Contracts: C-477。

## ALS-R17 許可を書くコマンド

`almide grant` は、`almide check` と同じ判定をして、拒否が示したとおりに
`almide.toml` を書き直す。足りない行は足し、使われていない行は消す（ALS-R23）。
`almide grant --dry-run` は書き直す内容を表示するだけで、ファイルを変えない。
`almide check`・`almide build`・`almide run` は `almide.toml` を書き換えない。

- 書くのは末端のカテゴリ（`Time`、`Env.read`）で、親のカテゴリ（`Env`、`FS`）と
  `"*"` は書かない。すでにあるリストには足す。末端のどれかに届いていない親の
  カテゴリは消して、届いている末端を書く（`IO.stdout` と `Time` だけに届く
  プログラムの `allow = ["IO"]` は `allow = ["IO.stdout", "Time"]` になる）。
- 依存パッケージの行は `[permissions.of.<パッケージ>]` に、テストだけが届くものは
  `[permissions.test]` に書く。プログラムのファイルとテストのファイルが同じ
  カテゴリに届くときは `[permissions]` にだけ書き、`[permissions.test]` には
  何も書かない。
- 場所は、ソースに文字列リテラルで書いてあるものを書く。
- 書いたあとは `almide check`・`almide run`・`almide test` が通る。もう一度
  実行すると `Nothing to grant` と表示し、ファイルは変わらない。
- 依存パッケージが実行時に決める場所は、そのパッケージ自身の `almide.toml` の
  `[permissions]` が同じ種類の場所を並べていれば、それを提案する。出力は
  ``as stated by `<パッケージ>` in its own almide.toml`` と示すので、ソースから
  読んだ場所ではないことが分かる。そのリストが `"*"` を含むときは提案しない。
  行は人が書くものとして残し
  （`[permissions.of.<パッケージ>] net is yours to finish`）、コマンドは 0 以外で
  終わる。

テスト: `tests/package_grants_test.rs`、`tests/permission_table_attack_test.rs`。
Contracts: C-478。

## ALS-R18 許可の場所

場所を持つカテゴリは、場所のリストと一緒に許可する。リストを書かずに許可すると
拒否する（``[permissions] grants a kind that has a place and writes no `env` ``）。
「すべての場所」は `"*"` と書く。

| キー | カテゴリ | 1 つの項目 |
|---|---|---|
| `fs` | `FS.read`・`FS.write` | ディレクトリまたはファイル。`fs = [..]` は読み書きの両方、`fs = { read = [..], write = [..] }` は片方ずつ |
| `net` | `Net.fetch` | `ホスト` または `ホスト:ポート` |
| `env` | `Env.read`・`Env.write` | 環境変数の名前 |
| `proc` | `Proc` | コマンド |
| `kv` | `KV` | 置き場の名前（ALS-R20） |

```toml
[permissions]
allow = ["IO.stdout", "FS.read", "Env.read"]
fs    = { read = ["./data"] }
env   = ["HOME"]
```

**呼び出しに書いた場所。** 場所が文字列リテラルのとき、ビルドが判定する。
拒否は `almide check`・`almide check --json`・`almide run`（native と wasm）・
`almide build` で同じである。

```text
fs.read_text("secret.txt") (line 4): `secret.txt` is not in [permissions] fs.read
env.get("AWS_SECRET_ACCESS_KEY") (line 5): `AWS_SECRET_ACCESS_KEY` is not in [permissions] env
```

リストは、呼び出しを書いたパッケージのリスト（`[permissions.of.<パッケージ>]`）、
次にアプリケーションのリストの順に判定する。依存パッケージのリストに無ければ
`… is not in [permissions.of.conf] env`、アプリケーションのリストに無ければ
`… is not in [permissions] env` である。

**実行時に決まる場所。** 場所が実行時に決まるとき、使う場所でプログラムが
判定する。native と埋め込みの wasm ホストで同じ答えになる。拒否は、その
呼び出し自身の失敗として返る。`Result` を返す呼び出しは `err`、`Option` を
返す呼び出しは `none`、`Bool` を返す呼び出しは `false` である。

- **環境変数。** リストに無い名前は、設定されていないものとして読める。
  `env.get` は `none` を返し、`env.vars()` はリストにある名前だけを返す。
  `env.set` は ``err("env.set(\"NAME\"): `NAME` is not in [permissions] env")`` を
  返す。依存パッケージは、自分のリストにある名前だけを読める。
- **ホスト。** `http` の呼び出しと `net.tcp_connect` は、相手のホストとポートを
  判定してから接続する。リストに無い相手には何も送らない。拒否は
  ``http.get("<URL>"): `<ホスト>:<ポート>` is not in [permissions] net`` である。
  URL は `scheme://host[:port]` の形で読み、ポートが無ければスキームの既定
  （`http` は 80、`https` は 443）である。ユーザー部（`@` の前）を持つ URL は
  拒否する（`the url is not one [permissions] net can read`）。
- **パス。** パスは、行き着く先で判定する（C-393）。読むだけのディレクトリへの
  書き込みは `fs: "<パス>" is outside [permissions] fs.write`、書くだけの
  ディレクトリからの読み取りは `… fs.read`、どのリストにも無いパスは
  `fs: "<パス>" is outside [permissions] fs` である。`copy` は元を読み、先に
  書く。`rename`・`remove`・`mkdir_p` は書き込みである。`remove` と
  `remove_all` は、消す相手がディレクトリかどうかを書き込みとして調べる。
  書くだけのディレクトリの中に作ったディレクトリは消せる。同じパスの
  `fs.exists` と `fs.is_dir` は読み取りであり、`false` を返す。
- **依存パッケージのパス。** 依存パッケージのリストは、パスの文字列で判定し、
  そのあとアプリケーションのリストを上のとおり判定する。リストに無いパスは
  `… is not in [permissions.of.<パッケージ>] fs.read`（書き込みは `fs.write`）で
  ある。名前のあとに `..` があるパスと、リストにあるディレクトリ以下で
  シンボリックリンクを通るパスは拒否する。この判定はシンボリックリンクか
  どうかを調べる。その読み取りは、どの `allow` にも数えない（ALS-R23）。

テスト: `tests/package_grants_test.rs`、`tests/fs_scope_test.rs`、
`tests/permission_table_attack_test.rs`。
Contracts: C-479, C-480。

## ALS-R19 場所の例外

`[permissions.except]` は、リストが許可していても拒否する場所を並べる。キーは
`fs`・`net`・`env` である。例外は許可より優先する。

```toml
[permissions]
allow = ["IO.stdout", "Net.fetch", "FS.read"]
net   = ["*"]
fs    = { read = ["."] }

[permissions.except]
net = ["169.254.169.254"]
fs  = [".env"]
```

- リテラルの場所はビルドが拒否する
  （``fs.read_text(".env") (line 4): `.env` is excepted by [permissions.except]``）。
- 実行時に決まる場所は使う場所で拒否し、文面は
  `… is excepted by [permissions.except] <キー>` を含む。
- **ホスト。** 例外は、名前が解決されたアドレスで判定する。接続するのは判定した
  アドレスだけである。`127.0.0.1` を例外にすると、`localhost`、
  `::ffff:127.0.0.1`、`0.0.0.0`、`2130706433`、`127.1` のどの綴りでも届かない。
  プロキシ（`HTTP_PROXY` など）を通る要求は、ホストの例外を書いたプロジェクトでは
  拒否し、プロキシには何も送らない
  （`… [permissions.except] net cannot be held on this route`）。
- **パス。** 例外は、パスが行き着く先で判定する。シンボリックリンクや `..` を
  通っても、例外の場所に行き着く読み書きは拒否する。例外の場所を含む
  ディレクトリの `rename` と `remove_all` も拒否する。`fs.exists` は `false` を
  返し、`fs.glob` は例外のディレクトリの中を並べない。

テスト: `tests/package_grants_test.rs`。
Contracts: C-481。

## ALS-R20 置き場の一覧

`KV` を許可するパッケージは、`kv` に、自分のソースが名前を書いた置き場
（ALS-R12）をちょうど並べる。

```toml
[permissions]
allow = ["IO.stdout", "KV"]
kv    = ["sessions"]
```

| 書いたもの | 拒否 |
|---|---|
| `kv` が無い | ``[permissions] grants KV and writes no `kv` `` |
| ソースにある名前がリストに無い（`kv = []` を含む） | `` `sessions` is not in [permissions] kv `` |
| リストにある名前がソースに無い | ``[permissions] kv lists `audit`, which this package does not name`` |
| `kv = ["*"]` | ``[permissions] kv holds `*` `` |

依存パッケージの置き場は `[permissions.of.<パッケージ>]` の `kv` に並べる。
アプリケーションの `kv` は、アプリケーション自身の置き場だけを並べる。

テスト: `tests/package_grants_test.rs`。
Contracts: C-482。

## ALS-R21 ほかのホスト向けに作った wasm モジュールの場所

`almide build --target wasm` が作るモジュールは、場所のリストを自分の中に持ち、
場所を自分で判定する。ファイルシステム全体を渡すランタイム
（`wasmtime run --dir=/`）の上でも、リストの外には届かない。

- 環境変数は、リストに無い名前を設定されていないものとして読む（ALS-R18）。
- パスは文字列で判定する。相対の場所は、モジュールを実行したディレクトリから
  読む。相対パスは相対の場所と、絶対パスは絶対の場所と比べる。リストに無い
  パスは ``<呼び出し>("<パス>"): `<パス>` is not in [permissions] fs.read``
  （書き込みは `fs.write`）である。名前のあとに `..` があるパス
  （``holds a `..` after a name``）と、シンボリックリンクを通るパス
  （`passes the link`）は拒否する。
- この判定はシンボリックリンクかどうかを調べる。その読み取りは `allow` に
  数えない（ALS-R23）。書き込みだけをするプロジェクト
  （`allow = ["FS.write"]`）もこのビルドが通り、プログラム自身のコードの
  読み取りは `FS.read is not in [permissions].allow` で拒否する。
- `[permissions.except]` に `fs` か `net` を書いたプロジェクトは、このビルドを
  拒否する（`[permissions.except] fs and net cannot be carried into a wasm module
  built for another host`）。モジュールは書き出されない。

テスト: `tests/package_grants_test.rs`、`tests/permission_table_attack_test.rs`。
Contracts: C-483。

## ALS-R22 `[permissions]` を書かないプロジェクト

`almide.toml` のあるプロジェクトは、`[permissions]` の `allow` に書いた
カテゴリだけに届ける。`[permissions]` が無いとき、`allow` のキーが無いときは、
`allow = []` と同じで、何も許可していない。アプリケーション自身のコードにも、
依存パッケージ（ALS-R15）にも同じである。

```toml
[package]
name = "app"
version = "0.1.0"

[permissions]
allow = ["IO.stdout"]
```

- `println` は `IO.stdout` である。1 行出力するだけのプログラムも、`allow` に
  `IO.stdout` が無ければ `IO.stdout is not in [permissions].allow` で拒否する。
  拒否は `almide check`、`almide check --json`、`almide run`（native と wasm）、
  `almide build` で同じであり、何も実行する前に出る。
- 拒否の最後に、直したあとのテーブルを示す。`almide grant` はそれを書く
  （ALS-R17）。
- どのカテゴリにも届かないプログラムは、テーブルが無くても通る。
- `almide.toml` が自分の場所にも上のディレクトリにも無い 1 つのファイルは、
  判定しない。

テスト: `tests/package_grants_test.rs`。
Contracts: C-484。

## ALS-R23 許可は届くものとちょうど同じ

テーブルの `allow` に並べるカテゴリは、そのテーブルの相手が届くカテゴリと
ちょうど同じである。届くのに書いていないカテゴリは拒否する（ALS-R15、ALS-R16、
ALS-R22）。書いてあるのに届かないカテゴリも拒否し、消す行を示す。

```text
error: capability violation: [permissions] allows what the program does not reach
  Net.fetch is in [permissions].allow and nothing the program reaches uses it: a grant lists exactly what is reached, so remove it
  [permissions] `net` lists places and no kind that has them is granted: a place list goes with its kind, so remove it
```

- `[permissions]` の `allow` は、プログラムが届くカテゴリとちょうど同じである。
  テストだけが届くカテゴリは `… and only tests reach it` で拒否し、
  `[permissions.test]` へ移す形を示す。場所のリストも一緒に移す。
- `[permissions.of.<パッケージ>]` の `allow` は、プログラムとテストがその
  パッケージの中で届くカテゴリとちょうど同じである。届かないカテゴリは
  ``<カテゴリ> is in [permissions.of.<パッケージ>].allow and nothing the program or its tests reach in `<パッケージ>` uses it``
  で拒否する。依存パッケージが届くものを減らしたときも、その行を消すまで
  拒否する。プログラムのどのパッケージも指さないテーブルは
  `names no package of this program` で拒否する。
- `[permissions.test]` の `allow` は、テストが `[permissions]` の先で届く
  カテゴリとちょうど同じである。どのテストも届かないカテゴリは
  `… and no test reaches it` で、プログラムが届いていて `[permissions]` の
  `allow` にもあるカテゴリは
  `… and [permissions].allow holds it for the program` で拒否する。
- 親のカテゴリ（`IO`、`FS`、`Net`、`Env`）は、末端のどれかに届いていなければ
  拒否する。
- 場所のリスト（ALS-R18）の項目は、使われているかどうかを判定しない。場所は
  実行時に決まることがあるからである。カテゴリを許可していない場所のリストは、
  カテゴリと一緒に拒否する。
- プログラムの実行（`almide check`・`almide run`・`almide build`）は
  `[permissions]` と `[permissions.of.<パッケージ>]` を判定し、テストの実行は
  `[permissions.test]` を判定する。プログラムは、テストのために書いた許可を
  判定しない。
- 1 つのプロジェクトに入口が複数あるとき（`main` のあるファイル、テストのある
  ファイル）、どの入口も届かないカテゴリだけを拒否する。
- `native` のリストは、この判定の対象にしない。
- ツールチェーンが足すコードが届くカテゴリは、どの `allow` にも数えない。
  テストの実行でテストの名前を出力するランナー（`IO.stdout`）と、場所の判定が
  シンボリックリンクかどうかを調べる読み取り（`FS.read`、ALS-R18、ALS-R21）が
  それである。どのカテゴリにも届かないテストは、テーブルが無くても native と
  wasm で通る。自分で出力するテストは
  `IO.stdout is not in [permissions].allow or [permissions.test].allow` で
  拒否する。書き込みだけをするプログラムは `allow = ["FS.write"]` で native と
  wasm の両方で動く。

拒否の最後に示すテーブルは、直したあとの全部の行である。`almide grant` は
そのとおりに書き直す（ALS-R17）。

テスト: `tests/package_grants_test.rs`、`tests/permission_table_attack_test.rs`。
Contracts: C-485。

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
子は自分のセッションを持つので制御端末を持たない
（この端末の Ctrl-C も切断も届かない）。子は init の子になり、init が回収する
ので、このプログラムにゾンビは残らない。標準入力は空で、標準出力と標準エラーは
ファイル `log` に追記する（無ければ作る）。`log` は一度だけ、`fs.append_text` と
同じ開き方で開く。`[permissions] fs` があれば、許可されたディレクトリの下で
判定して開き、外なら err である。開いたあとにパスの指す先が変わっても、子の
出力は移らない。`c.dir` には chdir(2) と同じように入る。名前が `-` で始まって
いても、`CDPATH` に何があっても、その名前のディレクトリである。このプログラムが
終わっても子は動き続ける。`c.stdin` が空でないとき、`c.timeout_ms` が 0 でないとき、
`log` を開けないとき、起動できないときは err で、どれも
`process.spawn_detached(<quoted cmd>` で始まる。

テスト: `spec/stdlib/process_native_test.almd`（native）、`spec/stdlib/process_bytes_test.almd`（native と組み込みのホスト）。Contracts: C-490。

## ALS-R25 Linux の最初のプロセス

`linux` モジュールの関数はすべて `@targets(linux)` と宣言する。Linux 向けの
native のビルドだけが持つ。ほかの OS 向けの native のビルド（`--target` の三つ組が
Linux でないもの、三つ組がなければこのマシンが Linux でないとき）と、すべての
wasm のビルドは、チェック時に E081 で拒む。理由は
`` `linux.<fn>` exists only on the native target for Linux`` と書く。`almide test`
は、この宣言だけが理由で動かせないファイルを飛ばし、飛ばしたことを表示する。

どの関数もプログラムを止めない（panic しない）。カーネルが断ったときは
`linux.<fn>(<対象>): <OS の文>` の err である。文字列の対象は ALS-R5 の規則で
引用する。`since_boot_ns` だけが `Time` に属する。ほかはすべて、親のない `System`
に属する。`start_workload` は `Proc` にも属し、`program` は `proc` の一覧で許可する。

`linux.start_workload(program, args)` は、`program` をこのプロセスの子として
起動し、pid を ok で返す。このプロセスは fork しない。子は端末、環境変数、
作業ディレクトリを受け継ぐ。ここから `linux.wait_workload` が終了コードを返すまで、
このプロセスに届いた SIGHUP・SIGINT・SIGQUIT・SIGUSR1・SIGUSR2・SIGTERM は
このプロセスを終わらせず、子のために取っておく。このプロセスが無視している
シグナルは無視したままである。また、親が終わったプロセスはこのプロセスの子になる
（`PR_SET_CHILD_SUBREAPER`）。子が動いている間の 2 回目の呼び出しは
`the workload <pid> is still running` の err である。起動できないときは err で、
シグナルの扱いは元に戻る。

`linux.wait_workload(timeout_ms)` は、取っておいたシグナルを子に送り、終わった子を
すべて回収する。子が終わっていれば `some(code)` を返す。`code` は終了コードで、
シグナルで終わったときは 128 とそのシグナルの番号の和である。先に `timeout_ms`
ミリ秒が過ぎたら `none` を返し、次の呼び出しが続きを待つ。0 は、終わるまで待つ。
負の値は `the time limit <ms> is negative`、子がいないときは
`no workload is running` の err である。

`linux.power_off()` は、書き込みをディスクに移してから電源を切る。プロセス 1
だけができる。ほかのプロセスでは
`only process 1 may power the machine off, and this is process <pid>` の err である。
pid の名前空間の中では、その名前空間が終わる。`linux.since_boot_ns()` は、
カーネルが起動してからのナノ秒を、止まっていた（サスペンドの）時間も含めて返す。

テスト: `spec/stdlib/linux_test.almd`（Linux の native）。プロセス 1 としての動作は、
実装の名前空間のテスト（almide/almide の `tests/linux_first_process_test.rs`）で
確かめる。Contracts: C-493。

## ALS-R26 Linux のマウントとネットワークのインターフェース

宣言、権限、err の形は ALS-R25 のとおりである。

`linux.mount(m)` は、`m.source` を `m.target` のディレクトリにマウントする。
`m.fstype` はファイルシステムの種類、`m.data` はその種類が決めるオプションである。
`nosuid`・`nodev`・`noexec`・`readonly` は mount(2) の `MS_NOSUID`・`MS_NODEV`・
`MS_NOEXEC`・`MS_RDONLY` で、既定はどれも false である。

`linux.interface_up(interface)` は、インターフェースを起動する。`lo` は同時に
127.0.0.1 を持つ。`linux.add_address(interface, address, prefix)` は、`prefix`
ビットのネットワークの中のアドレスとして `address` を与える。IPv4 で `prefix` が
30 以下なら、ブロードキャストアドレスも与える。すでに持っているアドレスは ok である。
`prefix` が範囲（IPv4 は 0 から 32、IPv6 は 0 から 128）の外なら
`the prefix <n> is not 0 to <最大>` の err である。
`linux.set_default_route(interface, gateway)` は、ほかに経路のない宛先を
`gateway` に送る。同じメトリックの既定の経路は置き換える。存在しない
インターフェースは `No such device (os error 19)` の err である。

テスト: `spec/stdlib/linux_test.almd`（Linux の native）。実際にマウントし、
インターフェースを設定するテストは ALS-R25 と同じ名前空間のテストである。
Contracts: C-494。

## ALS-R27 wasmhost のゲストの通信

`wasmhost.run_with` は `@targets(native, embedded)` と宣言する。native と
`almide run --target wasm`（組み込みのホスト）が持ち、どちらでも次のとおりに
動く。

**bind の場所**: ゲスト（WASI 0.2 か 0.3 のコンポーネント）が TCP か UDP の
ソケットを bind するとき、`GuestPolicy.socket` は `Deny`、`Allow`、
`BindAt(address, port)` のどれかで答える。`BindAt` なら bind はその
アドレスとポートで行い、ゲストが頼んだアドレスでは何も開かない。ゲストが
ローカルアドレスを聞くと、頼んだアドレスを返す。そのソケットに来た TCP 接続の
ローカルアドレスは、ポートが頼んだポート、アドレスは頼んだアドレスが
`0.0.0.0` か `::` なら接続が実際に来たアドレスである。頼んだポートが 0 なら、
ソケットが実際に得たポートを返す。`BindAt` のアドレスが IP アドレスでない
とき、ポートが 0..65535 の外のとき、ゲストが頼んだ bind ではない使い方
（接続の前の暗黙の bind、listen、接続、送受信）に `BindAt` で答えたときは、
どれも拒む。

**応答の置き換え**: `GuestForward.replace` は（値、置き換え）の組の列である。
送った要求の応答の、ヘッダの値、本文、トレーラに現れる値は、ゲストにも
`GuestPolicy.sent` にも、置き換えたあとのものだけが届く。本文がどこで区切れて
届いても同じである。同じ場所から始まる値が 2 つ以上あれば、いちばん長いものを
置き換える。置き換えて書いた部分は読み直さない。空の値は無視する。名前が値を
含むヘッダは落とす。値と長さの違う置き換えがあるとき、本文のある応答からは
`content-length` を落とす。`replace` が（空の値を除いて）空でないとき、要求の
`accept-encoding` は `identity` になり、それでも `content-encoding` の付いた
本文が返れば、ゲストの要求は失敗し、`sent` は `NotSent` を受け取る。

テスト: `tests/wasmhost_bind_test.rs`、`tests/wasmhost_replace_test.rs`（どちらも native と組み込みのホスト、WASI 0.2 と 0.3 のゲスト）。Contracts: C-495、C-496。

## ALS-R28 wasmhost の用意したゲスト

`wasmhost.prepare`、`wasmhost.invoke`、`wasmhost.invoke_with` は
`@targets(native, embedded)` と宣言する。どちらでも次のとおりに動く。

`prepare(g, wasm, c, slots)` はゲストを一度だけコンパイルして結び付ける。`g` は
`wasmhost.guest(name)` の値で、呼び出したパッケージのゲストだけを指す。
`invoke(g, call)` は、前の実行の何も残っていない新しいインスタンスでゲストを
最後まで動かす。制限、ディレクトリ、`capture` は `c` のもの、標準入力は `call` の
もの（無ければ空）で、`call.env` は `c.env` に加わる。終わり方は `wasmhost.run` と
同じである。`g` の実行が `slots` 個（0 ならプールに入るだけ）進んでいるときは
`ok(PoolFull)` を返し、何も動かさない。プールに入らないゲストは、`prepare` が
`ok(DoesNotFit(理由))` で知らせる。ゲストでないバイト列は err である。同じ `g` を
もう一度 `prepare` すると、それより後の実行は新しいゲストになる。

テスト: `spec/embedded_cross/wasmhost_prepared.almd`、`tests/wasmhost_prepared_test.rs`（native と組み込みのホスト）。Contracts: C-497。

## ALS-R29 wasmhost のコンポーネントの公開

`wasmhost.listen` と `wasmhost.serve` は `@targets(native, embedded)` と宣言する。

`listen(wasm, c, at)` は、`wasi:http/incoming-handler` 0.2 か
`wasi:http/handler` 0.3 を書き出しているコンポーネントのために、`at` の IP
アドレスとポート（0 なら空いているもの）を bind し、ポートを返す。handler の無い
コンポーネント、コアモジュール、bind できないアドレスは err である。
`serve(site, answers(policy))` はそこに来た要求にゲストの応答で答える。0.2 の
handler は要求ごとに新しいインスタンスで、0.3 の handler は 1 つのインスタンスで
並べて動かす。ゲストが通信で頼むことは、`wasmhost.run_with` と同じように
`policy` が決める。失敗した関数は拒んだものとする。

`c.timeout_ms` を過ぎた要求には 500 を返す。同時に進む要求は
`at.max_in_flight` 個（0 なら 1000 個）までで、それを越えた要求は待ち、
`c.timeout_ms` だけ待っても入れなければ 503 を返す。1 つの接続で 2 つ以上の
要求を受けるのは、`at.keep_alive` のときだけである。

1 回目の SIGTERM か SIGINT で接続を受けるのをやめ、進んでいる要求に答えてから
`serve` は ok を返す。2 回目のシグナルは、そのあいだでも `serve` が返ったあとでも、
標準出力を書き出して終了コード 1 でプログラムを終える。同じ `site` をもう一度
`serve` すると err である。

native は `policy` に 64 本までのスレッドで同時に尋ね、スレッドはそれぞれ自分で
式を評価した `policy` を持つ。だから式が読めるのはトップレベルのものだけである
（E095）。組み込みのホストは 1 つずつ尋ねる。ほかは同じである。

テスト: `tests/wasmhost_serve_test.rs`（native と組み込みのホスト）、`crates/almide-wasm-run/tests/wasmhost_serve.rs`（0.2 の handler）。Contracts: C-498。

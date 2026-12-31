# ALS — 決定的時間（deterministic time）

> Last updated: 2026-08-27

正規化元: [ADR-0001](../../adr/0001-deterministic-time-units.md)（S1–S8）、
[SPEC.md §13](../../SPEC.md)。決定的時間は「charge unit × CM-1（versioned 校正定数）」
で測る論理時計であり、壁時計ではない。本章の全促約は native == wasm の観測一致
（stdout / stderr / exit code）を含む。

## ALS-DT1 時間構築子と代数

時間量は閉じた単位集合（`ns / us / ms / s / min / h`）のモジュール修飾構築子
（`compute.*` = 決定的計算時間、`duration.*` = 壁時計）でのみ作られ、裸 `Int` は
型エラー。負の構築子引数・負のスケール係数は §13 終了規約の決定的 abort
（`Error: negative time...` + exit 1）、オーバーフロー構築は最大値へ飽和する。
代数は `T + T`（飽和）/ `T - T`（0 飽和）/ `T × Int`（飽和・負係数 abort）/
同型比較のみ。`T × T`・時計混合・`/` は型エラー。
Fixtures: `spec/wasm_cross/time_negative_trap.almd`, `time_negative_scale.almd`,
`time_saturate.almd`, `time_ops_algebra.almd`。

## ALS-DT2 決定的予算（fan.bounded）

`fan.bounded(c) { body }` の判定はプログラムと入力のみの関数である: 消費 charge
unit が予算 unit（`ns / CM-1`、切り捨て）を超えたときのみ Err（台帳定数メッセージ
`fan.bounded: budget exhausted`）。同じプログラムはどのターゲット・どのホストでも
同じ宣言ナノ秒で Ok ⇄ Err が反転する（unit 境界厳密）。入れ子は min-cap
（EIP-150 式 — 現行リリースは region の入れ子自体を E007 で拒否するため、
この規則の executable 証拠は参照評価器の実装のみである）。bind 文は
charge 0。

**charge 表（CM-1 v0.3 = 3ns/unit、C-207）**: charge site は (a) fn entry —
1 unit、ただしループ無し・非再帰の callee は共有 MIR インライナで消える
（entry charge ごと 0 unit、C-294）、(b) ループ head 判定 — 1 評価につき
1 unit（`while` は最終の偽判定も数える: n 周 = n+1 unit）、(c) バルク文字列
連結 — `1 + 結果バイト長/16` unit（結果キー、C-204 の T3-5）。bind 文・
直線式・分岐は 0。判定は **check-then-charge**: site ごとに
`spent + cost > budget` なら cut（最初の charge を踏む前に完了する式は
0 予算でも成功する）。`heavy(1000)`（entry 1 + loop head 1001）= 1002 unit
= 3006ns が校正例で、`spec/wasm_cross/fuel_bounded_boundary.almd` と
`fuel_dyn_charge.almd`（252 unit、750/760ns で反転）が unit 厳密に固定する。

**cut の簿記（2026-08-25 裁定、C-320）**: 予算超過による cut は、通常の脱出と
同じメーター簿記（region exit）を実行してから脱出する。ゆえに —

1. 充填（exhausted）した region の判定は**必ず Err**。途中値やゼロ値の Ok
   （stale verdict）は不適合。
2. region の判定と値は、同一プログラム内の**他の region に依存しない**
   （メーター状態は region 間に漏れない — 先行 region の cut が後続 region の
   判定を変えることは観測されない）。
3. cut が **arm 直下のループ**で発火するか **callee 内**で発火するかは観測
   不能（同じ宣言ナノ秒で同じ判定）。arm の値は body ブロックの値であり、
   ループ形（`for` / `while`）に依存しない。
4. メーターが課金するのは予算対象 body の計算のみ。観測を実体化するランタイム
   機構（文字列整形・`??` fallback 経路）は課金も cut もされず、Err 後の
   fallback と後続出力は常に健全。
5. cut は region を**ただちに抜ける**。cut された呼び出しは値を返さないので、
   そこから region の出口までの式は評価されない。呼び出し元が、計算されて
   いない値を表示・添字・照合・計算に使うことはない。呼び出しの位置（束縛・
   演算の途中・引数・コールバック・関数値経由）によらない。`fan.min` の arm と
   `fan.timeout` の本体も同じ。

Fixtures: `spec/wasm_cross/fuel_bounded_boundary.almd`, `fuel_block_body.almd`,
`fuel_bare_result.almd`; cut 簿記は `spec/wasm_cross/fuel_cut_in_arm_loop.almd`、規則 5 は `fan_cut_leaves_at_once.almd`
（0.58.0 は規則 1〜2 に両ターゲット同一に違反する — 直下ループの cut が stale Ok(0) になり、以後の全 region が汚染される。合意判定には映らない種で、
参照レグが値を固定するまで agreement で運ぶ。almide/almide#1572）。

## ALS-DT3 決定的 race（fan.min）

勝者は「予算内で完走し、かつ自身が Err を返さなかった arm」のうち
`(spend, index)` 辞書式最小 — 最安 arm、同点は原文順。Result arm の Err は
その arm を候補から外す（伝播しない）。全滅は台帳定数 Err。本節は compute 時計の規則で、duration 時計は ALS-DT6。
Fixtures: `spec/wasm_cross/fuel_race_boundary.almd`, `fuel_race_err_skip.almd`,
`fuel_bare_result.almd`。

## ALS-DT4 settle の tuple 契約

`fan.settle { a; b; … }` の値は arm 順の tuple `(Result[A, String], …)` である:
異型 arm 可、素の arm は Ok に包まれ、効果 arm の Err はその slot に捕捉される
（伝播しない）。評価は arm 順で決定的。
Fixtures: `spec/wasm_cross/fan_settle_tuple.almd`。

## ALS-DT5 壁時計期限（fan.timeout、oracle 層）

`fan.timeout(duration.ms(n)) { body }` は壁時計期限を **charge site で協調
チェック**する（中断点統一原理 — 操作の途中では決して切らない、Go の context と
同じ協調モデル）。判定は ω 相対（R_Ω）: どのチェックで期限が切れたかは host の
入力であり、**ω を固定した replay は観測を byte 一致で再現する**（native で採録
した ω を wasm で replay しても定義から成立）。決定的に主張できるのは両端のみ —
十分大きい期限は常に完走し、発散 body + 微小期限は常に charge site で切れる。

**本体の外部操作（almide/almide#3788）**: 本体は effect fn を呼べる。外部操作は
1 回が 1 つのチェックである。

1. 期限を過ぎた後に外部操作は**始まらない**。通信は送られず、ファイルは
   書かれない。
2. 待っている操作は期限で終わる。`env.sleep_ms` は起き、`http.*`・`net.*`・
   `unix.*` は読み書きの途中の接続を閉じ（listener は開いたまま）、`process.*` は子プロセスを終了させてその終了を待ち、
   標準入力の読み取りは読んだバイトを失わずに戻る。ファイル操作は途中で
   止めず、その 1 回を終える。
3. cut は region を**ただちに抜ける**（ALS-DT2 の規則 5）。操作の `Err` として
   本体に渡らないので、本体は `??`・`match`・`!` で cut を受け止められない。
4. 期限前に行われた効果と出力は残る。`fan.timeout` が戻った後に本体の計算は
   続かない。
5. チェックに当たらず最後まで終わった本体は、期限を過ぎていても成功である。
6. 値は 1 重の `Result[T, String]`。本体が `Result[T, E]` を返すとき、`Ok(v)` は
   `Ok(v)`、`Err(e)` は `Err(e)` になり、`E` が `String` でなければ `e` は補間
   テキストになる（ALS-M11）。期限切れは台帳定数
   `fan.timeout: deadline exceeded`。
7. 入れ子の期限は早いほうが有効である。外側の期限による cut は内側の region も
   抜け、内側の region の `??` は評価されない。
8. `http.serve`・`http.serve_with_limits`・`http.serve_keep_alive` に到達する本体は
   検査時に **E144** で拒否される。
9. 待ちを終わらせる手段を持たない実行環境向けの成果物は、build 時に拒否される。
   効かない期限を持った成果物は作られない。

Fixtures: `spec/wasm_cross/fan_timeout_waits.almd`、
`tests/diagnostics/e144-serve-in-timeout/`、 `spec/wasm_cross/fuel_timeout_ends.almd`（両端）+ record/replay gate
（`tests/charge_probe_test.rs::timeout_deterministic_ends_and_replay`）。

## ALS-DT6 最初に成功した arm（fan.min、duration 時計）

`fan.min(duration.ms(n)) { a, b }` と `fan.min(duration.ms(n), xs, f)` は、実時間で
**最初に成功した** arm の値を取る。arm は effect fn を呼べる（almide/almide#3788）。

1. 勝者は 1 つだけ決まり、決まった後は変わらない。`Err` を返した arm、自身の `!` で
   終わった arm は勝者にならない。素の値の arm は成功である。
2. 期限は `fan.min` に入った時点からの **1 つ**で、全 arm が共有する。
3. 期限または勝者の確定によって、残りの arm は cut される。待ちは ALS-DT5 の規則 2 の
   とおりに終わり、cut は arm をただちに抜け、arm の中の `??`・`match`・`!` では
   受け止められない。まだ始まっていない arm は始まらない。
4. `fan.min` は、すべての arm が止まってから値を返す。戻った後に arm の計算は続かない。
5. 標準出力と標準エラー出力に現れるのは勝者の arm の出力だけである。勝者がいなければ
   何も現れない。それ以外の効果（送った通信、書いたファイル、読んだ標準入力）は、
   どの arm のものも残る。
6. 値は `Result[T, String]`。勝者がいなければ台帳定数
   `fan.min: no branch succeeded within budget`。空のリストも同じ。
7. arm の実行順は規定しない。同時に始めてもよく、原文順（リスト順）に 1 つずつ試しても
   よい。1 つずつ試すとき、先の arm が期限を使い切れば後の arm は始まらない。同じ
   プログラムの勝者は実行ごとに変わりうる。勝者の番号を ω として記録し、固定した replay
   は、その arm を勝者にする。
8. 勝者が決まる前に trap または `process.exit` に達した arm は、プログラムを終わらせる。
   現れる arm の出力はその arm のものだけである。
9. 外側の期限による cut は `fan.min` も抜ける。`http.serve` に到達する arm は **E144** で
   拒否される（ALS-DT5 の規則 8）。待ちを終わらせる手段（同 規則 9）、または勝者が決まる
   まで arm の出力を預かる手段を持たない実行環境向けの成果物は、build 時に拒否される。

Fixtures: `spec/embedded_cross/fan_min_waits.almd`、
`tests/diagnostics/e144-serve-in-min-arm/`。どの順で動かしても勝者が同じになる場合だけを
byte 比較し、実時間の勝者は実装側の試験で固定する。

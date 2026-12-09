# ALS — Section Index

> Auto-generated from the chapter files and [the contract ledger](../../contracts/contracts.toml).
> Run `bash docs/specs/als/generate-readme.sh > docs/specs/als/README.md` to update.

## bounded.md — 12 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-B1](./bounded.md#als-b1-bounded-属性と有界プロファイル) | `@bounded` 属性と有界プロファイル | — |
| [ALS-B2](./bounded.md#als-b2-サブセットであって方言ではない) | サブセットであって方言ではない | — |
| [ALS-B3](./bounded.md#als-b3-回数付きループのみ) | 回数付きループのみ | — |
| [ALS-B4](./bounded.md#als-b4-ループ内確保の禁止) | ループ内確保の禁止 | — |
| [ALS-B5](./bounded.md#als-b5-break--continue-の禁止) | `break` / `continue` の禁止 | — |
| [ALS-B6](./bounded.md#als-b6-再帰の禁止-—-呼び出しグラフの非循環) | 再帰の禁止 — 呼び出しグラフの非循環 | — |
| [ALS-B7](./bounded.md#als-b7-呼び出し閉包-—-呼べるもの) | 呼び出し閉包 — 呼べるもの | — |
| [ALS-B8](./bounded.md#als-b8-実行時長のヒープ構築の禁止) | 実行時長のヒープ構築の禁止 | — |
| [ALS-B9](./bounded.md#als-b9-効果と-capability) | 効果と capability | — |
| [ALS-B10](./bounded.md#als-b10-浮動小数演算の禁止（暫定）) | 浮動小数演算の禁止（暫定） | — |
| [ALS-B11](./bounded.md#als-b11-早期脱出の制限) | 早期脱出の制限 | — |
| [ALS-B12](./bounded.md#als-b12-md5・sha-1-は-stdlib-にない) | MD5・SHA-1 は stdlib にない | — |

## collections.md — 11 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-C1](./collections.md#als-c1-map-の順序規範) | Map の順序規範 | — |
| [ALS-C2](./collections.md#als-c2-set-の順序規範) | Set の順序規範 | — |
| [ALS-C3](./collections.md#als-c3-構造的等価) | 構造的等価 | — |
| [ALS-C4](./collections.md#als-c4-範囲外アクセスの縮退規則) | 範囲外アクセスの縮退規則 | — |
| [ALS-C5](./collections.md#als-c5-値意味論（copy-on-write）) | 値意味論（copy-on-write） | — |
| [ALS-C6](./collections.md#als-c6-型変換コンビネータ) | 型変換コンビネータ | — |
| [ALS-C7](./collections.md#als-c7-レコード・変種・パターンマッチ) | レコード・変種・パターンマッチ | — |
| [ALS-C8](./collections.md#als-c8-幅指定整数フィールド) | 幅指定整数フィールド | — |
| [ALS-C9](./collections.md#als-c9-順序系コンビネータの全域性) | 順序系コンビネータの全域性 | — |
| [ALS-C10](./collections.md#als-c10-空コレクションの型要件（静的規範）) | 空コレクションの型要件（静的規範） | — |
| [ALS-C11](./collections.md#als-c11-コレクションのキー等価) | コレクションのキー等価 | — |

## data-formats.md — 10 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-D1](./data-formats.md#als-d1-json-パス操作) | JSON パス操作 | — |
| [ALS-D2](./data-formats.md#als-d2-value-の-json-テキスト表現) | Value の JSON テキスト表現 | — |
| [ALS-D3](./data-formats.md#als-d3-異種ネスト文書の走査) | 異種ネスト文書の走査 | — |
| [ALS-D4](./data-formats.md#als-d4-正規表現エンジン) | 正規表現エンジン | — |
| [ALS-D5](./data-formats.md#als-d5-半精度浮動小数のデコード) | 半精度浮動小数のデコード | — |
| [ALS-D6](./data-formats.md#als-d6-codec-と-json-デコード) | Codec と JSON デコード | — |
| [ALS-D7](./data-formats.md#als-d7-バイト列ブリッジ) | バイト列ブリッジ | — |
| [ALS-D8](./data-formats.md#als-d8-toml-文書の読み込み) | TOML 文書の読み込み | — |
| [ALS-D9](./data-formats.md#als-d9-webassembly-バイナリの表面の読み取り) | WebAssembly バイナリの表面の読み取り | — |
| [ALS-D10](./data-formats.md#als-d10-json-schema-による検査) | JSON Schema による検査 | C-488 |

## deterministic-time.md — 5 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-DT1](./deterministic-time.md#als-dt1-時間構築子と代数) | 時間構築子と代数 | — |
| [ALS-DT2](./deterministic-time.md#als-dt2-決定的予算（fanbounded）) | 決定的予算（fan.bounded） | — |
| [ALS-DT3](./deterministic-time.md#als-dt3-決定的-race（fanmin）) | 決定的 race（fan.min） | — |
| [ALS-DT4](./deterministic-time.md#als-dt4-settle-の-tuple-契約) | settle の tuple 契約 | — |
| [ALS-DT5](./deterministic-time.md#als-dt5-壁時計期限（fantimeout、oracle-層）) | 壁時計期限（fan.timeout、oracle 層） | — |

## expressions.md — 39 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-E1](./expressions.md#als-e1-整数リテラルexprkindint) | 整数リテラル(`ExprKind::Int`) | — |
| [ALS-E2](./expressions.md#als-e2-真偽リテラルexprkindbool) | 真偽リテラル(`ExprKind::Bool`) | — |
| [ALS-E4](./expressions.md#als-e4-ユニットリテラルexprkindunit) | ユニットリテラル(`ExprKind::Unit`) | — |
| [ALS-E6](./expressions.md#als-e6-括弧式exprkindparen) | 括弧式(`ExprKind::Paren`) | — |
| [ALS-E7](./expressions.md#als-e7-単項演算子exprkindunary) | 単項演算子(`ExprKind::Unary`) | — |
| [ALS-E8](./expressions.md#als-e8-タプルexprkindtuple--exprkindtupleindex) | タプル(`ExprKind::Tuple` / `ExprKind::TupleIndex`) | — |
| [ALS-E9](./expressions.md#als-e9-optionresult-コンストラクタexprkindsome--exprkindnone--exprkindok--exprkinderr) | Option/Result コンストラクタ(`ExprKind::Some` / `ExprKind::None` / `ExprKind::Ok` / `ExprKind::Err`) | — |
| [ALS-E10](./expressions.md#als-e10-レンジ式exprkindrange) | レンジ式(`ExprKind::Range`) | — |
| [ALS-E11](./expressions.md#als-e11-リストリテラルと索引exprkindlist--exprkindindexaccess) | リストリテラルと索引(`ExprKind::List` / `ExprKind::IndexAccess`) | — |
| [ALS-E12](./expressions.md#als-e12-マップリテラルexprkindmapliteral--exprkindemptymap) | マップリテラル(`ExprKind::MapLiteral` / `ExprKind::EmptyMap`) | — |
| [ALS-ST1](./expressions.md#als-st1-束縛文stmtlet--stmtvar--stmtassign) | 束縛文(`Stmt::Let` / `Stmt::Var` / `Stmt::Assign`) | — |
| [ALS-E13](./expressions.md#als-e13-条件式exprkindif) | 条件式(`ExprKind::If`) | — |
| [ALS-E14](./expressions.md#als-e14-ブロック式exprkindblock) | ブロック式(`ExprKind::Block`) | — |
| [ALS-E15](./expressions.md#als-e15-while-文exprkindwhile) | while 文(`ExprKind::While`) | — |
| [ALS-E16](./expressions.md#als-e16-文字列補間exprkindinterpolatedstring) | 文字列補間(`ExprKind::InterpolatedString`) | — |
| [ALS-E17](./expressions.md#als-e17-識別子exprkindident) | 識別子(`ExprKind::Ident`) | — |
| [ALS-E18](./expressions.md#als-e18-match-式exprkindmatch) | match 式(`ExprKind::Match`) | — |
| [ALS-E19](./expressions.md#als-e19-for-in-文exprkindforin) | for-in 文(`ExprKind::ForIn`) | — |
| [ALS-ST2](./expressions.md#als-st2-分解束縛stmtletdestructure) | 分解束縛(`Stmt::LetDestructure`) | — |
| [ALS-E20](./expressions.md#als-e20-パイプと合成exprkindpipe--exprkindcompose) | パイプと合成(`ExprKind::Pipe` / `ExprKind::Compose`) | — |
| [ALS-E21](./expressions.md#als-e21-if-letexprkindiflet) | if let(`ExprKind::IfLet`) | — |
| [ALS-ST3](./expressions.md#als-st3-式文とコメントstmtexpr--stmtcomment) | 式文とコメント(`Stmt::Expr` / `Stmt::Comment`) | — |
| [ALS-ST4](./expressions.md#als-st4-場所代入stmtindexassign--stmtfieldassign) | 場所代入(`Stmt::IndexAssign` / `Stmt::FieldAssign`) | — |
| [ALS-E22](./expressions.md#als-e22-型注釈式exprkindtypeascription) | 型注釈式(`ExprKind::TypeAscription`) | — |
| [ALS-E23](./expressions.md#als-e23-レコードexprkindrecord--exprkindspreadrecord--exprkindmember) | レコード(`ExprKind::Record` / `ExprKind::SpreadRecord` / `ExprKind::Member`) | — |
| [ALS-E24](./expressions.md#als-e24-break-と-continueexprkindbreak--exprkindcontinue) | break と continue(`ExprKind::Break` / `ExprKind::Continue`) | — |
| [ALS-E25](./expressions.md#als-e25-エラー演算子exprkindunwrap--exprkindtooption--exprkindunwrapor--exprkindtry) | エラー演算子(`ExprKind::Unwrap` / `ExprKind::ToOption` / `ExprKind::UnwrapOr` / `ExprKind::Try`) | — |
| [ALS-E26](./expressions.md#als-e26-呼び出しとラムダexprkindcall--exprkindlambda) | 呼び出しとラムダ(`ExprKind::Call` / `ExprKind::Lambda`) | — |
| [ALS-E27](./expressions.md#als-e27-コンストラクタ参照exprkindtypename) | コンストラクタ参照(`ExprKind::TypeName`) | — |
| [ALS-DL1](./expressions.md#als-dl1-宣言declmodule--declimport--decltype--declfn--decltoplet--declprotocol--decltest--decltestwheredef) | 宣言(`Decl::Module` / `Decl::Import` / `Decl::Type` / `Decl::Fn` / `Decl::TopLet` / `Decl::Protocol` / `Decl::Test` / `Decl::TestWhereDef`) | — |
| [ALS-E3](./expressions.md#als-e3-浮動小数点リテラルexprkindfloat—-部分節) | 浮動小数点リテラル(`ExprKind::Float`)— 部分節 | — |
| [ALS-E5](./expressions.md#als-e5-文字列リテラルexprkindstring—-部分節) | 文字列リテラル(`ExprKind::String`)— 部分節 | — |
| [ALS-DL2](./expressions.md#als-dl2-回復ノードexprkinderror--stmterror) | 回復ノード(`ExprKind::Error` / `Stmt::Error`) | — |
| [ALS-E28](./expressions.md#als-e28-オプショナルチェーンexprkindoptionalchain) | オプショナルチェーン(`ExprKind::OptionalChain`) | — |
| [ALS-ST5](./expressions.md#als-st5-guard-文stmtguard) | guard 文(`Stmt::Guard`) | — |
| [ALS-ST6](./expressions.md#als-st6-guard-let-文stmtguardlet) | guard let 文(`Stmt::GuardLet`) | — |
| [ALS-E29](./expressions.md#als-e29-二項演算子exprkindbinary) | 二項演算子(`ExprKind::Binary`) | — |
| [ALS-E30](./expressions.md#als-e30-ホールと未実装マーカーexprkindhole--todo--placeholder) | ホールと未実装マーカー(`ExprKind::Hole` / `Todo` / `Placeholder`) | — |
| [ALS-E31](./expressions.md#als-e31-スコープ付き領域exprkindscoped--scoped-fn) | スコープ付き領域(`ExprKind::Scoped` / `scoped fn`) | — |

## implementation.md — 5 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-I1](./implementation.md#als-i1-参照カウント規律（perceus）) | 参照カウント規律（Perceus） | — |
| [ALS-I2](./implementation.md#als-i2-コンパイラの決定性と資源) | コンパイラの決定性と資源 | — |
| [ALS-I3](./implementation.md#als-i3-v1-lowering-エッジの等価証拠) | v1 lowering エッジの等価証拠 | — |
| [ALS-I4](./implementation.md#als-i4-コンパイルコストの予算) | コンパイルコストの予算 | — |
| [ALS-I5](./implementation.md#als-i5-不完全な証明書のビルドは既定で拒否される) | 不完全な証明書のビルドは既定で拒否される | — |

## runtime.md — 1 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-R24](./runtime.md#als-r24-ネイティブだけのプロセス操作) | ネイティブだけのプロセス操作 | C-490 |

## semantics.md — 15 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-M1](./semantics.md#als-m1-パターンマッチの束縛規範) | パターンマッチの束縛規範 | — |
| [ALS-M2](./semantics.md#als-m2-レコード意味論) | レコード意味論 | — |
| [ALS-M3](./semantics.md#als-m3-変種型（adt）) | 変種型（ADT） | — |
| [ALS-M4](./semantics.md#als-m4-effect-fn-の脱糖規範) | effect fn の脱糖規範 | — |
| [ALS-M5](./semantics.md#als-m5-ジェネリクスと推論) | ジェネリクスと推論 | — |
| [ALS-M6](./semantics.md#als-m6-蓄積ループの規範) | 蓄積ループの規範 | — |
| [ALS-M7](./semantics.md#als-m7-識別子の独立性) | 識別子の独立性 | — |
| [ALS-M8](./semantics.md#als-m8-演算子の全域規範) | 演算子の全域規範 | — |
| [ALS-M9](./semantics.md#als-m9-静的検査（unit-変異子）) | 静的検査（Unit 変異子） | — |
| [ALS-M10](./semantics.md#als-m10-分岐からの-heap-束縛) | 分岐からの heap 束縛 | — |
| [ALS-M11](./semantics.md#als-m11-unwrap-の脱糖) | unwrap の脱糖 | — |
| [ALS-M12](./semantics.md#als-m12-heap-要素リスト操作の一般性) | heap 要素リスト操作の一般性 | — |
| [ALS-M13](./semantics.md#als-m13-mut-パラメータの-in-place-変異) | mut パラメータの in-place 変異 | — |
| [ALS-M14](./semantics.md#als-m14-整数リテラルの型域（静的規範）) | 整数リテラルの型域（静的規範） | — |
| [ALS-M15](./semantics.md#als-m15-effect-fn-型スロット) | effect fn 型スロット | — |

## strings.md — 6 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-S1](./strings.md#als-s1-コードポイント意味論) | コードポイント意味論 | — |
| [ALS-S2](./strings.md#als-s2-空パターンの検索規則) | 空パターンの検索規則 | — |
| [ALS-S3](./strings.md#als-s3-文字種述語) | 文字種述語 | — |
| [ALS-S4](./strings.md#als-s4-バイト列との相互変換) | バイト列との相互変換 | — |
| [ALS-S5](./strings.md#als-s5-split-の区切り規範) | split の区切り規範 | — |
| [ALS-S6](./strings.md#als-s6-規模不変性) | 規模不変性 | — |

## text-and-numbers.md — 32 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-T1](./text-and-numbers.md#als-t1-stringtrim) | `string.trim` | — |
| [ALS-T2](./text-and-numbers.md#als-t2-floatparse) | `float.parse` | — |
| [ALS-T3](./text-and-numbers.md#als-t3-jsonparse) | `json.parse` | — |
| [ALS-T4](./text-and-numbers.md#als-t4-listchunk--listwindow) | `list.chunk` / `list.window` | — |
| [ALS-T5](./text-and-numbers.md#als-t5-stringto_upper--stringto_lower) | `string.to_upper` / `string.to_lower` | — |
| [ALS-T6](./text-and-numbers.md#als-t6-整数演算の終了規約（termination-convention）) | 整数演算の終了規約（termination convention） | — |
| [ALS-T7](./text-and-numbers.md#als-t7-トップレベル-let-の評価時機) | トップレベル let の評価時機 | — |
| [ALS-T8](./text-and-numbers.md#als-t8-整数パースの文法とエラー規範) | 整数パースの文法とエラー規範 | — |
| [ALS-T9](./text-and-numbers.md#als-t9-固定小数表示) | 固定小数表示 | — |
| [ALS-T10](./text-and-numbers.md#als-t10-数学関数の決定性) | 数学関数の決定性 | — |
| [ALS-T11](./text-and-numbers.md#als-t11-バイナリテキスト符号化) | バイナリテキスト符号化 | — |
| [ALS-T12](./text-and-numbers.md#als-t12-非-abort-整数除算の一致) | 非 abort 整数除算の一致 | — |
| [ALS-T13](./text-and-numbers.md#als-t13-浮動小数の文字列化) | 浮動小数の文字列化 | — |
| [ALS-T14](./text-and-numbers.md#als-t14-64-bit-レジスタと-wrap-のマスク飽和) | 64 bit レジスタと wrap のマスク飽和 | — |
| [ALS-T15](./text-and-numbers.md#als-t15-符号と-minmax-の-nan-規則) | 符号と min/max の NaN 規則 | — |
| [ALS-T16](./text-and-numbers.md#als-t16-個数・添字の-i64-クランプ) | 個数・添字の i64 クランプ | — |
| [ALS-T17](./text-and-numbers.md#als-t17-datetimeformat-の指定子置換) | datetime.format の指定子置換 | — |
| [ALS-T18](./text-and-numbers.md#als-t18-assert-の-abort-形（非-test-位置）) | assert の abort 形（非 test 位置） | — |
| [ALS-T19](./text-and-numbers.md#als-t19-数値決定性ファミリー) | 数値決定性ファミリー | — |
| [ALS-T20](./text-and-numbers.md#als-t20-丸めと縮約の禁止) | 丸めと縮約の禁止 | — |
| [ALS-T21](./text-and-numbers.md#als-t21-非正規数の保存) | 非正規数の保存 | — |
| [ALS-T22](./text-and-numbers.md#als-t22-超越関数の誤差上限) | 超越関数の誤差上限 | — |
| [ALS-T23](./text-and-numbers.md#als-t23-符号付きゼロ) | 符号付きゼロ | — |
| [ALS-T24](./text-and-numbers.md#als-t24-float-→-int-変換) | Float → Int 変換 | — |
| [ALS-T25](./text-and-numbers.md#als-t25-matrix-の超越計算と積の順序) | matrix の超越計算と積の順序 | — |
| [ALS-T26](./text-and-numbers.md#als-t26-datetime-の暦フィールドと-parse_iso-の文法) | datetime の暦フィールドと parse_iso の文法 | — |
| [ALS-T27](./text-and-numbers.md#als-t27-urlparse-の-authority-規範) | url.parse の authority 規範 | — |
| [ALS-T28](./text-and-numbers.md#als-t28-float32-演算の-binary32-丸め) | Float32 演算の binary32 丸め | — |
| [ALS-T29](./text-and-numbers.md#als-t29-float32-の表示) | Float32 の表示 | — |
| [ALS-T30](./text-and-numbers.md#als-t30-testingassert_aborts-—-子で走る-abort-表明) | testing.assert_aborts — 子で走る abort 表明 | — |
| [ALS-T31](./text-and-numbers.md#als-t31-hmac-と定数時間比較) | HMAC と定数時間比較 | — |
| [ALS-T32](./text-and-numbers.md#als-t32-ip-アドレスの範囲) | IP アドレスの範囲 | C-489 |

136 sections across 11 chapters.

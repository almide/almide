# ALS — Section Index

> Auto-generated from the chapter files and [the contract ledger](../../contracts/contracts.toml).
> Run `bash docs/specs/als/generate-readme.sh > docs/specs/als/README.md` to update.

## bounded.md — 12 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-B1](./bounded.md#als-b1-bounded-属性と有界プロファイル) | `@bounded` 属性と有界プロファイル | C-308 |
| [ALS-B2](./bounded.md#als-b2-サブセットであって方言ではない) | サブセットであって方言ではない | C-309 |
| [ALS-B3](./bounded.md#als-b3-回数付きループのみ) | 回数付きループのみ | C-310 |
| [ALS-B4](./bounded.md#als-b4-ループ内確保の禁止) | ループ内確保の禁止 | C-311 |
| [ALS-B5](./bounded.md#als-b5-break--continue-の禁止) | `break` / `continue` の禁止 | C-312 |
| [ALS-B6](./bounded.md#als-b6-再帰の禁止-—-呼び出しグラフの非循環) | 再帰の禁止 — 呼び出しグラフの非循環 | C-313 |
| [ALS-B7](./bounded.md#als-b7-呼び出し閉包-—-呼べるもの) | 呼び出し閉包 — 呼べるもの | C-314 |
| [ALS-B8](./bounded.md#als-b8-実行時長のヒープ構築の禁止) | 実行時長のヒープ構築の禁止 | C-315 |
| [ALS-B9](./bounded.md#als-b9-効果と-capability) | 効果と capability | C-316 |
| [ALS-B10](./bounded.md#als-b10-浮動小数演算の禁止（暫定）) | 浮動小数演算の禁止（暫定） | C-317 |
| [ALS-B11](./bounded.md#als-b11-早期脱出の制限) | 早期脱出の制限 | C-318 |
| [ALS-B12](./bounded.md#als-b12-md5・sha-1-は-stdlib-にない) | MD5・SHA-1 は stdlib にない | C-424 |

## collections.md — 11 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-C1](./collections.md#als-c1-map-の順序規範) | Map の順序規範 | C-013, C-380 |
| [ALS-C2](./collections.md#als-c2-set-の順序規範) | Set の順序規範 | C-014 |
| [ALS-C3](./collections.md#als-c3-構造的等価) | 構造的等価 | C-015, C-124, C-185, C-426 |
| [ALS-C4](./collections.md#als-c4-範囲外アクセスの縮退規則) | 範囲外アクセスの縮退規則 | C-034, C-354 |
| [ALS-C5](./collections.md#als-c5-値意味論（copy-on-write）) | 値意味論（copy-on-write） | C-033, C-125, C-131, C-150, C-213, C-337, C-340, C-342, C-343, C-344, C-345, C-346 |
| [ALS-C6](./collections.md#als-c6-型変換コンビネータ) | 型変換コンビネータ | C-039 |
| [ALS-C7](./collections.md#als-c7-レコード・変種・パターンマッチ) | レコード・変種・パターンマッチ | C-036, C-224, C-226 |
| [ALS-C8](./collections.md#als-c8-幅指定整数フィールド) | 幅指定整数フィールド | C-038 |
| [ALS-C9](./collections.md#als-c9-順序系コンビネータの全域性) | 順序系コンビネータの全域性 | C-053, C-055, C-276, C-456 |
| [ALS-C10](./collections.md#als-c10-空コレクションの型要件（静的規範）) | 空コレクションの型要件（静的規範） | C-052, C-058, C-277 |
| [ALS-C11](./collections.md#als-c11-コレクションのキー等価) | コレクションのキー等価 | C-466 |

## data-formats.md — 10 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-D1](./data-formats.md#als-d1-json-パス操作) | JSON パス操作 | C-031, C-433 |
| [ALS-D2](./data-formats.md#als-d2-value-の-json-テキスト表現) | Value の JSON テキスト表現 | C-060, C-356 |
| [ALS-D3](./data-formats.md#als-d3-異種ネスト文書の走査) | 異種ネスト文書の走査 | C-063 |
| [ALS-D4](./data-formats.md#als-d4-正規表現エンジン) | 正規表現エンジン | C-032, C-160, C-285, C-347, C-395 |
| [ALS-D5](./data-formats.md#als-d5-半精度浮動小数のデコード) | 半精度浮動小数のデコード | C-037 |
| [ALS-D6](./data-formats.md#als-d6-codec-と-json-デコード) | Codec と JSON デコード | C-084, C-085, C-095, C-098, C-103, C-209, C-211, C-216, C-217, C-357, C-427, C-428, C-429, C-435 |
| [ALS-D7](./data-formats.md#als-d7-バイト列ブリッジ) | バイト列ブリッジ | C-062, C-090, C-376, C-446, C-451, C-452, C-453, C-454, C-461 |
| [ALS-D8](./data-formats.md#als-d8-toml-文書の読み込み) | TOML 文書の読み込み | C-486 |
| [ALS-D9](./data-formats.md#als-d9-webassembly-バイナリの表面の読み取り) | WebAssembly バイナリの表面の読み取り | C-487 |
| [ALS-D10](./data-formats.md#als-d10-json-schema-による検査（削除）) | JSON Schema による検査（削除） | C-488 |

## deterministic-time.md — 6 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-DT1](./deterministic-time.md#als-dt1-時間構築子と代数) | 時間構築子と代数 | C-202, C-203 |
| [ALS-DT2](./deterministic-time.md#als-dt2-決定的予算（fanbounded）) | 決定的予算（fan.bounded） | C-204, C-207, C-320 |
| [ALS-DT3](./deterministic-time.md#als-dt3-決定的-race（fanmin）) | 決定的 race（fan.min） | C-205 |
| [ALS-DT4](./deterministic-time.md#als-dt4-settle-の-tuple-契約) | settle の tuple 契約 | C-206 |
| [ALS-DT5](./deterministic-time.md#als-dt5-壁時計期限（fantimeout、oracle-層）) | 壁時計期限（fan.timeout、oracle 層） | C-208 |
| [ALS-DT6](./deterministic-time.md#als-dt6-最初に成功した-arm（fanmin、duration-時計）) | 最初に成功した arm（fan.min、duration 時計） | C-501 |

## expressions.md — 39 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-E1](./expressions.md#als-e1-整数リテラルexprkindint) | 整数リテラル(`ExprKind::Int`) | C-231 |
| [ALS-E2](./expressions.md#als-e2-真偽リテラルexprkindbool) | 真偽リテラル(`ExprKind::Bool`) | C-232 |
| [ALS-E4](./expressions.md#als-e4-ユニットリテラルexprkindunit) | ユニットリテラル(`ExprKind::Unit`) | C-233 |
| [ALS-E6](./expressions.md#als-e6-括弧式exprkindparen) | 括弧式(`ExprKind::Paren`) | C-234 |
| [ALS-E7](./expressions.md#als-e7-単項演算子exprkindunary) | 単項演算子(`ExprKind::Unary`) | C-235 |
| [ALS-E8](./expressions.md#als-e8-タプルexprkindtuple--exprkindtupleindex) | タプル(`ExprKind::Tuple` / `ExprKind::TupleIndex`) | C-236 |
| [ALS-E9](./expressions.md#als-e9-optionresult-コンストラクタexprkindsome--exprkindnone--exprkindok--exprkinderr) | Option/Result コンストラクタ(`ExprKind::Some` / `ExprKind::None` / `ExprKind::Ok` / `ExprKind::Err`) | C-237, C-286 |
| [ALS-E10](./expressions.md#als-e10-レンジ式exprkindrange) | レンジ式(`ExprKind::Range`) | C-238 |
| [ALS-E11](./expressions.md#als-e11-リストリテラルと索引exprkindlist--exprkindindexaccess) | リストリテラルと索引(`ExprKind::List` / `ExprKind::IndexAccess`) | C-239 |
| [ALS-E12](./expressions.md#als-e12-マップリテラルexprkindmapliteral--exprkindemptymap) | マップリテラル(`ExprKind::MapLiteral` / `ExprKind::EmptyMap`) | C-240 |
| [ALS-ST1](./expressions.md#als-st1-束縛文stmtlet--stmtvar--stmtassign) | 束縛文(`Stmt::Let` / `Stmt::Var` / `Stmt::Assign`) | C-241 |
| [ALS-E13](./expressions.md#als-e13-条件式exprkindif) | 条件式(`ExprKind::If`) | C-242 |
| [ALS-E14](./expressions.md#als-e14-ブロック式exprkindblock) | ブロック式(`ExprKind::Block`) | C-243 |
| [ALS-E15](./expressions.md#als-e15-while-文exprkindwhile) | while 文(`ExprKind::While`) | C-244 |
| [ALS-E16](./expressions.md#als-e16-文字列補間exprkindinterpolatedstring) | 文字列補間(`ExprKind::InterpolatedString`) | C-245, C-425, C-444 |
| [ALS-E17](./expressions.md#als-e17-識別子exprkindident) | 識別子(`ExprKind::Ident`) | C-246, C-387 |
| [ALS-E18](./expressions.md#als-e18-match-式exprkindmatch) | match 式(`ExprKind::Match`) | C-247, C-281, C-323, C-332, C-333, C-352 |
| [ALS-E19](./expressions.md#als-e19-for-in-文exprkindforin) | for-in 文(`ExprKind::ForIn`) | C-248, C-279 |
| [ALS-ST2](./expressions.md#als-st2-分解束縛stmtletdestructure) | 分解束縛(`Stmt::LetDestructure`) | C-249, C-373 |
| [ALS-E20](./expressions.md#als-e20-パイプと合成exprkindpipe--exprkindcompose) | パイプと合成(`ExprKind::Pipe` / `ExprKind::Compose`) | C-250 |
| [ALS-E21](./expressions.md#als-e21-if-letexprkindiflet) | if let(`ExprKind::IfLet`) | C-251 |
| [ALS-ST3](./expressions.md#als-st3-式文とコメントstmtexpr--stmtcomment) | 式文とコメント(`Stmt::Expr` / `Stmt::Comment`) | C-252, C-280 |
| [ALS-ST4](./expressions.md#als-st4-場所代入stmtindexassign--stmtfieldassign) | 場所代入(`Stmt::IndexAssign` / `Stmt::FieldAssign`) | C-253 |
| [ALS-E22](./expressions.md#als-e22-型注釈式exprkindtypeascription) | 型注釈式(`ExprKind::TypeAscription`) | C-254 |
| [ALS-E23](./expressions.md#als-e23-レコードexprkindrecord--exprkindspreadrecord--exprkindmember) | レコード(`ExprKind::Record` / `ExprKind::SpreadRecord` / `ExprKind::Member`) | C-255 |
| [ALS-E24](./expressions.md#als-e24-break-と-continueexprkindbreak--exprkindcontinue) | break と continue(`ExprKind::Break` / `ExprKind::Continue`) | C-256 |
| [ALS-E25](./expressions.md#als-e25-エラー演算子exprkindunwrap--exprkindtooption--exprkindunwrapor--exprkindtry) | エラー演算子(`ExprKind::Unwrap` / `ExprKind::ToOption` / `ExprKind::UnwrapOr` / `ExprKind::Try`) | C-257, C-271 |
| [ALS-E26](./expressions.md#als-e26-呼び出しとラムダexprkindcall--exprkindlambda) | 呼び出しとラムダ(`ExprKind::Call` / `ExprKind::Lambda`) | C-258, C-388 |
| [ALS-E27](./expressions.md#als-e27-コンストラクタ参照exprkindtypename) | コンストラクタ参照(`ExprKind::TypeName`) | C-259, C-322 |
| [ALS-DL1](./expressions.md#als-dl1-宣言declmodule--declimport--decltype--declfn--decltoplet--declprotocol--decltest--decltestwheredef) | 宣言(`Decl::Module` / `Decl::Import` / `Decl::Type` / `Decl::Fn` / `Decl::TopLet` / `Decl::Protocol` / `Decl::Test` / `Decl::TestWhereDef`) | C-260, C-430, C-458 |
| [ALS-E3](./expressions.md#als-e3-浮動小数点リテラルexprkindfloat—-部分節) | 浮動小数点リテラル(`ExprKind::Float`)— 部分節 | C-182, C-261 |
| [ALS-E5](./expressions.md#als-e5-文字列リテラルexprkindstring—-部分節) | 文字列リテラル(`ExprKind::String`)— 部分節 | C-262 |
| [ALS-DL2](./expressions.md#als-dl2-回復ノードexprkinderror--stmterror) | 回復ノード(`ExprKind::Error` / `Stmt::Error`) | C-263 |
| [ALS-E28](./expressions.md#als-e28-オプショナルチェーンexprkindoptionalchain) | オプショナルチェーン(`ExprKind::OptionalChain`) | C-264 |
| [ALS-ST5](./expressions.md#als-st5-guard-文stmtguard) | guard 文(`Stmt::Guard`) | C-265 |
| [ALS-ST6](./expressions.md#als-st6-guard-let-文stmtguardlet) | guard let 文(`Stmt::GuardLet`) | C-266 |
| [ALS-E29](./expressions.md#als-e29-二項演算子exprkindbinary) | 二項演算子(`ExprKind::Binary`) | C-267 |
| [ALS-E30](./expressions.md#als-e30-ホールと未実装マーカーexprkindhole--todo--placeholder) | ホールと未実装マーカー(`ExprKind::Hole` / `Todo` / `Placeholder`) | C-268 |
| [ALS-E31](./expressions.md#als-e31-スコープ付き領域exprkindscoped--scoped-fn) | スコープ付き領域(`ExprKind::Scoped` / `scoped fn`) | C-362, C-363, C-364 |

## implementation.md — 5 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-I1](./implementation.md#als-i1-参照カウント規律（perceus）) | 参照カウント規律（Perceus） | C-041, C-066, C-071, C-086, C-121, C-122, C-130, C-149, C-146, C-159, C-319, C-334 |
| [ALS-I2](./implementation.md#als-i2-コンパイラの決定性と資源) | コンパイラの決定性と資源 | C-040, C-059 |
| [ALS-I3](./implementation.md#als-i3-v1-lowering-エッジの等価証拠) | v1 lowering エッジの等価証拠 | C-075, C-107, C-109, C-116, C-120, C-138, C-152, C-143, C-144, C-139, C-156, C-157, C-158, C-212, C-336 |
| [ALS-I4](./implementation.md#als-i4-コンパイルコストの予算) | コンパイルコストの予算 | C-440 |
| [ALS-I5](./implementation.md#als-i5-不完全な証明書のビルドは既定で拒否される) | 不完全な証明書のビルドは既定で拒否される | C-462, C-463, C-464 |

## runtime.md — 29 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-R1](./runtime.md#als-r1-effect-main-のエラー終了形) | effect-main のエラー終了形 | C-035 |
| [ALS-R2](./runtime.md#als-r2-補間の表示形) | 補間の表示形 | C-008, C-009, C-010, C-011, C-222, C-457 |
| [ALS-R3](./runtime.md#als-r3-fan-並行コンビネータの決定性) | fan 並行コンビネータの決定性 | C-004, C-005, C-006, C-199, C-321, C-349, C-386 |
| [ALS-R4](./runtime.md#als-r4-非有限浮動小数の定数表示) | 非有限浮動小数の定数表示 | C-012 |
| [ALS-R5](./runtime.md#als-r5-プロセス環境) | プロセス環境 | C-096, C-112, C-118, C-133, C-189, C-214, C-215, C-290, C-327, C-330, C-328, C-329, C-331, C-366, C-367, C-370, C-374, C-375, C-377, C-378, C-379, C-382, C-383, C-385, C-389, C-390, C-394, C-404, C-405, C-407, C-408, C-409, C-415, C-416, C-417, C-418, C-420, C-421, C-431, C-434, C-437, C-438, C-439, C-441, C-442, C-443, C-445, C-447, C-448, C-449, C-455, C-459, C-474, C-475, C-491, C-492, C-499 |
| [ALS-R6](./runtime.md#als-r6-ファイルシステムのパス解決) | ファイルシステムのパス解決 | C-042, C-137, C-220, C-225, C-227, C-228, C-229, C-230, C-270, C-272, C-273, C-278, C-282, C-283, C-284, C-392, C-393, C-396, C-397, C-398, C-450, C-460 |
| [ALS-R7](./runtime.md#als-r7-ストリーミング行走査の可謬コールバック) | ストリーミング行走査の可謬コールバック | C-274, C-335 |
| [ALS-R8](./runtime.md#als-r8-http-レスポンスヘッダの規範) | HTTP レスポンスヘッダの規範 | C-275, C-368, C-406, C-432, C-436, C-465 |
| [ALS-R9](./runtime.md#als-r9-プロセス終了コードの値域) | プロセス終了コードの値域 | C-350, C-351 |
| [ALS-R10](./runtime.md#als-r10-キー・バリューの置き場（kv）) | キー・バリューの置き場（kv） | C-467, C-472, C-473 |
| [ALS-R11](./runtime.md#als-r11-置き場の上限と期限) | 置き場の上限と期限 | C-468 |
| [ALS-R12](./runtime.md#als-r12-置き場の名前と持ち主) | 置き場の名前と持ち主 | C-469 |
| [ALS-R13](./runtime.md#als-r13-読んだキーの上書き) | 読んだキーの上書き | C-470 |
| [ALS-R14](./runtime.md#als-r14-秘密の値の置き場) | 秘密の値の置き場 | C-471 |
| [ALS-R15](./runtime.md#als-r15-依存パッケージごとの許可) | 依存パッケージごとの許可 | C-476 |
| [ALS-R16](./runtime.md#als-r16-テストだけが届くものの許可) | テストだけが届くものの許可 | C-477 |
| [ALS-R17](./runtime.md#als-r17-許可を書くコマンド) | 許可を書くコマンド | C-478 |
| [ALS-R18](./runtime.md#als-r18-許可の場所) | 許可の場所 | C-479, C-480 |
| [ALS-R19](./runtime.md#als-r19-場所の例外) | 場所の例外 | C-481 |
| [ALS-R20](./runtime.md#als-r20-置き場の一覧) | 置き場の一覧 | C-482 |
| [ALS-R21](./runtime.md#als-r21-ほかのホスト向けに作った-wasm-モジュールの場所) | ほかのホスト向けに作った wasm モジュールの場所 | C-483 |
| [ALS-R22](./runtime.md#als-r22-permissions-を書かないプロジェクト) | `[permissions]` を書かないプロジェクト | C-484 |
| [ALS-R23](./runtime.md#als-r23-許可は届くものとちょうど同じ) | 許可は届くものとちょうど同じ | C-485 |
| [ALS-R24](./runtime.md#als-r24-ネイティブだけのプロセス操作) | ネイティブだけのプロセス操作 | C-490 |
| [ALS-R25](./runtime.md#als-r25-linux-の最初のプロセス（削除）) | Linux の最初のプロセス（削除） | C-493 |
| [ALS-R26](./runtime.md#als-r26-linux-のマウントとネットワークのインターフェース（削除）) | Linux のマウントとネットワークのインターフェース（削除） | C-494 |
| [ALS-R27](./runtime.md#als-r27-wasmhost-のゲストの通信（削除）) | wasmhost のゲストの通信（削除） | C-495, C-496 |
| [ALS-R28](./runtime.md#als-r28-wasmhost-の用意したゲスト（削除）) | wasmhost の用意したゲスト（削除） | C-497 |
| [ALS-R29](./runtime.md#als-r29-wasmhost-のコンポーネントの公開（削除）) | wasmhost のコンポーネントの公開（削除） | C-498 |

## semantics.md — 15 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-M1](./semantics.md#als-m1-パターンマッチの束縛規範) | パターンマッチの束縛規範 | C-044, C-070, C-073, C-091, C-113, C-114, C-201, C-269 |
| [ALS-M2](./semantics.md#als-m2-レコード意味論) | レコード意味論 | C-046, C-072, C-078, C-092, C-123 |
| [ALS-M3](./semantics.md#als-m3-変種型（adt）) | 変種型（ADT） | C-043, C-076, C-079, C-093 |
| [ALS-M4](./semantics.md#als-m4-effect-fn-の脱糖規範) | effect fn の脱糖規範 | C-064, C-068, C-069, C-119, C-135, C-183, C-186, C-187, C-188, C-190, C-191, C-192, C-193, C-194, C-195, C-292, C-293, C-295, C-296, C-297 |
| [ALS-M5](./semantics.md#als-m5-ジェネリクスと推論) | ジェネリクスと推論 | C-080, C-081, C-082, C-089, C-094, C-097, C-126, C-127, C-151, C-145, C-142, C-176, C-178, C-365 |
| [ALS-M6](./semantics.md#als-m6-蓄積ループの規範) | 蓄積ループの規範 | C-102, C-104, C-105, C-117, C-174, C-177 |
| [ALS-M7](./semantics.md#als-m7-識別子の独立性) | 識別子の独立性 | C-088, C-175 |
| [ALS-M8](./semantics.md#als-m8-演算子の全域規範) | 演算子の全域規範 | C-083, C-099, C-167, C-170, C-181 |
| [ALS-M9](./semantics.md#als-m9-静的検査（unit-変異子）) | 静的検査（Unit 変異子） | C-057 |
| [ALS-M10](./semantics.md#als-m10-分岐からの-heap-束縛) | 分岐からの heap 束縛 | C-106, C-115, C-163, C-165, C-166, C-287, C-288, C-289, C-291 |
| [ALS-M11](./semantics.md#als-m11-unwrap-の脱糖) | unwrap の脱糖 | C-108, C-369 |
| [ALS-M12](./semantics.md#als-m12-heap-要素リスト操作の一般性) | heap 要素リスト操作の一般性 | C-045, C-100, C-101, C-147, C-148, C-141, C-164, C-168, C-172, C-218 |
| [ALS-M13](./semantics.md#als-m13-mut-パラメータの-in-place-変異) | mut パラメータの in-place 変異 | C-061, C-110, C-132, C-136, C-324, C-325, C-326 |
| [ALS-M14](./semantics.md#als-m14-整数リテラルの型域（静的規範）) | 整数リテラルの型域（静的規範） | C-173, C-179, C-180 |
| [ALS-M15](./semantics.md#als-m15-effect-fn-型スロット) | effect fn 型スロット | C-221 |

## strings.md — 6 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-S1](./strings.md#als-s1-コードポイント意味論) | コードポイント意味論 | C-016, C-065 |
| [ALS-S2](./strings.md#als-s2-空パターンの検索規則) | 空パターンの検索規則 | C-017 |
| [ALS-S3](./strings.md#als-s3-文字種述語) | 文字種述語 | C-018, C-019 |
| [ALS-S4](./strings.md#als-s4-バイト列との相互変換) | バイト列との相互変換 | C-022, C-348 |
| [ALS-S5](./strings.md#als-s5-split-の区切り規範) | split の区切り規範 | C-050 |
| [ALS-S6](./strings.md#als-s6-規模不変性) | 規模不変性 | C-074 |

## text-and-numbers.md — 32 section(s)

| ID | Section | Contracts |
|----|---------|-----------|
| [ALS-T1](./text-and-numbers.md#als-t1-stringtrim) | `string.trim` | C-021, C-294 |
| [ALS-T2](./text-and-numbers.md#als-t2-floatparse) | `float.parse` | C-024, C-210, C-300, C-301, C-413 |
| [ALS-T3](./text-and-numbers.md#als-t3-jsonparse) | `json.parse` | C-087, C-298, C-299, C-391, C-400, C-401 |
| [ALS-T4](./text-and-numbers.md#als-t4-listchunk--listwindow) | `list.chunk` / `list.window` | C-129, C-171 |
| [ALS-T5](./text-and-numbers.md#als-t5-stringto_upper--stringto_lower) | `string.to_upper` / `string.to_lower` | C-020, C-162, C-399, C-412 |
| [ALS-T6](./text-and-numbers.md#als-t6-整数演算の終了規約（termination-convention）) | 整数演算の終了規約（termination convention） | C-001, C-002, C-047, C-067, C-154, C-155, C-161, C-169, C-184, C-196, C-197, C-198, C-200, C-219, C-353, C-419 |
| [ALS-T7](./text-and-numbers.md#als-t7-トップレベル-let-の評価時機) | トップレベル let の評価時機 | C-007, C-077, C-111 |
| [ALS-T8](./text-and-numbers.md#als-t8-整数パースの文法とエラー規範) | 整数パースの文法とエラー規範 | C-028, C-029 |
| [ALS-T9](./text-and-numbers.md#als-t9-固定小数表示) | 固定小数表示 | C-025 |
| [ALS-T10](./text-and-numbers.md#als-t10-数学関数の決定性) | 数学関数の決定性 | C-026, C-051, C-134 |
| [ALS-T11](./text-and-numbers.md#als-t11-バイナリテキスト符号化) | バイナリテキスト符号化 | C-027, C-030, C-411 |
| [ALS-T12](./text-and-numbers.md#als-t12-非-abort-整数除算の一致) | 非 abort 整数除算の一致 | C-003 |
| [ALS-T13](./text-and-numbers.md#als-t13-浮動小数の文字列化) | 浮動小数の文字列化 | C-023 |
| [ALS-T14](./text-and-numbers.md#als-t14-64-bit-レジスタと-wrap-のマスク飽和) | 64 bit レジスタと wrap のマスク飽和 | C-048 |
| [ALS-T15](./text-and-numbers.md#als-t15-符号と-minmax-の-nan-規則) | 符号と min/max の NaN 規則 | C-049, C-140 |
| [ALS-T16](./text-and-numbers.md#als-t16-個数・添字の-i64-クランプ) | 個数・添字の i64 クランプ | C-054, C-056 |
| [ALS-T17](./text-and-numbers.md#als-t17-datetimeformat-の指定子置換) | datetime.format の指定子置換 | C-128 |
| [ALS-T18](./text-and-numbers.md#als-t18-assert-の-abort-形（非-test-位置）) | assert の abort 形（非 test 位置） | C-153, C-339, C-381 |
| [ALS-T19](./text-and-numbers.md#als-t19-数値決定性ファミリー) | 数値決定性ファミリー | C-302, C-358 |
| [ALS-T20](./text-and-numbers.md#als-t20-丸めと縮約の禁止) | 丸めと縮約の禁止 | C-303 |
| [ALS-T21](./text-and-numbers.md#als-t21-非正規数の保存) | 非正規数の保存 | C-304 |
| [ALS-T22](./text-and-numbers.md#als-t22-超越関数の誤差上限) | 超越関数の誤差上限 | C-305 |
| [ALS-T23](./text-and-numbers.md#als-t23-符号付きゼロ) | 符号付きゼロ | C-306, C-355 |
| [ALS-T24](./text-and-numbers.md#als-t24-float-→-int-変換) | Float → Int 変換 | C-307, C-338, C-341, C-414 |
| [ALS-T25](./text-and-numbers.md#als-t25-matrix-の超越計算と積の順序) | matrix の超越計算と積の順序 | C-223 |
| [ALS-T26](./text-and-numbers.md#als-t26-datetime-の暦フィールドと-parse_iso-の文法) | datetime の暦フィールドと parse_iso の文法 | C-359, C-360, C-410 |
| [ALS-T27](./text-and-numbers.md#als-t27-urlparse-の-authority-規範) | url.parse の authority 規範 | C-361, C-402, C-403 |
| [ALS-T28](./text-and-numbers.md#als-t28-float32-演算の-binary32-丸め) | Float32 演算の binary32 丸め | C-371 |
| [ALS-T29](./text-and-numbers.md#als-t29-float32-の表示) | Float32 の表示 | C-372 |
| [ALS-T30](./text-and-numbers.md#als-t30-testingassert_aborts-—-子で走る-abort-表明) | testing.assert_aborts — 子で走る abort 表明 | C-384 |
| [ALS-T31](./text-and-numbers.md#als-t31-hmac-と定数時間比較) | HMAC と定数時間比較 | C-422, C-423 |
| [ALS-T32](./text-and-numbers.md#als-t32-ip-アドレスの範囲) | IP アドレスの範囲 | C-489 |

165 sections across 11 chapters.

# 内存安全：哪些已证明，哪些是受信任的

<p align="center">
  <a href="MEMORY-SAFETY.md"><img alt="English" src="https://img.shields.io/badge/English-d0d7de?style=flat-square"></a>
  <a href="MEMORY-SAFETY.ja.md"><img alt="日本語" src="https://img.shields.io/badge/%E6%97%A5%E6%9C%AC%E8%AA%9E-d0d7de?style=flat-square"></a>
  <a href="MEMORY-SAFETY.zh-CN.md"><img alt="简体中文" src="https://img.shields.io/badge/%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-24292f?style=flat-square"></a>
</p>

在 Almide 里，你不写所有权注解，不写生命周期，也不写 `free`。内存在哪里分配、何时共享、何时释放，都由编译器决定。也没有垃圾回收器在运行。

既然是编译器在做决定，你自然会想知道它的决定方式可以信任到什么程度。本页把这一点如实写出来。

要点有 6 条。

- 「内存安全」的含义表述为 4 个条件，只写在一个地方，并由机器检查（[`proofs/MemorySafe.v`](../../proofs/MemorySafe.v)）。
- 做检查的检查器，其正确性已经证明。每次构建 Wasm 时，编译器都会产出一份证书，由这个检查器确认之后才写出文件。检查器不信任编译器。
- 对常见形态的代码，证明直接检查生成的 Wasm。这种情况下不使用证书。
- 证书与实际交付的 Wasm 字节是否一致，仍有一部分依赖信任。「检查器通过的 Wasm 是内存安全的」这一定理尚未证明。
- 内存安全与答案正确是两回事。通过检查的程序也可能算错。这一点由另外的机制（[跨目标契约台账](../contracts/README.md)和比较输出的检查）来确认。
- 引用循环会造成内存泄漏，而四个条件不涉及泄漏。闭包形成循环由语言规则来防止：闭包不能捕获可能含有函数的 `var`（[E141](../diagnostics/E141.md)）。

本页的数字取自 2026 年 12 月 10 日 `bffddf430`（把 Nautra 的 Rust 移入 Almide 的变更）上 CI 产出的记录（运行 48480228753）。CI 每次运行都会给出最新的计数。

<a id="contents"></a>

## 目录

- [4 个条件](#the-four-conditions)
- [3 个词：已证明、每次构建检查、受信任](#three-words-proven-checked-per-build-trusted)
- [一览](#at-a-glance)
- [Wasm 构建如何被检查](#how-each-target-is-covered)
- [原生（Rust）构建](#native-rust)
- [检查是否真的会失败的演练](#the-drills-that-re-inject-bugs)
- [尚未完成的部分](#what-is-still-open)
- [逐条件的详细说明](#the-gap-table-2026-11-30-4011)
- [起点](#where-this-started)

<a id="the-four-conditions"></a>

## 4 个条件

考虑程序运行期间的内存事件（分配、写入、读取、引用计数的增加与减少），按发生顺序排成的序列。每个事件都写明它作用于哪一块内存（块）。以下 4 条全部成立时，就是内存安全的。

| 条件 | 含义 |
|---|---|
| Spatial（空间） | 读写只发生在存活的块之内。 |
| Temporal（时间） | 不触碰已释放的块。不把仍在使用的块交给另一次分配。 |
| Initialization（初始化） | 读取的字节，在分配之后至少写入过一次。 |
| Type（类型） | 以分配时相同的形态读写块。 |

检查这一序列的检查器，已证明对这一定义既无遗漏也无错误（可靠且完备）。

<a id="three-words-proven-checked-per-build-trusted"></a>

## 3 个词：已证明、每次构建检查、受信任

本页的每一项主张都带有以下之一。

- 已证明（proven）：有用定理证明器 Rocq（部分地方用 Lean）证明、并由机器检查过的定理。
- 每次构建检查（checked per build）：每次构建时，由检查确认生成的 Wasm 或证书。有的在 `almide build` 内部运行，有的在 CI 中针对测试程序运行，每一项都注明属于哪一种。
- 受信任（trusted）：没有任何检查。写出来是为了让你知道那里有缺口。

<a id="at-a-glance"></a>

## 一览

| 条件 | Wasm | 原生（Rust） | 语言本身 |
|---|---|---|---|
| Spatial（空间） | 已证明，每次构建检查。常见的 3 种形态直接从字节证明 | 受信任（Rust 的边界检查）。每晚运行 Miri 和 AddressSanitizer | 对小核心已证明 |
| Temporal（时间） | 已证明，每次构建检查。运行时例程按交付形态证明 | 对转换经过确认的程序，每次构建检查 | 对小核心已证明 |
| Initialization（初始化） | 对已记录的分配已证明 | 受信任（Rust 的初始化规则） | 对小核心已证明 |
| Type（类型） | 对边界证书覆盖的读写已证明 | 受信任（rustc 的类型检查） | 对小核心已证明 |

「对小核心已证明」的意思是：已证明 Almide 的一个带类型的小子语言满足全部 4 个条件（[`proofs/CoreSafe.v`](../../proofs/CoreSafe.v)，`typed_core_memory_safe`，#4014）。不过，这个核心与编译器的转换尚未关联起来。

<a id="how-each-target-is-covered"></a>

<a id="webassembly-the-structural-leg"></a>

## Wasm 构建如何被检查

```mermaid
flowchart LR
  S[源代码] --> C[编译器<br/>不被信任]
  C --> W[Wasm]
  C --> P[证书]
  P --> V[检查器<br/>正确性已证明]
  W --> A[字节对照<br/>CI・无证明]
  P --> A
  W --> K[Rocq 直接证明<br/>CI・仅常见形态]
```

检查分为 4 层。

1. 每次构建时，编译器会连同 Wasm 一起产出证书。证书里写着在哪里分配内存、在哪里增减引用计数、在哪里确认了范围。`almide build` 用正确性已证明的检查器确认这份证书，不通过就不写出文件。
2. 在 CI 中，用同样的流程构建 1078 个测试程序，确认 3 个判定（提取出的检查器、Rocq、`almide-verify`）全部一致。
3. 在 CI 中，另一个检查自己读取 Wasm 的字节，对照证书中写的事件是否真的存在于字节中。这个检查是未经证明的普通程序，在用户本机的构建中不会运行。
4. 在 CI 中，对常见的 3 种代码形态和运行时的 4 个例程（分配、增加引用、减少引用、释放），Rocq 直接读取 Wasm 字节本身并证明其安全。不使用证书。

想自己重新检查某个 Wasm 时，使用 `almide verify app.almd`。

<details>
<summary>技术细节（文件、定理、计数）</summary>

产出 Wasm 的路线（structural leg）目前只有这一条。自 #1599 起成为默认，自 #2752/#2761 起其他路线已不存在（见 [docs/wasm/](../wasm/README.md)）。这条路线在写出 Wasm 的当场记录证书（#1696，已关闭）。证书由按性质划分的记录（witness，下称「见证」）组成。记录的内容有：每次函数调用的单位（帧）各自的所有权见证、调用方式、针对交付的 stock-WASI 字节的名称全域性与权限、针对所有通过下标（`xs[i]`）进行的读写的 `bounds` 见证（#4005）、创建列表时的 `init` 见证（#4013）、创建记录・元组・variant 时以及读取字段时的 `fields` 见证（#4279）。

按离用户机器由近到远的顺序列出检查方式。

1. 在 `almide build` 内部：`almide build --target wasm` 记录证书，并在写出文件之前用内置的 `almide-verify` 库作出判定（#4836：不需要另行安装验证器）。证书被拒绝时，不写出文件（`scripts/check-build-certifies.sh`）。INCOMPLETE（不完整）的证书同样被拒绝。但加上 `--allow-incomplete-verification` 时，会发出警告，并记录未经确认就放行（C-462）。要用独立的验证器重新检查一个程序，运行 `almide verify app.almd`。它用同样的流程构建程序，写出证书包（`crates/almide-wasm/src/witness_bundle.rs`），用 SHA-256 绑定到构建出的 `app.wasm`，再交给 `almide-verify` 判定（#4011）。对象是受支持的 core Wasm，不包括 component。
2. 在 CI 中，针对带证书的测试程序：`proofs/structural-wall.sh` 以与产品相同的流程构建 `crates/almide-wasm/tests/golden/witness-fixtures.txt` 中的全部 1078 个程序，并把交付的每个文件的 SHA-256 绑定到证书包。在此基础上，要求提取出的检查器、Rocq 内核、`almide-verify` 这 3 者对所有见证给出相同的判定。对 stdlib 自身的测试也做同样的事（249 个测试文件中的 211 个。10 个被这条路线拒绝而在原生上运行，28 个需要内置的宿主）。
3. 在 CI 中，针对字节：`almide-anchor-check` 自己解码交付的每个模块（使用独立的解码器，不使用编译器的代码），把记录的事件与其所指的指令对照。对象是所有记录了位置的 bounds・init・fields 事件（#4011 (d)），以及所有权见证中的引用计数事件。引用计数事件与交付 Wasm 中的 `rc_inc` 和释放调用一一对应，每个被对应上的释放都与该局部变量的最后一次读取对照（#4277）。这个检查是未经证明的代码，既未内置于 `almide`，也未内置于 `almide-verify`。因此，在用户自己的构建中这一对照不会运行（#4849）。
4. 在 CI 中，仅凭交付的字节：对 3 种代码形态，Rocq 内核读取模块自身的字节，不使用证书就证明读写是安全的（详见[空间一节](#spatial)）。运行时的 4 个例程（引用计数与内存分配）也从交付的每个模块中读出，并证明它们与运行时定理所处理的指令树相同（`proofs/StructuralShipped.v`、`proofs/check-shipped-routines.sh`）。
5. 其他依据：输出比较（`wasm_cross` 的测试程序，与原生逐字节输出相同），以及运行时监视（带检查的分配器，每晚）。

</details>

<a id="native-rust"></a>

## 原生（Rust）构建

在原生目标上，编译器写出 Rust 源代码，再由 rustc 编译。

- 1083 个测试程序中的 1081 个，以经过确认的流程转换为 Rust。在转换之前的中间表示（MIR）上，每次构建都确认证书。
- rustc 能正确编译这一点依赖信任。通过 Wasm 与原生输出相同，从外部加以确认。
- 不越界访问这一点交给 Rust 自身的边界检查。每晚还会用 Miri 和 AddressSanitizer 运行。

<details>
<summary>技术细节（文件、定理、计数）</summary>

- 带验证的 Rust 转换器（verified renderer）所转换的程序，每次构建检查。对象是 `spec/wasm_cross` 的 1083 个中的 1081 个（[`proofs/native-verified-floor.txt`](../../proofs/native-verified-floor.txt)。这个数只能往增加的方向变动）。`proofs/native-wall.sh`（#4006）用提取出的检查器、内核、`almide-verify` 判定每个程序的所有权、原生调用、bounds 见证（本次运行共 19417 个），并绑定到转换出的 Rust 源代码。
- 这个转换器不转换的程序，用普通的代码生成输出，没有证书。
- 同样的决定方式由 Rust 自身的所有权机制来执行。编译器输出遵循所有权写法的 Rust，堆上的值全部在 Rust 作用域结束时的 drop 中释放。rustc 忠实地编译转换出的源代码，这一点依赖信任。依据是输出比较（在确认约定的测试程序上，与 Wasm 的输出逐字节相同）。
- 让两种输出共享同一份带证书的 Perceus MIR，是[原生验证分阶段计划](../roadmap/active/native-trust-spine.md)中的课题（[#764](https://github.com/almide/almide/issues/764)）。

<a id="the-mir-checker"></a>

关于 MIR 检查器：一个正确性已在内核中证明的检查器重新确认所有权证书（用 Rocq 编写，不添加公理，并另外用 `coqchk` 确认）。它确认的是：在带见证的 MIR 中，引用计数的增减是平衡的（在建模范围内没有二次释放也没有泄漏），所有名称引用都指向定义，权限都在声明的范围之内。自 #2761 起，Wasm 字节中没有任何一部分是由 MIR 生成的。因此，这些 MIR 见证由 `proofs/gate.sh` 和 `proofs/corpus-wall.sh` 判定，原生检查（native wall）判定转换器所转换的 MIR。WasmEncode / WasmExec / WasmRcDec 定理是关于建模的运行时（属于如今不再使用的旧路线）的定理。

证明所处理的是增减的平衡，而不是编译器的内部。哪些阶段已证明、哪些受信任，各项检查确认什么、不确认什么，见 [proven-vs-trusted.md](../contracts/proven-vs-trusted.md) 中的地图；受信任项目的列表见 [proofs/TRUSTED_BASE.md](../../proofs/TRUSTED_BASE.md)。

</details>

<a id="the-drills-that-re-inject-bugs"></a>

## 检查是否真的会失败的演练

一次都没失败过的检查，也许什么都没确认。因此，我们每晚故意把过去的 bug 放回编译器，确认检查能拦住它们。

不过，自 2026 年 11 月 9 日起，这项每晚的演练一直失败。范围（bounds）、初始化（init）、字段（fields）、字节对照（anchors）的演练是通过的。引用计数（rc）、原生（native）、heap-check 的演练中，有 17 个补丁已经无法应用到当前的编译器上，在构建之前就停下了（正在 #4973 中修复）。在修好之前，无法重新确认这些检查能拦住 bug。

<details>
<summary>技术细节（文件、计数）</summary>

把已知 bug 放回编译器输出部分（发射器）的补丁由 `scripts/witness-reinject.sh` 应用，并要求每一个都被拒绝。补丁数为 anchor 18、bounds 5、init 2、fields 2、rc 23、native 16，由每晚的 `wasm-checked-alloc-nightly` 工作流执行。截至 2026-11-30，这个工作流自 2026-11-09 起一直处于失败状态。fields・bounds・init・anchors 的演练通过，但 rc・native・heap-check 演练中的 17 个补丁已经无法应用到当前的发射器上，这些演练在构建任何东西之前就停下了（#4973，修复中）。在恢复通过之前，develop 上没有任何东西重新确认这些检查器会拒绝放回的 bug。

</details>

<a id="what-is-still-open"></a>

## 尚未完成的部分

目标定理是「检查器通过的 Wasm 满足 4 个条件」。这一定理尚未证明。剩下的是以下 3 件事。

1. 把所有分配内存的位置都记录到证书中。目前只记录创建列表、记录、元组、variant 的时候。字符串、Option、Result、映射、运行时例程尚未记录。
2. 给 `xs[i]` 和字段之外的读写也加上证书。
3. 用证明来确认证书中写的内容与实际字节一致。目前由一个未经证明的程序做对照。只有常见的 3 种形态，由 Rocq 直接读取字节。

<details>
<summary>技术细节（定理、issue）</summary>

把目标定理写成式子，就是「若每次构建的检查器接受 Wasm `a`，则 `a` 是 `MemorySafe` 的」（`K(c, a) accepts ⟹ MemorySafe a`）。尚未证明，是因为没有输出完整事件序列的构建。现有的成果如下。

- Temporal 条件已由 `rc_check_gives_temporal` 达到。
- Spatial 条件，在 Wasm 路线每次构建为所有 `xs[i]` / `b[i]` 读写所产出的 bounds 证书的范围内已达到（[`proofs/SpatialCert.v`](../../proofs/SpatialCert.v)，`accepts_spatial`）。#3345 有时会省略范围确认，这时证书也会重新推导出来。
- 把每次构建的 2 份证书在同一个事件序列上组合，可得到 Spatial・Temporal・Type 条件。若把构造规则明确作为假设，则 4 个条件全部可得（[`proofs/Certified.v`](../../proofs/Certified.v)，`certified_with_bounds_cert`、`certified_memory_safe`）。`InitCert.certified_sited_memory_safe` 把这个假设替换为每次构建记录的分配点证书。

按顺序列出剩下的部分。

1. 记录所有分配点：目前有的是列表字面量、范围、创建记录・元组・variant 的时候。字符串、Option 与 Result 的块、映射、运行时例程都还完全没有记录（#4013）。
2. 下标和字段之外的堆读写的证书（#4005）。
3. 证明记录的事件与字节中指令之间的联系：在 Wasm 路线上，由未经证明的代码（`almide-anchor-check`）对照这一联系，对 3 种形态则由内核自己读取字节。在原生（#4006）上，所有权见证在转换器所转换的 MIR 上判定，rustc 对该源代码的编译仍是受信任的。

计划与所有剩余缺口：#4011。

</details>

<a id="the-gap-table-2026-10-24-4011"></a>

<a id="the-gap-table-2026-11-30-4011"></a>

## 逐条件的详细说明

对 4 个条件中的每一个，写明会出什么问题、由什么拦住、还有什么拦不住。依据在各条件的折叠部分中（截至 2026-11-30，#4011）。

<a id="spatial"></a>

### Spatial（不越界访问）

出问题的情形是读写越过列表或块的末尾。这会破坏相邻的值，或让本不该看到的值被看到。

在 Wasm 上，由以下 3 项拦住。

- 编译器发出的 `xs[i]` 范围确认，全部记录在证书中。已证明的检查器在每次读写时确认该确认存在。
- 在 CI 中，另一个检查读取字节，对照记录的确认确实是那条比较指令，并且是用正确的下标与正确的长度比较。
- 常见的 3 种形态（紧跟在确认之后的读写、对刚分配的块的读写、`for` 循环的读取），由 Rocq 直接从字节证明其位于块之内。

不属于以上任何一项的读写，目前还没有证书。Option 或 Result 的块、映射的内容、为相等比较或显示而当场生成的代码、运行时例程都属于这一类。目前只能依靠测试和监视分配的机制（checked allocator）。

在原生上，交给 Rust 自身的边界检查（受信任）。

<details>
<summary>技术细节（文件、定理、计数）</summary>

Wasm（交付物）

- 已证明（针对证书）：`accepts_spatial`（`proofs/SpatialCert.v`）。持有被接受的 bounds 见证的程序，无论怎样执行都满足 `Spatial`。这与循环次数、分支、i64 下标无关，负下标由 1 次无符号比较排除（`unsigned_ge_excludes`）。`check_bounds_cert_sound`（`proofs/BoundsCert.v`）把读取字节的解析器也纳入了证明对象。
- 每次构建检查：`bounds` 见证记录所有 `xs[i]` / `b[i]` 的读取与写入。在发出比较指令的位置记录确认，在发出读写指令的位置记录访问（`crates/almide-wasm/src/witness_bounds.rs`）。由提取出的检查器、内核、`almide-verify` 判定。在测试程序中，523 个有内容的见证里的 2765 次读取和 215 次写入，对照输出的 1130 个确认和 1414 个循环终止判定，全部被接受。
- 每次构建与字节对照（#4011 (d)）：`c` / `a` / `w` 事件都带有在交付模块中的位置。`crates/almide-anchor-check` 要求：`c` 是打开一个以 `unreachable` 结尾的 `if` 的无符号比较（或 Bytes 缓冲区剩余容量的确认），`a` 是读取，`w` 是写入，每个槽位的确认在同一函数内位于访问之前。structural-wall 中的每个 Wasm 都必须为 ANCHORS OK。
- 比较的值，每次构建与字节对照（`crates/almide-anchor-check/src/operands.rs`）：把每个记录了位置的访问与该槽位的确认相对照。读取的下标与比较中检查的下标相同。个数是被读写块的 `len / S`，即除以该槽位自身的大小。访问落在 1 个槽位之内。在任何路径上确认都先于访问。其间下标和列表都不改变（除列表自身的写时复制判定外没有写入，没有其他接收该列表的调用，也没有对写着个数的字的写入）。移到循环外的个数和指向内容的指针也在对象之内。在测试程序中，2360 个确认和 2454 次访问，连同每次访问的确认所用的值，都已与交付的字节对照。
- `for` 循环的元素读取（#4280）：把循环终止判定作为事件 `e`（`PExit`，`SpatialCert.for_loop_reads_spatial`），与其读取连续记录为 `e0 a0`。`almide-anchor-check` 把它对照到退出循环的 `i32.ge_u; br_if 1`，以及对照 `len(base) / S` 在 `base + cur * S` 处的读取。
- 3 种形态仅凭交付的字节已证明：这里由 Rocq 内核解码模块自身的字节，不使用见证。
  - 比较、失败时停止的分支和访问位于一段无分支的序列中的情形：`proofs/GuardWindow.v` 的 `window_sound` 表明，包括计算溢出在内，无论怎样执行，访问都位于块内容之内（`proofs/check-shipped-windows.sh`：检查测试程序的全部 254754 次读写，提出 375 处候选，全部接受。这个数设有下限）。
  - 对函数以固定大小刚分配的块的访问：`proofs/GuardFresh.v` 的 `fresh_sound` 表明，访问位于块开头的管理区域和所请求大小的内容之内（`proofs/check-shipped-fresh.sh`：提出 18486 个不检查范围的访问作为候选，全部接受，拒绝为 0。对块外的写入会被内核拒绝）。
  - 位于终止判定之后的 `for` 循环读取：`proofs/GuardLoop.v` 的 `loop_sound` 表明，在块的长度字仍保持循环前读到的数的任何执行中，读取都位于循环遍历的块内容之内。这一点是否成立也由内核计算。条件是以下之一：循环不改写内存、自己持有块的份额、不在别处读取块的局部变量（`proofs/check-shipped-loops.sh`：提出的 1692 次读取候选中，1329 次满足 3 者之一而被接受。337 次虽能证明位于块内，但 3 者都不满足，无法得知长度字是否保持。26 次内核无法将其置于块内。第 1 个数设有下限，其余 2 个设有上限）。
  - 这 3 个检查所判定的字节确实是指定函数的指令序列，这一点由第 2 个解码器从每个 Wasm 重新读取来确认。传入伪造的字节时每次都会被拒绝（`proofs/check-shipped-slices.sh`：只是 2 个解码器的答案一致，并不是证明）。
- 受信任（无检查）：记录了位置的判定调用是写时复制判定。就地缩小块的只有接收该块的调用。关于 `for` 循环，记录的份额会调用 `rc_inc`，有 2 个所有者的块不会就地改变大小（#4351）。既未记录在 bounds 见证也未记录在 fields 见证中、也不属于从字节证明的 3 种形态的堆读写，没有证书。即 Option 与 Result 的块、映射的槽位、就地展开的相等比较与显示的函数体、运行时自身的例程。这些的依据只有 C-067 的测试程序和带检查的分配器。

原生（交付物）

- 受信任（无检查）：生成的代码和运行时中 Rust 自身的切片边界检查。`runtime/rs` 中的 `unsafe` 行在其之外，已计数并列入许可列表（`scripts/check-runtime-unsafe.sh`、`proofs/runtime-unsafe-allowlist.toml`）。
- 仅有运行时监视：每晚对测试程序运行 Miri 和 AddressSanitizer（`.github/workflows/miri-nightly.yml`）。

语言本身

- 已证明（针对带类型的核心）：`typed_core_memory_safe`（`proofs/CoreSafe.v`），全部 4 个条件。越界下标会停止（模型中的 C-067 规则）。与编译器的转换尚未关联。

</details>

<a id="temporal"></a>

### Temporal（不触碰已释放的东西）

出问题的情形是以下之一：使用已释放的块、释放 2 次、把仍在使用的块交作别的用途。每一种都会导致数据出错，或成为被劫持所利用的漏洞。

在 Wasm 上，由以下 3 项拦住。

- 证书中记录了所有增加和减少引用计数的位置。已证明的检查器确认计数的平衡，以及释放后没有再使用。
- 在 CI 中，另一个检查把记录的事件与字节中实际的调用逐一对应。也确认释放位于该变量最后一次使用之后。
- 运行时的 4 个例程（分配、增加、减少、释放）从交付的 Wasm 中读出，由 Rocq 确认它们与证明中所处理的例程完全相同。

尚无法拦住的是：通过另一个变量读取已释放的块，以及通过一个不持有自己的引用计数却指向该块的容器中的位置来读取。

在原生上，在转换为 Rust 之前的中间表示（MIR）上每次构建都确认。rustc 保持这一平衡进行编译，这一点是受信任的。

<details>
<summary>技术细节（文件、定理、计数）</summary>

Wasm（交付物）

- 已证明：`rc_check_gives_temporal`（`proofs/MemorySafe.v`）。由针对每个块事件序列的带确认的引用计数检查，加上分配器不交出仍存活的块，可得到整个条件。交付的 `$alloc` 不交出仍存活的块，由 `FreeList.alloc_not_live` / `StructuralAlloc.v` 表明。
- 运行时例程按交付形态已证明：`proofs/StructuralShipped.v` 把交付形态的 `$alloc`、`$dec_flat`、`$free`、`$inc` 解码为与运行时定理所处理的相同的树。解码器只接受发射器之后进行的 2 种改写：函数与全局变量的重新编号（各自绑定到其角色来读取），以及 stock-WASI 处理在所有陷阱之前插入的 exit 调用（作为陷阱的一部分来读取）。内核用每个 Wasm 自身的字节确认这一点（`proofs/check-shipped-routines.sh`：把测试程序中 1030 个模块里的 3919 个例程解码为已证明的树。48 个模块没有指名例程）。这里仍依赖信任的，是导入的 `proc_exit` 在随后的陷阱之前做什么，以及绑定到 2 个角色的全局变量持有与模型一致的值。
- 每次构建检查：所有帧的所有权见证（`crates/almide-wasm/src/witness.rs`，测试程序中 20487 个），用 3 个判定全部确认。故意加入释放后读取的 #3259 证书，每次都会被拒绝。
- 每次构建与字节对照（#4277）：`crates/almide-anchor-check`（`src/rc.rs`）把每个带证书的帧中记录的引用计数事件与交付的函数体对照。
  - 获取、释放、重新挂接、移动、向外共享、槽位消耗，每一个都是对 `rcfns` 中所写的 `rc_inc` 例程或释放例程的 1 次 `call`，针对事件所指的值，并且一一对应。不对应任何事件的引用计数调用会被拒绝（#4278）。
  - 从局部变量读取参数的释放，每一个都是该变量的最后一次读取（`src/rc/after.rs`）。从调用出发沿着函数体的控制（`if` 的两个分支、分支目标、循环的回跳）走，不存在在写入之前到达该变量的 `local.get` 的路径。这样就能发现被移到变量最后一次使用之前的释放。仅靠一一对应是发现不了这一点的。
  - structural-wall 中的每个 Wasm 都必须为 RC OK。在测试程序中，是 21628 个帧、对应到 83401 次调用的 90089 个事件、与最后一次读取对照的 65991 次释放。在 stdlib 的测试中，是 13477 个帧、对应到 95408 次调用的 102384 个事件、与最后一次读取对照的 81959 次释放。
  - 事件并不逐一带有它在字节中的位置。因为记录方是按控制路径写出事件，而不是按执行它的指令位置（`witness_rc.rs`）。因此，不是逐一定位，而是与调用相对应。
- 受信任（无检查）：`rcfns` 列出了所有 `rc_inc` 和释放例程。记录了位置的判定调用是写时复制判定。通过另一个局部变量读取已释放的块，或通过一个不持有自己的引用计数却指向该块的容器槽位读取（追踪最后一次读取的检查只追踪被释放的局部变量）。运行时辅助函数体中超出已确认的 `rc-sig` 签名的部分。无法生成证书的帧会成为 `uncertified`，对列表中的测试程序 structural-wall 会失败。因此，列表之外的程序没有证书。

原生（交付物）

- 每次构建检查：对象是带验证的转换器所转换的程序（`proofs/native-verified-floor.txt`）。`proofs/native-wall.sh` 从转换器所转换的那份 MIR 中取出所有函数的所有权见证（`try_render_rust_source_certified`），用 SHA-256 绑定到转换出的 Rust 源代码，并确认提取出的检查器、Rocq 内核、`almide-verify` 对所有见证给出相同的判定（接受 1081 个程序的 9168 个所有权见证）。
- 受信任（无检查）：rustc 在保持 MIR 平衡的前提下把转换出的源代码变为机器码（`Dup` 变为 `.clone()`，`Drop` 消失并成为作用域结束时的 drop）。对用普通代码生成输出的程序，依赖 Rust 的所有权机制。

语言本身

- 已证明（针对核心。同上）。

</details>

<a id="initialization"></a>

### Initialization（不在写入前读取）

出问题的情形是读取了尚未写入任何内容的内存。这会泄漏之前使用过的值，或让行为无法预测。

在 Wasm 上，创建列表（字面量和范围）、记录、元组、variant 时，把分配和所有写入记录到证书中。已证明的检查器确认所有位置都已写入，CI 中还会与字节中的写入指令对照。

字符串、Option、Result、映射、运行时例程尚未记录。

在原生上，交给 Rust 的初始化规则（受信任）。

<details>
<summary>技术细节（文件、定理、计数）</summary>

Wasm（交付物）

- 已证明（依据每次构建的证书）：`certified_sited_memory_safe`（`proofs/InitCert.v`）。在所有分配都是被接受的分配点范围（窗口）的事件序列中，存活块之内的读取全部读到已写入的字节（`sited_init`）。窗口可以与其他块的事件交错（`reorder_memory_safe`）。`site_window` 证明被接受的分配点使整个块成为已写入状态。
- 每次构建检查：`init` 见证记录列表字面量的分配和对每个槽位的写入，范围列表则记录为循环填充（`fill_window`）（`crates/almide-wasm/src/witness_init.rs`）。由提取出的检查器、内核、`almide-verify` 判定。在测试程序中，663 个有内容的见证里的 3900 处分配全部被接受。`fields` 见证记录创建记录・元组・variant 时和读取字段时（`proofs/FieldCert.v`）。涉及 3269 种形态，共 10382 处分配、18630 次字段读写、903 次标签读取。
- 每次构建与字节对照（#4011 (d)）：`crates/almide-anchor-check` 把每个分配点与交付的指令对照（`i32.const N*W; call $alloc; local.set B` 之后，记录的每个槽位都是经由 `local.get B` 对偏移 `H + i*W` 的 W 字节写入，顺序一致，且没有对该块的未记录写入）。循环填充与其精确的递减计数对照。在测试程序中，3869 处分配、9130 次写入、31 次填充已与交付的字节对照。
- 受信任（无检查）：`$alloc` 是锚点文件中所写的函数，并写入块开头的管理区域。值的表示方式。见证不记录的所有分配点（字符串、Option 与 Result 的块、映射、运行时例程）。因此，关于整个事件序列的假设 `sited` 只在所有分配都发生在记录位置的执行中成立。
- 运行时监视：带检查的分配器用损坏的值填充已释放的块（`scripts/wasm-checked-alloc.sh`，每晚）。

原生（交付物）

- 受信任（无检查）：safe 代码中 Rust 的初始化规则，以及上面提到的 `unsafe` 行。

语言本身

- 已证明（针对核心）。

</details>

<a id="type"></a>

### Type（不以不同形态读取）

出问题的情形是把以某种形态分配的块当作另一种形态来读取。会出现把数当作地址这类混淆。

在 Wasm 上，对于边界证书覆盖的读写，且该块的分配已被记录时，已证明读写使用与分配时相同的形态。

尚无法拦住的是：边界记录与分配记录指向同一个块这一点（连接这 2 份记录的只有记录写法上的约定）、未记录的分配、边界证书之外的读写。

在原生上，交给 rustc 的类型检查（受信任）。

<details>
<summary>技术细节（文件、定理）</summary>

Wasm（交付物）

- 已证明（针对 bounds 证书覆盖的读写）：`certified_with_bounds_cert`（`proofs/Certified.v`）在分配遵循固定布局时推导出 `WellTyped`。`sited_alloc_ok`（`proofs/InitCert.v`）对所有属于记录分配点的分配去掉这一假设。分配点的记录包含块开头的管理区域、槽位宽度、个数、值的表示方式。
- 受信任（无检查）：bounds 见证的块与 init 见证的分配点表示同一个块（连接这 2 份见证的是记录写法上的规则）。记录位置之外的分配。bounds 见证之外所有读写的值表示方式（发射器根据经过类型检查的中间表示决定的 `SliceTy`）。

原生（交付物）

- 受信任（无检查）：rustc 对生成源代码的类型机制。

语言本身

- 已证明（针对核心）。

</details>

<a id="where-this-started"></a>

## 起点

Rust 以所有权注解为代价，提供运行时没有负担的（零成本）抽象。Almide 提供的是不必写注解的（零注解）抽象。一个注解也不写，释放由编译器决定，而重新确认它的检查器，在上面所述的范围和信任限度内已证明。

作为出发点的设计，是用 Lean 4 编写的 Perceus belt（[`crates/almide-perceus-belt/`](../../crates/almide-perceus-belt/)。在 CI 中确认，未证明之处（sorry）为 0）。它在一个小的中间表示片段上对所有权处理建模，并证明了该变换对它所见到的每一次分配都会发出释放等性质（`allHeapFreed`：在建模的片段中，每个放在堆上的绑定至少有 1 个 `Dec`。恰好平衡这一更强的条件，由每次构建的证书在实际程序上确认）。这是关于设计的证明，覆盖交付 Wasm 的是每次构建的证书。推断本身是 [Perceus](https://www.microsoft.com/en-us/research/publication/perceus-garbage-free-reference-counting-with-reuse/) 式的，没有垃圾回收器，也没有停顿时间。详见[规范](../specs/perceus.md)。

决定不再改变的语言写法、一致性条件、破坏兼容性变更的方针，见 [docs/STABILITY.md](../STABILITY.md)。可测量的稳定性基准是 [proofs/stability-closure.toml](../../proofs/stability-closure.toml)，每次 push 时都会报告。

# 内存安全：哪些已证明，哪些是受信任的

<p align="center">
  <a href="MEMORY-SAFETY.md"><img alt="English" src="https://img.shields.io/badge/English-d0d7de?style=flat-square"></a>
  <a href="MEMORY-SAFETY.ja.md"><img alt="日本語" src="https://img.shields.io/badge/%E6%97%A5%E6%9C%AC%E8%AA%9E-d0d7de?style=flat-square"></a>
  <a href="MEMORY-SAFETY.zh-CN.md"><img alt="简体中文" src="https://img.shields.io/badge/%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-24292f?style=flat-square"></a>
</p>

在 Almide 里，你不写所有权注解，不写生命周期，也不写 `free`。每个堆值在哪里创建、在哪里共享、在哪里释放，都由编译器决定，而且没有垃圾回收器在运行。一个替你做这些决定的编译器，应当向你交代这些决定可以信任到什么程度。本页就是这份交代。

简要地说：

- **「内存安全」的含义**只写一次，表述为四个条件，并由机器检查（[`proofs/MemorySafe.v`](../../proofs/MemorySafe.v)）。
- **检查器是已证明的，而且它们不信任编译器。** 每次 wasm 构建都会产出一份证书，由一个正确性已在 Rocq 中证明的检查器在写出文件之前对其作出判定。
- **对某些形态的代码，证明直接读取交付的字节。** Rocq 内核自己解码交付的模块，并证明这些访问是安全的，中间不经过任何证书。
- **证书与交付字节之间的联系，仍有一部分是受信任的。** 定理「检查器接受这个产物，所以这个产物是内存安全的」尚未证明。下面每一节都会说明哪一部分已证明、哪一部分每次构建都检查、哪一部分无人检查。
- **内存安全不等于正确性。** 一个通过认证的程序仍然可能算出错误的值。[跨目标契约台账](../contracts/README.md)和差分门禁正是为此而设。

本页的计数来自 develop `98fa700237` 上的 trust-spine 运行（run 46353568809，2026-11-30）。门禁在每次运行时都会打印当前的计数。本页的一段话版本见测量页面（[docs/benchmarks/README.md](../benchmarks/README.md)）；那里引用的经审计定理数由 `proofs/check.sh` 计算并断言，因此这里不再重复。

<a id="contents"></a>

## 目录

- [四个条件](#the-four-conditions)
- [三个词：已证明、每次构建检查、受信任](#three-words-proven-checked-per-build-trusted)
- [一览](#at-a-glance)
- [各目标如何覆盖](#how-each-target-is-covered)
- [仍未解决的部分](#what-is-still-open)
- [缺口表（2026-11-30，#4011）](#the-gap-table-2026-11-30-4011)
- [起点](#where-this-started)

<a id="the-four-conditions"></a>

## 四个条件

[`proofs/MemorySafe.v`](../../proofs/MemorySafe.v)（#4013）在一条堆轨迹（heap trace）上定义 `MemorySafe`：轨迹是每一次分配、存储、加载、引用计数增加与减少的列表，每一项都指明它所作用的块。当以下四条全部成立时，一条轨迹是内存安全的：

| 条件 | 通俗说法 |
|---|---|
| **空间（Spatial）** | 每一次加载和存储都落在其存活的块之内。 |
| **时间（Temporal）** | 没有任何操作触及已释放的块，也没有任何分配交出一个仍然存活的块。 |
| **初始化（Initialization）** | 每一个被读取的字节，在该块分配之后都已被写入过。 |
| **类型（Type）** | 每一次访问都使用该块分配时所用的表示。 |

针对这一定义，有一个轨迹检查器被证明是可靠且完备的。

<a id="three-words-proven-checked-per-build-trusted"></a>

## 三个词：已证明、每次构建检查、受信任

本页的每一项主张都使用这三个词之一。

- **已证明（Proven）**：在 Rocq（或在注明处的 Lean）中经内核检查、不依赖公理的定理。
- **每次构建检查（Checked per build）**：对每次构建的产物或证书作出判定的门禁。其中一些在 `almide build` 内部运行；另一些在 CI 中针对已认证语料运行（`proofs/structural-wall.sh` 以及 trust-spine 工作流中的 `check-shipped-*` 门禁）。每一项都会说明属于哪一种。
- **受信任（Trusted）**：没有任何东西检查它。列出它，是为了让你知道它的存在。

<a id="at-a-glance"></a>

## 一览

| 条件 | Wasm（交付） | 原生 / Rust（交付） | 源语言 |
|---|---|---|---|
| 空间 | 对证书已证明；每次构建检查，包括对照字节；对三种代码形态，仅凭交付的字节即已证明 | 受信任（Rust 的边界检查）；每晚运行 Miri 和 AddressSanitizer | 对一个带类型的核心已证明 |
| 时间 | 已证明；每次构建检查，包括对照字节检查 RC 调用；运行时的 RC 例程按交付形态已证明 | 对经验证渲染器渲染的程序，每次构建检查 | 对一个带类型的核心已证明 |
| 初始化 | 依据每次构建的证书已证明，范围是证书所记录的分配点 | 受信任（Rust 的确定初始化规则） | 对一个带类型的核心已证明 |
| 类型 | 对边界证书覆盖的访问已证明 | 受信任（rustc 的类型系统） | 对一个带类型的核心已证明 |

「对一个带类型的核心已证明」指的是 [`proofs/CoreSafe.v`](../../proofs/CoreSafe.v)（`typed_core_memory_safe`，#4014）证明了 Almide 的一个带类型核心在全部四个条件上以 `MemorySafe` 的方式运行。这个核心尚未与降级（lowering）关联起来。每个单元格的详细说明见[缺口表](#the-gap-table-2026-11-30-4011)。

<a id="how-each-target-is-covered"></a>

## 各目标如何覆盖

<a id="webassembly-the-structural-leg"></a>

### WebAssembly（结构化路线）

结构化路线（structural leg）是唯一的 wasm 渲染器：自 #1599 起是默认，自 #2752/#2761 起是唯一的路线（见 [docs/wasm/](../wasm/README.md)）。它**在产出时**记录自己的证书（#1696，已关闭）：每个帧一份所有权见证、调用模式、名称完全性以及针对交付的标准 WASI（stock-WASI）字节的能力，每一次索引运算符访问一份 `bounds` 见证（#4005），列表构造一份 `init` 见证（#4013），以及记录、元组和 variant 的构造与字段读取一份 `fields` 见证（#4279）。

检查的方式，从用户的机器向外依次是：

1. **在 `almide build` 内部。** `almide build --target wasm` 记录证书，并在写出文件之前用链接进来的 `almide-verify` 库对其作出判定（#4836：不需要另外安装二进制）。被拒绝的证书不会写出任何产物（`scripts/check-build-certifies.sh`）。INCOMPLETE 的证书同样被拒绝，除非给出 `--allow-incomplete-verification`，此时会发出警告并记录这次绕过（C-462）。要用独立验证器重新检查一个程序，运行 `almide verify app.almd`：它以同样的路线构建程序，写出证据包（`crates/almide-wasm/src/witness_bundle.rs`），用 SHA-256 将其绑定到构建出的 `app.wasm`，并让 `almide-verify` 对其作出判定（#4011）。它覆盖受支持的核心产物，不覆盖组件。
2. **在 CI 中针对已认证语料。** `proofs/structural-wall.sh` 经由产品路线构建 `crates/almide-wasm/tests/golden/witness-fixtures.txt` 中的全部 1064 个测试样例，在各自的证据包中绑定每个交付文件的 SHA-256，并要求提取出的检查器、Rocq 内核和 `almide-verify` 对每一份见证的判定一致。第二条路线对 stdlib 自身的测试做同样的事（237 个测试文件中的 204 个；9 个被结构化路线拒绝而在原生上运行，24 个需要嵌入式宿主）。
3. **在 CI 中对照字节。** `almide-anchor-check` 自己解码每个交付的模块（用它自己的解码器，不使用任何编译器代码），并把记录的事件与它们所指明的指令一一对应：每一个已定位的 bounds、init 和 fields 事件（#4011 (d)），以及所有权见证中的 RC 事件与交付的 `rc_inc` 和释放调用一对一对应，每个匹配上的释放都对应到其局部变量的最后一次读取（#4277）。这项检查是未经验证的代码，而且没有链接进 `almide` 或 `almide-verify`，因此用户自己的构建不会经过锚点检查（#4849）。
4. **在 CI 中仅凭交付的字节。** 对三种代码形态，Rocq 内核读取模块自身的字节并证明访问是安全的，完全不涉及证书（详见[缺口表](#spatial)）。运行时的四个 RC 与分配器例程也从每个交付的模块中解码出来，并被证明与运行时定理所讨论的指令树相同（`proofs/StructuralShipped.v`、`proofs/check-shipped-routines.sh`）。
5. **其他证据。** 差分证据（在 `wasm_cross` 语料上与原生逐字节相同）和动态证据（带检查的分配器，每晚运行）。

<a id="native-rust"></a>

### 原生（Rust）

- 对经验证原生渲染器所渲染的程序**每次构建检查**：1069 个 `spec/wasm_cross` 程序中的 1068 个（[`proofs/native-verified-floor.txt`](../../proofs/native-verified-floor.txt)，只增不减）。`proofs/native-wall.sh`（#4006）用提取出的检查器、内核和 `almide-verify` 对每个程序的所有权、原生调用和边界见证作出判定（本次运行共 18746 份见证），并绑定到渲染出的 Rust 源码。
- 经验证渲染器不渲染的程序会回退到标准代码生成，不带任何证书。
- 同样的决定由 Rust 自身的所有权机制执行：编译器产出符合所有权惯用法的 Rust，每个堆值都由 Rust 的作用域结束 drop 释放。rustc 忠实地编译渲染出的源码，这一点是受信任的；其证据是差分的（在契约语料上与 wasm 路线输出逐字节相同）。
- 让两个渲染器共享同一份经认证的 Perceus MIR，是[原生信任主干阶梯](../roadmap/active/native-trust-spine.md)（[#764](https://github.com/almide/almide/issues/764)）。

<a id="the-mir-checker"></a>

### MIR 检查器

由**经内核证明的检查器重新验证**的所有权证书（Rocq 主干，不依赖公理，并由 `coqchk` 独立复查）确立了：被见证的 MIR 是 RC 平衡的（在建模的片段内没有重复释放、没有泄漏）、名称完全的、能力有界的。自 #2761 起，没有任何 wasm 字节来自 MIR 降级，因此这些 MIR 见证由 `proofs/gate.sh` 和 `proofs/corpus-wall.sh` 判定，而原生墙判定原生渲染器所渲染的 MIR。WasmEncode / WasmExec / WasmRcDec 定理所针对的是一个*建模的*运行时（已退役的旧路线的运行时）。

这份证明关于的是增减的平衡，而不是编译器的内部实现。确切的边界（哪些流水线阶段已证明，哪些是受信任的，以及每个门禁声称什么、不声称什么）见 [proven-vs-trusted.md](../contracts/proven-vs-trusted.md) 中的边界图，受信任项的完整列表见 [proofs/TRUSTED_BASE.md](../../proofs/TRUSTED_BASE.md)。

<a id="the-drills-that-re-inject-bugs"></a>

### 重新注入缺陷的演练

一个从不失败的检查什么也证明不了，所以仓库保留了一批补丁，它们把已知的缺陷放回产出器中，并要求每一个都被拒绝：`scripts/witness-reinject.sh`，包含 18 个 anchor、5 个 bounds、2 个 init、2 个 fields、23 个 rc 和 16 个 native 补丁，由每晚的 `wasm-checked-alloc-nightly` 工作流运行。**截至 2026-11-30，该工作流自 2026-11-09 起一直是红的**：fields、bounds、init 和 anchors 演练通过，但 rc、native 和 heap-check 演练中有 17 个补丁已无法应用到当前的产出器上，因此这些演练在构建任何东西之前就停止了（#4973，正在修复）。在它重新变绿之前，develop 上没有任何东西会复查这些检查器是否拒绝了重新注入的缺陷。

<a id="what-is-still-open"></a>

## 仍未解决的部分

这个定义存在的目的是这条定理：**如果每次构建的检查器接受一个产物 `a`，那么 `a` 是 `MemorySafe` 的**（`K(c, a) accepts ⟹ MemorySafe a`）。它尚未证明，因为没有任何构建会产出完整的轨迹。目前已有的是：

- **时间**条件由 `rc_check_gives_temporal` 达成。
- **空间**条件对 wasm 路线在每次构建中、针对每一个 `xs[i]` / `b[i]` 访问产出的边界证书达成（[`proofs/SpatialCert.v`](../../proofs/SpatialCert.v)，`accepts_spatial`）。#3345 可能会省略一次检查；证书会重新推导出它。
- 两份每次构建的证书在同一条轨迹上组合，给出空间、时间和类型条件；在把构造器规则作为明示假设的前提下给出全部四个条件（[`proofs/Certified.v`](../../proofs/Certified.v)，`certified_with_bounds_cert`、`certified_memory_safe`）；`InitCert.certified_sited_memory_safe` 用每次构建的构造点证书替换了这个假设。

剩下的工作，按顺序是：

1. **为每一个分配点记录构造点。** 目前列表字面量、range，以及记录、元组和 variant 的构造都有记录。字符串、Option 和 Result 块、map 以及运行时的例程还没有任何记录（#4013）。
2. **为索引运算符和字段之外的堆访问提供证书**（#4005）。
3. **从记录的事件到字节中指令的、已证明的联系。** 在 wasm 路线上，这一联系由未经验证的代码（`almide-anchor-check`）检查，对三种形态由内核自己读取字节。在原生路线上（#4006），所有权见证在渲染器所渲染的 MIR 上判定，而 rustc 对该源码的编译仍是受信任的。

计划以及每一个剩余的缺口：#4011。

<a id="the-gap-table-2026-10-24-4011"></a>

<a id="the-gap-table-2026-11-30-4011"></a>

## 缺口表（2026-11-30，#4011）

完整的说明，`MemorySafe` 的每个条件一个小节（[`proofs/MemorySafe.v`](../../proofs/MemorySafe.v)；这些条件是 `spatial_ev`、`temporal_ev`、`init_ev` 和 `type_ev`）。计数来自 develop `98fa700237` 上的 trust-spine run 46353568809，除非某一行另有说明，均针对 1064 个已认证测试样例。

旧的 v1 wasm 路线（incumbent）已不存在（#2761），其列不再保留。原生路线的经验证渲染器是默认，遇到墙时以标准代码生成作为回退。

<a id="spatial"></a>

### 空间

**Wasm（结构化路线，交付）**

- **对证书已证明。** `accepts_spatial`（`proofs/SpatialCert.v`）：一个被接受的边界程序的每一次运行都是 `Spatial` 的，对每一种循环次数、每一个分支和每一个 i64 索引都成立，由那一次无符号比较排除负数（`unsigned_ge_excludes`）。`check_bounds_cert_sound`（`proofs/BoundsCert.v`）把字节解析器纳入了证明之内。
- **每次构建检查。** `bounds` 见证记录每一次 `xs[i]` / `b[i]` 的读取和存储：在产出比较的地方记录检查，在产出加载或存储的地方记录访问（`crates/almide-wasm/src/witness_bounds.rs`）。提取出的检查器、内核和 `almide-verify` 对其作出判定。在语料上：2886 次读取和 190 次写入，对应 1149 个产出的检查和 1504 个循环退出测试，分布在 508 份非空见证中，全部被接受。
- **每次构建对照字节检查**（#4011 (d)）。每个 `c` / `a` / `w` 事件都带有一个指向交付模块的锚点。`crates/almide-anchor-check` 要求 `c` 是一次无符号比较（或 Bytes 缓冲区的容量检查），它打开一个以 `unreachable` 结尾的 `if`；`a` 是一次加载；`w` 是一次存储；并且每个槽位的检查在同一个函数内先于其访问。每一个 structural-wall 产物都必须读出 ANCHORS OK。
- **比较的操作数，每次构建对照字节检查**（`crates/almide-anchor-check/src/operands.rs`）。每一个已定位的访问都与其槽位的检查对应：它读取的索引就是比较所测试的那个；计数是它所寻址的块的 `len / S`，用它自己的槽位大小；访问落在一个槽位之内；检查支配该访问；并且两者之间没有任何东西改变索引或列表（除了列表自己的写时复制判定之外没有写入，没有其他接收到它的调用，没有对其计数字的存储），被提升的计数和载荷指针也包括在内。在语料上，2469 个检查和 2559 个访问与交付的字节对应，每个访问的守卫操作数也包括在内。
- **`for` 循环的元素读取**（#4280）。循环的退出测试是事件 `e`（`PExit`，`SpatialCert.for_loop_reads_spatial`），与它的读取一起记录为一段 `e0 a0`，并由 `almide-anchor-check` 对应到离开循环的 `i32.ge_u; br_if 1`，以及针对 `len(base) / S` 的 `base + cur * S` 处的加载。
- **对三种形态，仅凭交付的字节即已证明。** 在这里，Rocq 内核解码模块自身的字节，不需要任何见证：
  - *一次比较、它的中止分支和访问处在同一段直线执行中*：`proofs/GuardWindow.v`，`window_sound`，在机器自身的回绕语义下，在每一次运行中都把访问置于块的载荷之内（`proofs/check-shipped-windows.sh`：扫描了语料中全部 245650 次加载和存储，提出 356 个窗口，全部被接受，计数被一个下限把守）。
  - *对函数刚以常量大小分配的块的访问*：`proofs/GuardFresh.v`，`fresh_sound`，把访问置于块的头部和所请求的载荷之内（`proofs/check-shipped-fresh.sh`：提出 17823 个访问，没有测试任何边界，全部被接受，没有被拒绝的；越过其块的存储会被内核拒绝）。
  - *`for` 循环在其退出测试之后的读取*：`proofs/GuardLoop.v`，`loop_sound`，在块的长度字仍保存循环前读取的计数的每一次运行中，把读取置于被循环遍历的块的载荷之内。这一点是否成立也由内核计算：循环不改动内存，或自己持有该块的一份引用，或在别处不读取该块的局部变量（`proofs/check-shipped-loops.sh`：提出的 1695 次读取中，1261 次满足三者之一而被接受；408 次被证明位于块内，但三者都不满足，因此不知道长度字是否保持不变；26 次内核无法将其置于块内。第一个计数有下限，另外两个有上限）。
  - 这三个门禁所判定的字节串确实是其所指明函数的指令段，这一点由第二个解码器从每个产物重新推导，伪造的转储在每次运行中都被拒绝（`proofs/check-shipped-slices.sh`：两个解码器一致，不是证明）。
- **受信任。** 一个已定位的判定调用是写时复制判定，以及只有接收到某个块的调用才会原地缩小它。对 `for` 循环而言，记录的持有会调用 `rc_inc`，以及有第二个持有者的块永远不会被原地调整大小（#4351）。既不被 bounds 见证也不被 fields 见证记录、且不被三种字节级形态中任何一种覆盖的堆访问，都没有证书：Option 和 Result 块、map 槽位、内联的相等与显示函数体，以及运行时自身的例程。C-067 的测试样例和带检查的分配器是它们仅有的证据。

**原生（交付）**

- **受信任。** 生成代码和运行时中 Rust 自身的切片边界检查。`runtime/rs` 中的 `unsafe` 行不在其覆盖范围内；它们被计数并列入允许列表（`scripts/check-runtime-unsafe.sh`、`proofs/runtime-unsafe-allowlist.toml`）。
- **仅有动态证据。** Miri 和 AddressSanitizer 每晚在语料上运行（`.github/workflows/miri-nightly.yml`）。

**源语言**

- **对一个带类型的核心已证明。** `typed_core_memory_safe`（`proofs/CoreSafe.v`），全部四个条件；越界的索引会中止（模型中采用 C-067 的裁定）。未与降级关联。

<a id="temporal"></a>

### 时间

**Wasm（结构化路线，交付）**

- **已证明。** `rc_check_gives_temporal`（`proofs/MemorySafe.v`）：在每个块的事件流上进行带守卫的 RC 检查，再加上分配器的新鲜性，就给出了整个条件。交付的 `$alloc` 的新鲜性由 `FreeList.alloc_not_live` / `StructuralAlloc.v` 给出。
- **运行时的例程，按交付形态已证明。** `proofs/StructuralShipped.v` 把 `$alloc`、`$dec_flat`、`$free` 和 `$inc` 的交付形态解码为运行时定理所讨论的同一批树。解码器只接受发射器之后的两种改写：函数和全局变量索引的重新编号（各自按其角色绑定），以及标准 WASI 处理步骤在每个 trap 之前插入的退出调用（作为 trap 的一部分读取）。内核在每个产物自身的字节上检查这一点（`proofs/check-shipped-routines.sh`：1016 个语料模块中的 3865 个例程被解码为已证明的树；48 个模块不含任何例程）。那里仍然受信任的是：导入的 `proc_exit` 在其后的 trap 之前做了什么，以及绑定到这两个角色上的全局变量持有模型所说的值。
- **每次构建检查。** 每个帧的所有权见证（`crates/almide-wasm/src/witness.rs`，语料上共 19951 份见证），全部三种判定，#3259 的释放后读取的投毒证书在每次运行中都被拒绝。
- **每次构建对照字节检查**（#4277）。`crates/almide-anchor-check`（`src/rc.rs`）把每个已认证帧记录的 RC 事件与交付的函数体对应起来：
  - 每一次获取、释放、重新绑定、移动、向外共享和槽位消耗，都是对锚点文件的 `rcfns` 所指明的 `rc_inc` 例程或某个释放例程的一次 `call`，作用于事件所指明的值，一对一。没有任何事件认领的 RC 调用会被拒绝（#4278）。
  - 每一个参数从某个局部变量中读出的已匹配释放，都是该局部变量的最后一次读取（`src/rc/after.rs`）：从该调用出发，经过函数体的结构化控制流，没有任何路径会在写入之前到达对它的 `local.get`。这能抓住被移到变量最后一次使用之前的释放，而一对一匹配看不到这种情况。
  - 每一个 structural-wall 产物都必须读出 RC OK。在语料上：21049 个帧，85157 个事件与 78895 个调用匹配，62316 个释放对应到其最后一次读取。在 stdlib 测试路线上：13031 个帧，90908 个事件与 84712 个调用匹配，73106 个释放对应到其最后一次读取。
  - 事件不携带逐事件的字节偏移：记录器按控制路径写出事件，而不是写在执行它们的指令处（`witness_rc.rs`），因此它们是与调用相匹配的，而不是逐个定位的。
- **受信任。** `rcfns` 指明了每一个 `rc_inc` 和释放例程；一个已定位的判定调用是写时复制判定；通过另一个局部变量，或通过某个指向该块却不持有自己引用计数的容器槽位，对已释放块的读取（最后一次读取的遍历只跟踪被释放的那个局部变量）；运行时辅助函数在其已检查的 `rc-sig` 签名之外的函数体。被拒绝的帧是 `uncertified`，对列表中的测试样例会让墙失败，因此列表之外的语料没有证书。

**原生（交付）**

- 对经验证渲染器所渲染的程序**每次构建检查**（`proofs/native-verified-floor.txt`）。`proofs/native-wall.sh` 从渲染器所渲染的那份确切的 MIR（`try_render_rust_source_certified`）中取出每个函数的所有权见证，用 SHA-256 绑定渲染出的 Rust 源码，并让提取出的检查器、Rocq 内核和 `almide-verify` 对每一份见证的判定一致（1068 个程序的 8839 份所有权见证被接受）。
- **受信任。** rustc 把渲染出的源码编译成保持 MIR 平衡的二进制（`Dup` 作为 `.clone()`，`Drop` 被消去到作用域结束处）；对标准代码生成回退所渲染的任何程序，依赖 Rust 的所有权。

**源语言**

- **对核心已证明**（同上）。

<a id="initialization"></a>

### 初始化

**Wasm（结构化路线，交付）**

- **依据每次构建的证书已证明。** `certified_sited_memory_safe`（`proofs/InitCert.v`）：在一条每次分配都是某个被接受构造点的窗口的轨迹中，对存活块的每一次界内加载都读取已初始化的字节（`sited_init`），而且这些窗口可以与其他块的事件交错（`reorder_memory_safe`）。`site_window` 证明一个被接受的构造点会让其块在整个范围内都处于已初始化状态。
- **每次构建检查。** `init` 见证记录每个列表字面量的分配和每个槽位的存储，并把每个 range 列表记录为一次循环填充（`fill_window`）（`crates/almide-wasm/src/witness_init.rs`）。提取出的检查器、内核和 `almide-verify` 对其作出判定。在语料上：649 份非空见证中有 3717 个构造点，全部被接受。`fields` 见证记录记录、元组和 variant 的构造以及字段读取（`proofs/FieldCert.v`）：3187 种布局上的 9982 个构造点、17900 次字段访问和 903 次标签读取。
- **每次构建对照字节检查**（#4011 (d)）。`crates/almide-anchor-check` 把每个构造点与交付的指令对应起来（`i32.const N*W; call $alloc; local.set B`，然后每个记录的槽位是一次经由 `local.get B`、在偏移 `H + i*W` 处写入 W 字节的存储，按顺序进行，且没有对该块的未记录存储），并把循环填充与其精确的倒计数对应起来。在语料上：3702 个构造点、8812 次存储和 15 次填充与交付的字节对应。
- **受信任。** `$alloc` 就是锚点文件所指明的函数并且会写入头部；表示；以及见证没有记录的每一个分配点（字符串、Option 和 Result 块、map、运行时的例程），因此整条轨迹的假设 `sited` 只对其分配全部是已记录构造点的运行成立。
- **动态证据。** 带检查的分配器会给已释放的块投毒（`scripts/wasm-checked-alloc.sh`，每晚运行）。

**原生（交付）**

- **受信任。** 安全代码中 Rust 的确定初始化规则；上面提到的 `unsafe` 行。

**源语言**

- **对核心已证明。**

<a id="type"></a>

### 类型

**Wasm（结构化路线，交付）**

- **对边界证书覆盖的访问已证明。** 当分配遵循布局时，`certified_with_bounds_cert`（`proofs/Certified.v`）给出 `WellTyped`，而 `sited_alloc_ok`（`proofs/InitCert.v`）对每一个属于已记录构造点的分配消解了这个假设：构造点携带块的头部、槽位宽度、计数和表示。
- **受信任。** bounds 见证中的块与 init 见证中的构造点描述的是同一个块（两份见证，由记录规则联系在一起）；已记录构造点之外的分配；以及 bounds 见证之外每一次访问的表示（产出器从经过类型检查的 IR 得到的 `SliceTy`）。

**原生（交付）**

- **受信任。** rustc 在生成源码上的类型系统。

**源语言**

- **对核心已证明。**

<a id="where-this-started"></a>

## 起点

Rust 给你的是以所有权注解为代价的*零成本*抽象，Almide 给你的是**零注解**抽象：你一个注解也不写，释放由编译器决定，而重新验证这些决定的检查器是已证明的，前提是上述覆盖范围与信任限制。

开启这一切的设计是 Lean 4 的 **Perceus belt**（[`crates/almide-perceus-belt/`](../../crates/almide-perceus-belt/)，有 CI 门禁，0 个 sorry）。它在一个小的 IR 片段上对所有权处理步骤建模，并证明了若干性质，其中包括：该变换会为它看到的每一次分配产出一次释放（`allHeapFreed`：在建模的片段中，每个堆绑定至少有一个 `Dec`；更强的精确平衡谓词，是每次构建的证书在真实程序上检查的内容）。它是关于*设计*的证明；覆盖*交付产物*的是每次构建的证书。推导本身是 [Perceus](https://www.microsoft.com/en-us/research/publication/perceus-garbage-free-reference-counting-with-reuse/) 式的：没有垃圾回收器，也没有停顿。见[规范](../specs/perceus.md)。

冻结的语言表面、一致性条款和破坏性变更政策见 [docs/STABILITY.md](../STABILITY.md)。可测量的稳定性判据是 [proofs/stability-closure.toml](../../proofs/stability-closure.toml)，每次 push 时都会报告。

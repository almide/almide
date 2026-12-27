//! Unit 6 stage 3: typed IR → structural wasm emission — the scalar-sum
//! slice (stage 2's scalar programs + Option/Result + match).
//!
//! Constitution (ARCHITECTURE.md §3/§6.6): binary emission via wasm-encoder
//! only — no WAT text, no string templates; block layout AND sum layout
//! derive from `almide-layout`; every module is validated before acceptance
//! (the wall, in the gate).
//!
//! Value model:
//!   - `Int`/`Int64` → wasm `i64`; `Bool` → `i32` (0/1); `String` → `i32`
//!     holding the BLOCK BASE address (payload/len derive from the layout
//!     crate — never a bare payload pointer, so header reads stay honest).
//!   - `Option[scalar]` → `i32`: `none` IS the layout's NULL_ADDR, `some`
//!     is a block whose payload holds the value slot (`OPTION_FIELD`).
//!     Nested Option is unrepresentable by design and refused.
//!   - `Result[scalar, scalar]` → `i32`: a tagged block (`SUM_TAG` 0=Ok
//!     1=Err, value at `SUM_FIELD`) — the shape user variants will
//!     generalise.
//!   - let/var binds and assigns become wasm locals; user functions with
//!     slice-typed signatures become real wasm functions (params = leading
//!     locals, direct calls, recursion free). A body that doesn't lower
//!     yet gets an `unreachable` stub; emission REFUSES the program iff
//!     such a stub is reachable from `main` (call-graph BFS).
//!   - `match` compiles to an if/else chain over pattern tests; arm-bind
//!     patterns load from the subject scratch local. Exhaustiveness is the
//!     checker's promise — the final arm still carries its test, with a
//!     LOUD `unreachable` if it ever fails. Guards are refused (own
//!     reason) until label-depth-free lowering for them lands.
//!   - `!` lowers to the ABORT form only (null/Err → trap): in a pure fn
//!     whose return is Option/Result, `!` PROPAGATES on the oracle
//!     (#1410 family), so those bodies are refused, never mis-lowered.
//!   - `and`/`or` SHORT-CIRCUIT via `if` blocks; the emitted-wasm itoa
//!     works in the NEGATIVE domain so `i64::MIN` never overflows;
//!     value-`if`/`match` result types are inferred before emission.
//!   - top-level lets lower as `main`'s eager prelude (observably
//!     identical while `main` is the only entry and cross-function global
//!     reads are refused).
//!
//! Type hints flow DOWN through `lower(e, want)`: `none` / `ok(x)` /
//! `err(x)` have no self-contained type, so binds, args, returns and match
//! arms pass their expectation into the expression.
//!
//! Memory map: `[0,12)` null guard · `[16,48)` itoa scratch · `[48,…)` the
//! literal pool · line buffer from `align16(pool_end)` (global 0) ·
//! bump-allocator heap after it (mutable global 1, `$alloc` grows memory,
//! OOM traps loud; blocks are never freed — sound for run-to-completion
//! programs).

use std::collections::{HashMap, HashSet};

use almide_ir::{IrExpr, IrExprKind, IrFunction, IrPattern, IrProgram, IrStmtKind, IrTopLet, VarId};
use almide_types::types::{Ty, TypeConstructorId};
use wasm_encoder::{Function, MemArg, ValType};

/// The staging room a host op's result must fit, in bytes (#2118/#2120).
///
/// The `to_wasi` transform parks op results in a fixed span between its data
/// base and the env.set overlay page; this is that span, declared HERE because
/// the emitter is what decides whether a call can be lowered at all, and
/// `crates/almide-wasi/src/lib.rs` asserts at compile time that its own
/// layout still denotes the same number. One limit, two readers, no comment
/// asking anyone to keep them in sync.
pub const WASI_STAGING_ROOM: i64 = 4 * 65536 - 1024;

#[derive(Debug)]
pub enum EmitError {
    /// This IR shape is outside the current slice. The reason string feeds
    /// the burn-up histogram — precise, greppable, shrink-only.
    Unsupported(String),
    /// E083 (#1996): the emitted exit operations of a function do not
    /// implement its checked ExitPlan. A COMPILER defect — never a wall
    /// (the build must not reroute a valid program around an ownership
    /// bug), never a source error (the text says so).
    OwnershipLowering(OwnDefect),
}

/// One E-OWN-LOWERING finding (exit_plan.rs `validate_exits`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnDefect {
    pub headline: String,
    pub function: String,
    pub value: String,
    pub expected: String,
    pub emitted: String,
}

impl std::fmt::Display for OwnDefect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "error[E083]: {}", self.headline)?;
        writeln!(f, "  --> fn `{}`", self.function)?;
        writeln!(f, "   = value: {}", self.value)?;
        writeln!(f, "   = expected: {}", self.expected)?;
        writeln!(f, "   = emitted: {}", self.emitted)?;
        write!(f, "   = compiler contract failure; no artifact emitted (run `almide explain E083`)")
    }
}

fn unsup<T>(what: &str) -> Result<T, EmitError> {
    Err(EmitError::Unsupported(what.to_string()))
}

mod bytes;
mod bytes_append;
mod kmp;
mod rem_test;
pub(crate) mod helper_sig;
mod runtime_push;
mod list_take;
mod match_take;
mod runtime_grow;
mod arm_rc;
mod fan_par;
pub mod fan_requests;
mod fan_flow;
mod fan_steps;
mod cut_points;
mod cut_callbacks;
pub mod decline_site;
mod imports;
mod param_borrow;
mod param_take;
mod borrow_need;
mod bytes_rw;
mod bytes_decl;
mod equal_run;
mod mirror_swap;
mod bytes_in_place;
mod bytes_copy;
mod bytes_recv;
mod bytes_split;
pub mod alloc_count;
pub mod canonical_alloc;
pub mod checked_alloc;
mod alloc_inline;
pub mod heap_cap;
pub mod host_exports;
/// The host op number space: every family's range, declared once (#4338).
pub mod host_ops;
pub mod witness;
pub mod cert_project;
mod witness_hooks;
mod field_witness;
mod str_bounds;
mod witness_unwrap;
mod calls;
mod http_call;
mod kv_call;
mod net_call;
mod calls_modules;
pub mod cells;
mod global_reach;
mod mut_private;
mod stride;
mod unroll;
mod collect;
mod collections;
mod collections_hof;
mod group_count;
mod guard_callback;
mod global_constants;
mod collections_set;
mod map_inplace;
mod map_holes;
mod map_index;
mod map_index_deep;
mod map_merge;
mod map_ordered;
mod map_remove;
mod set_insert;
mod program_tables;
pub(crate) use program_tables::{build_globals, collect_program_fns};
mod emit;
mod emit_top_lets_init;
pub use emit::{copy_sites, debug_lines, emit_library_with_ops, emit_program, emit_program_with_ops, package_keys};
mod emitter;
mod emitter_values;
mod emitter_vars;
mod patterns;
mod prim;
mod prim_shape;
mod runtime;
mod runtime_alloc;
mod deep_walk;
mod runtime_large;
mod runtime_line;
mod line_bounded;
mod runtime_str;
mod mut_inline;
pub use mut_inline::{emit_keeping_mut_calls, mut_loop_sites};
mod placed_bufs;
mod placed_lower;
pub use placed_bufs::BufMemoryGuard;
mod record_locals;
mod loop_sums;
mod read_group;
mod record_answer;
mod record_params;
mod scalar_answer;
mod scalar_ext;
mod data;
mod assembly;
pub(crate) use assembly::*;
mod equality;
pub(crate) mod func;
pub(crate) use func::*;
pub(crate) mod ty;
pub(crate) use ty::*;
mod list;
mod list_flat;
mod list_comb;
mod list_edit;
mod list_search;
mod list_fuse;
mod list_enumerate_fold;
mod list_range_head;
mod list_mut;
mod list_order;
mod list_sort;
mod string_scan;
mod len_hoist;
mod room_limit;
mod int_range;
mod cow_hoist;
mod stmts;
mod stmts_index;
mod stmts_append;
mod writeback_move;
mod carrier_release;
mod rebind_move;
mod tail_append;
mod concat_dying;
mod string_ext;
pub(crate) mod work;
pub(crate) use work::*;
mod display;
mod matrix;
mod matrix_elem;
mod matrix_kernels;
mod matrix_load;
mod matrix_ops;
mod matrix_prod;
mod matrix_shape;
mod binop;
mod fan;
mod fs;
mod fs_meta;
mod host_env;
mod host_read_all;
mod host_text;
mod host_read_line;
mod newtype;
mod extern_region;
mod region_export;
mod arg_rebind;
mod arg_temps;
mod arm;
pub(crate) use arm::{ArgMode, ArmResult, Lowered, Own};
mod exit_plan;
pub use exit_plan::{test_omit_exit_record, test_omit_first_release};
pub use calls_modules::test_novel_callback_arm;
pub use inline_calls::{reader_sites, writer_sites};
pub use fs_meta::{ABORT_SITE_OPS, OP_ABORT_SITE_RUN, OP_ABORT_SITE_SELECTED};
mod fuel;
mod inline_calls;
mod ranges;
mod rc_ownership;
mod rc_shape;
mod region;
mod sums;
mod random;
mod fs_range;
mod testing;
mod tco;
mod types_table;
mod used_locals;
mod value;
pub use value::{EMITTER_IMPLIED_SURFACES, VALUE_HELPER_ANCHOR, VALUE_SELFHOST_HELPERS};
pub use whitelist::registry_impl_admitted;
mod utf8_helpers;
pub use utf8_helpers::emit_errtext_multibyte;
mod json_helpers;
mod value_helpers;
mod value_set_path;
mod whitelist;

use collect::collect_binds;
use emitter::{HOLD_F64_POOL, HOLD_I32_POOL, HOLD_I64_POOL};
use runtime::*;
use runtime_str::*;
use types_table::TypeTable;

const ITOA_END: u32 = 48;
const FREELIST_BASE: u32 = ITOA_END;
const FREELIST_CLASSES: u32 = 13;
const POOL_START: u32 = FREELIST_BASE + 16 * 4;
const LINE_BUF_MIN: u64 = 65536;

const F_PRINTLN_IMPORT: u32 = 0;
const F_EPRINTLN_IMPORT: u32 = 1;
const F_EXIT_IMPORT: u32 = 2;
const F_FS_CALL: u32 = 3;
const F_HOST_READ: u32 = 4;
const F_PRINTLN_BLOCK: u32 = 5;
const F_EPRINTLN_BLOCK: u32 = 6;
const F_APPEND_COPY: u32 = 7;
const F_ITOA: u32 = 8;
const F_APPEND_I64: u32 = 9;
const F_APPEND_BOOL: u32 = 10;
const F_ALLOC: u32 = 11;
const F_INT_TO_STRING: u32 = 12;
const F_CONCAT: u32 = 13;
const F_STR_EQ: u32 = 14;
const F_LIST_GET_8: u32 = 15;
const F_LIST_GET_4: u32 = 16;
const F_LIST_PUSH_8: u32 = 17;
const F_LIST_PUSH_4: u32 = 18;
const F_LIST_JOIN: u32 = 19;
const F_BLOCK_COPY: u32 = 20;
const F_BUF_TO_BLOCK: u32 = 21;
const F_STR_LEN_CHARS: u32 = 22;
const F_SCAN_W64: u32 = 23;
const F_SCAN_W32: u32 = 24;
const F_SCAN_STR: u32 = 25;
const F_F16_TO_F64: u32 = 26;
const F_CP_OFF: u32 = 27;
const F_STR_SLICE: u32 = 28;
const F_STR_REPEAT: u32 = 29;
const F_STR_CMP: u32 = 30;
const F_STR_REPLACE: u32 = 31;
const F_COPY: u32 = 32;
const F_FREE: u32 = 33;
const F_INC: u32 = 34;
const F_DEC_FLAT: u32 = 35;
const F_COW: u32 = 36;
const F_STR_APPEND: u32 = 37;
const F_BYTES_PUSH: u32 = 38;
const F_LINE_GROW: u32 = 39;
const F_LINE_PRINTLN: u32 = 40;
const F_LINE_EPRINTLN: u32 = 41;
const F_FN_BASE: u32 = 42;
const T_MAIN: u32 = 4;
const T_FN_BASE: u32 = 18;
const G_LINE_START: u32 = 0;
const G_HEAP: u32 = 1;
const G_LINE_CURSOR: u32 = 2;
const G_LINE_END: u32 = 3;
const G_DET_FUEL: u32 = 4;
const G_DET_ENTRY: u32 = 5;
const G_T_DEADLINE: u32 = 9;
const G_T_HIT: u32 = 10;
const G_T_VERDICT: u32 = 11;
const G_DET_VERDICT: u32 = 6;
const G_DET_SPEND: u32 = 7;
const G_DET_DEPTH: u32 = 8;
const G_LINE_DELTA: u32 = 12;
const G_LINE_ROOM: u32 = 13;
const G_MAPIDX: u32 = 14;
const G_HEAP_HIGH: u32 = 15;
const G_FIXED_COUNT: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Scalar {
    Int,
    Float,
    Bool,
    Str,
    Bytes,
}

impl Scalar {
    fn val_type(self) -> ValType {
        match self {
            Scalar::Int => ValType::I64,
            Scalar::Float => ValType::F64,
            Scalar::Bool | Scalar::Str | Scalar::Bytes => ValType::I32,
        }
    }

    fn slot_size(self) -> u32 {
        match self {
            Scalar::Int | Scalar::Float => 8,
            Scalar::Bool | Scalar::Str | Scalar::Bytes => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ETy(u32);

impl ETy {
    pub(crate) fn from_index(i: usize) -> ETy {
        ETy(i as u32)
    }

    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SliceTy {
    Scalar(Scalar),
    Option(ETy),
    Result(ETy, ETy),
    List(ETy),
    Map(ETy, ETy),
    Set(ETy),
    Tuple(u32),
    Named(u32),
    Fn(u32),
    Unit,
    Value,
    Matrix,
}

const STR: SliceTy = SliceTy::Scalar(Scalar::Str);
const INT: SliceTy = SliceTy::Scalar(Scalar::Int);
const BOOL: SliceTy = SliceTy::Scalar(Scalar::Bool);
const FLOAT: SliceTy = SliceTy::Scalar(Scalar::Float);

impl SliceTy {
    fn val_type(self) -> ValType {
        match self {
            SliceTy::Scalar(s) => s.val_type(),
            SliceTy::Option(_)
            | SliceTy::Result(..)
            | SliceTy::List(_)
            | SliceTy::Map(..)
            | SliceTy::Set(_)
            | SliceTy::Tuple(_)
            | SliceTy::Named(_)
            | SliceTy::Fn(_)
            | SliceTy::Unit
            | SliceTy::Value
            | SliceTy::Matrix => ValType::I32,
        }
    }

    fn heap_param(self, types: &TypeTable) -> Option<Option<u32>> {
        match self {
            SliceTy::Scalar(Scalar::Str | Scalar::Bytes) => Some(Some(1)),
            SliceTy::Scalar(_) | SliceTy::Fn(_) | SliceTy::Unit => None,
            SliceTy::List(e) => Some(Some(types.el(e).slot_size())),
            SliceTy::Option(_)
            | SliceTy::Result(..)
            | SliceTy::Map(..)
            | SliceTy::Set(_)
            | SliceTy::Tuple(_)
            | SliceTy::Named(_)
            | SliceTy::Value
            | SliceTy::Matrix => Some(None),
        }
    }

    fn slot_size(self) -> u32 {
        match self.val_type() {
            ValType::I64 | ValType::F64 => 8,
            _ => 4,
        }
    }
}

fn len_memarg() -> MemArg {
    MemArg { offset: u64::from(almide_layout::LEN.offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

fn slot_memarg(payload_relative: u32) -> MemArg {
    MemArg {
        offset: u64::from(almide_layout::PAYLOAD + payload_relative),
        align: 2,
        target: wasm_encoder::MemArgTarget::Memory(0), ordering: None,
    }
}

/// The strided range loops the emitter has produced so far in this process
/// (src/stride.rs) — what tests/strided_range.rs reads.
pub fn strided_loops_emitted() -> u64 {
    stride::fired()
}

struct FnInfo {
    wasm_index: u32,
    params: Vec<SliceTy>,
    ret: Option<SliceTy>,
    refuse: Option<String>,
    param_owned: Vec<bool>,
    yields_address: bool,
    param_mut: Vec<bool>,
    param_mut_decl: Vec<bool>,
    import: Option<(String, String)>,
    scoped_entry: bool,
    diverges: bool,
}

struct FnTable {
    by_name: HashMap<String, usize>,
    impl_index: HashMap<String, usize>,
    infos: Vec<FnInfo>,
}

pub(crate) struct Ctx<'a> {
    pub(crate) table: &'a FnTable,
    pub(crate) types: &'a TypeTable,
    pub(crate) work: &'a FnWork,
    pub(crate) globals: &'a HashMap<GVar, (u32, SliceTy)>,
    pub(crate) global_constants: &'a HashMap<crate::GVar, i64>,
    pub(crate) var_name: &'a dyn Fn(u32, VarId) -> Option<String>,
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub(crate) enum TableEntry {
    Fn(usize),
    Adapter { target: usize, raw: SliceTy },
    Lambda(u32),
    Direct(u32),
}

#[derive(Clone)]
pub(crate) struct LiftedLambda {
    pub(crate) site_name: Option<String>,
    pub(crate) params: Vec<(VarId, SliceTy)>,
    pub(crate) ret: Option<SliceTy>,
    pub(crate) effect_raw: Option<SliceTy>,
    pub(crate) body: IrExpr,
    pub(crate) captures: Vec<(VarId, SliceTy, u32, bool)>,
    pub(crate) var_space: u32,
    pub(crate) cur_module: Option<String>,
    pub(crate) charge_hop: bool,
}

pub(crate) const ENV_DROP_OFF: u32 = 4;

type WasmSig = (Vec<ValType>, Option<ValType>);
type LoweredLifted = (Vec<ValType>, Option<ValType>, Function, HashSet<usize>);

fn registry_impl_names() -> &'static std::collections::HashSet<&'static str> {
    use std::sync::OnceLock;
    static NAMES: OnceLock<std::collections::HashSet<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| {
        almide_types::self_host_registry::self_host_runtime()
            .iter()
            .flat_map(|(_, maps)| maps.iter())
            .map(|(impl_fn, _)| *impl_fn)
            .collect()
    })
}

fn pattern_irrefutable(p: &IrPattern) -> bool {
    match p {
        IrPattern::Wildcard | IrPattern::Bind { .. } => true,
        IrPattern::As { inner, .. } => pattern_irrefutable(inner),
        IrPattern::Tuple { elements } => elements.iter().all(pattern_irrefutable),
        _ => false,
    }
}

pub(crate) use almide_ir::top_let_storage::GVar;

#[derive(Clone)]
pub(crate) struct InitLet {
    pub(crate) space: u32,
    pub(crate) module: Option<String>,
    pub(crate) tl: IrTopLet,
}

#[cfg(test)]
mod copy_helper_tests;

#[cfg(test)]
mod bytes_copy_tests;

#[cfg(test)]
mod key_helper_tests;

#[cfg(test)]
mod pool_string_capacity_tests;

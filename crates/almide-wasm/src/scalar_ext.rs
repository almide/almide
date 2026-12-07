//! Scalar surface extensions (clamp family, float.sign, env.args) —
//! native intrinsic cells, semantics verbatim from runtime/rs.

use almide_ir::{CallTarget, IrExpr};
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn lower_scalar_ext(
        &mut self,
        target: &CallTarget,
        args: &[IrExpr],
    ) -> Result<Option<Option<Lowered>>, EmitError> {
        let CallTarget::Module { module, func, .. } = target else {
            return Ok(None);
        };
        let out = match (module.as_str(), func.as_str(), args) {
            ("int" | "float", "clamp", [n, lo, hi]) => {
                Some(Lowered::owned(self.lower_scalar_clamp(module.as_str() == "int", n, lo, hi)?))
            }
            // f64::signum: ±1 by SIGN BIT (so sign(-0) = -1, sign(+0) = 1),
            // NaN stays NaN.
            ("float", "sign", [n]) => {
                self.lower_arg(n, Some(FLOAT), ArgMode::Borrow)?;
                let h = self.hold_f64()?;
                let mut i = self.f.instructions();
                i.local_set(h);
                i.local_get(h).local_get(h).f64_ne();
                i.if_(BlockType::Result(ValType::F64));
                i.local_get(h);
                i.else_();
                i.f64_const(1.0.into()).local_get(h).f64_copysign();
                i.end();
                let _ = i;
                self.release_f64();
                Some(Lowered::scalar(FLOAT))
            }
            // C-210: NaN OBSERVATION IS CANONICAL — to_bits collapses every
            // NaN to 0x7FF8000000000000; non-NaN bits stay raw.
            ("float", "to_bits", [x]) => {
                self.lower_arg(x, Some(FLOAT), ArgMode::Borrow)?;
                let h = self.hold_f64()?;
                let mut i = self.f.instructions();
                i.local_set(h);
                i.local_get(h).local_get(h).f64_ne();
                i.if_(BlockType::Result(ValType::I64));
                i.i64_const(0x7FF8_0000_0000_0000_u64 as i64);
                i.else_();
                i.local_get(h).i64_reinterpret_f64();
                i.end();
                let _ = i;
                self.release_f64();
                Some(Lowered::scalar(INT))
            }
            // The smuggling door C-210 tolerates: bits go in RAW (payload
            // NaNs live internally; only observation canonicalizes).
            ("int", "__bits_to_float", [x]) => {
                self.lower_arg(x, Some(INT), ArgMode::Borrow)?;
                self.f.instructions().f64_reinterpret_i64();
                Some(Lowered::scalar(FLOAT))
            }
            // IEEE-754 requires sqrt correctly rounded: wasm f64.sqrt and
            // Rust's `f64::sqrt` are the SAME function, bit for bit — except
            // the NaN a negative x MANUFACTURES, whose sign is the host's
            // (x86 -NaN, aarch64 +NaN). That one is the fixed +qNaN
            // 0x7FF8000000000000 (C-055), as runtime/rs: `select(abs r, r,
            // -x > x)` — f64.sqrt's NaN carries the canonical payload, `abs`
            // clears the sign, and `-x > x` (x < 0 without an 8-byte f64
            // constant) is false for -0.0 and for a NaN x, which pass through.
            ("math", "sqrt", [x]) => {
                self.lower_arg(x, Some(FLOAT), ArgMode::Borrow)?;
                let h = self.hold_f64()?;
                let r = self.hold_f64()?;
                let mut i = self.f.instructions();
                i.local_tee(h).f64_sqrt().local_tee(r).f64_abs().local_get(r);
                i.local_get(h).f64_neg().local_get(h).f64_gt();
                i.select();
                let _ = i;
                self.release_f64();
                self.release_f64();
                Some(Lowered::scalar(FLOAT))
            }
            ("float", "max" | "min", [a, b]) => {
                Some(Lowered::scalar(self.lower_float_min_max(func.as_str() == "max", a, b)?))
            }
            // Same square-and-multiply (wrapping) + negative-exponent
            // abort as the `**` operator — one definition, two spellings.
            ("math", "__pow", [b, e]) => Some(Lowered::scalar(self.lower_pow_int(b, e)?)),
            // `n as f64` IS f64.convert_i64_s (IEEE round-to-nearest-even)
            // — int.__raw_to_float with the module spelled the other way.
            ("float", "__from_int", [n]) | ("int", "__to_float64", [n]) => {
                self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
                self.f.instructions().f64_convert_i64_s();
                Some(Lowered::scalar(FLOAT))
            }
            ("int", "band" | "bor" | "bxor" | "bshl" | "bshr" | "wrap_add" | "wrap_sub"
                | "wrap_mul" | "bnot", _) => {
                return self.lower_int_bitops(func.as_str(), args).map(Some);
            }
            ("int", "bshr_logical", [a, n]) => {
                self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
                self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
                self.f.instructions().i64_shr_u();
                Some(Lowered::scalar(INT))
            }
            // A sized type's bit and wrapping family, one instruction each
            // instead of a call to its self-hosted body.
            (m, f @ ("band" | "bor" | "bxor" | "bnot" | "bshl" | "bshr" | "wrap_add" | "wrap_sub" | "wrap_mul"), _)
                if sized_width(m).is_some() =>
            {
                return self.lower_sized_int_ops(m, f, args).map(Some);
            }
            ("int", "count_leading_zeros", [a]) => {
                self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
                self.f.instructions().i64_clz();
                Some(Lowered::scalar(INT))
            }
            ("int", "count_trailing_zeros", [a]) => {
                self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
                self.f.instructions().i64_ctz();
                Some(Lowered::scalar(INT))
            }
            // The constants, as the constants (#2980): a call to a
            // zero-argument self-hosted fn per use put a call site in every
            // loop that names them (listbuild's per-iteration `math.pi()`).
            // The bits are the ones stdlib/math_float.almd's literals parse
            // to, which are std's.
            ("math", "pi", []) => {
                self.f.instructions().f64_const(std::f64::consts::PI.into());
                Some(Lowered::scalar(FLOAT))
            }
            ("math", "e", []) => {
                self.f.instructions().f64_const(std::f64::consts::E.into());
                Some(Lowered::scalar(FLOAT))
            }
            ("float", "round", [x]) => {
                self.lower_float_round(x)?;
                Some(Lowered::scalar(FLOAT))
            }
            // f64.ceil is IEEE-exact on both targets.
            ("float", "ceil", [x]) => {
                self.lower_arg(x, Some(FLOAT), ArgMode::Borrow)?;
                self.f.instructions().f64_ceil();
                Some(Lowered::scalar(FLOAT))
            }
            ("float", "is_infinite", [x]) => {
                self.lower_arg(x, Some(FLOAT), ArgMode::Borrow)?;
                let mut i = self.f.instructions();
                i.f64_abs().f64_const(f64::INFINITY.into()).f64_eq();
                let _ = i;
                Some(Lowered::scalar(BOOL))
            }
            // Branchless (x ^ (x>>63)) - (x>>63): i64::MIN stays i64::MIN,
            // the release-build native wrap.
            ("int", "abs", [n]) => {
                self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
                let h = self.hold_i64()?;
                let hm = self.hold_i64()?;
                let mut i = self.f.instructions();
                i.local_tee(h).i64_const(63).i64_shr_s().local_set(hm);
                i.local_get(h).local_get(hm).i64_xor().local_get(hm).i64_sub();
                let _ = i;
                self.release_i64();
                self.release_i64();
                Some(Lowered::scalar(INT))
            }
            _ => return Ok(None),
        };
        Ok(Some(out))
    }

    /// `float.round` inline (#2980) — stdlib/float_round.almd's exact
    /// algorithm, op for op, without its two calls: `t = x >= 0 ? floor(x)
    /// : ceil(x)` (a select; NaN compares false and takes ceil, as the
    /// self-hosted `if` does), the fraction `|x - t|` is exact, a half or
    /// more steps `t` one unit away from zero, and the result carries
    /// `x`'s sign (round(-0.4) = -0.0, as `f64::round`). ±inf and NaN fall
    /// through unchanged: `inf - inf` is NaN and a NaN compare is false.
    fn lower_float_round(&mut self, x: &IrExpr) -> Result<(), EmitError> {
        self.lower_arg(x, Some(FLOAT), ArgMode::Borrow)?;
        let hx = self.hold_f64()?;
        let ht = self.hold_f64()?;
        let mut i = self.f.instructions();
        // t = x >= 0 ? floor(x) : ceil(x), as a select — f64.trunc would be
        // one op, but it is outside the closed set the wasm VM accepts
        // (#865), and floor/ceil are what the self-hosted body runs.
        i.local_tee(hx).f64_floor();
        i.local_get(hx).f64_ceil();
        i.local_get(hx).f64_const(0.0.into()).f64_ge();
        i.select().local_set(ht);
        // select(t + copysign(1, x), t, |x - t| >= 0.5)
        i.local_get(ht).f64_const(1.0.into()).local_get(hx).f64_copysign().f64_add();
        i.local_get(ht);
        i.local_get(hx).local_get(ht).f64_sub().f64_abs().f64_const(0.5.into()).f64_ge();
        i.select();
        i.local_get(hx).f64_copysign();
        let _ = i;
        self.release_f64();
        self.release_f64();
        Ok(())
    }

    /// T6: an inverted range (float: NaN bounds too, via !(lo<=hi))
    /// dies with the one-line clamp message; the clamp itself is
    /// Rust's COMPARISON chain, not wasm min/max — f64::clamp
    /// keeps -0.0 when lo is +0.0 (compares, never sign-joins).
    fn lower_scalar_clamp(
        &mut self,
        is_int: bool,
        n: &IrExpr,
        lo: &IrExpr,
        hi: &IrExpr,
    ) -> Result<SliceTy, EmitError> {
        let want = if is_int { INT } else { FLOAT };
        self.lower_arg(n, Some(want), ArgMode::Borrow)?;
        let hn = if is_int { self.hold_i64()? } else { self.hold_f64()? };
        self.f.instructions().local_set(hn);
        self.lower_arg(lo, Some(want), ArgMode::Borrow)?;
        let hlo = if is_int { self.hold_i64()? } else { self.hold_f64()? };
        self.f.instructions().local_set(hlo);
        self.lower_arg(hi, Some(want), ArgMode::Borrow)?;
        let hhi = if is_int { self.hold_i64()? } else { self.hold_f64()? };
        let msg = self.pool.intern("Error: clamp requires min <= max");
        {
            let mut i = self.f.instructions();
            i.local_set(hhi);
            i.local_get(hlo).local_get(hhi);
            if is_int {
                i.i64_le_s();
            } else {
                i.f64_le();
            }
            i.i32_eqz().if_(BlockType::Empty);
            i.i32_const(msg as i32).call(F_EPRINTLN_BLOCK).unreachable();
            i.end();
            // if n < lo { lo } else if n > hi { hi } else { n }
            let vt = if is_int { ValType::I64 } else { ValType::F64 };
            i.local_get(hn).local_get(hlo);
            if is_int {
                i.i64_lt_s();
            } else {
                i.f64_lt();
            }
            i.if_(BlockType::Result(vt));
            i.local_get(hlo);
            i.else_();
            i.local_get(hn).local_get(hhi);
            if is_int {
                i.i64_gt_s();
            } else {
                i.f64_gt();
            }
            i.if_(BlockType::Result(vt));
            i.local_get(hhi);
            i.else_();
            i.local_get(hn);
            i.end();
            i.end();
        }
        for _ in 0..3 {
            if is_int {
                self.release_i64();
            } else {
                self.release_f64();
            }
        }
        Ok(want)
    }

    /// NaN-IGNORING min/max (native chain verbatim; C-306 side): one NaN
    /// yields the OTHER operand, equal operands yield `a` — so
    /// f64.min/max (NaN-propagating, -0-sign-joining) is wrong on both
    /// counts and a comparison+select is used instead.
    fn lower_float_min_max(
        &mut self,
        is_max: bool,
        a: &IrExpr,
        b: &IrExpr,
    ) -> Result<SliceTy, EmitError> {
        self.lower_arg(a, Some(FLOAT), ArgMode::Borrow)?;
        let ha = self.hold_f64()?;
        self.f.instructions().local_set(ha);
        self.lower_arg(b, Some(FLOAT), ArgMode::Borrow)?;
        let hb = self.hold_f64()?;
        let mut i = self.f.instructions();
        i.local_set(hb);
        i.local_get(ha).local_get(ha).f64_ne();
        i.if_(BlockType::Result(ValType::F64));
        i.local_get(hb);
        i.else_();
        i.local_get(hb).local_get(hb).f64_ne();
        i.if_(BlockType::Result(ValType::F64));
        i.local_get(ha);
        i.else_();
        // Strict winner, else the TIE branch. IEEE-754-2019 zero ordering
        // (C-049, ALS-T23): a ±0 tie resolves by SIGN — min = -0.0, max =
        // +0.0, commutative — computed as the bitwise OR (min: either
        // sign bit wins) / AND (max: both must be negative) of the two
        // payloads, which is the identity on non-zero equal ties.
        i.local_get(ha).local_get(hb);
        if is_max {
            i.f64_gt();
        } else {
            i.f64_lt();
        }
        i.if_(BlockType::Result(ValType::F64));
        i.local_get(ha);
        i.else_();
        i.local_get(hb).local_get(ha);
        if is_max {
            i.f64_gt();
        } else {
            i.f64_lt();
        }
        i.if_(BlockType::Result(ValType::F64));
        i.local_get(hb);
        i.else_();
        i.local_get(ha).i64_reinterpret_f64();
        i.local_get(hb).i64_reinterpret_f64();
        if is_max {
            i.i64_and();
        } else {
            i.i64_or();
        }
        i.f64_reinterpret_i64();
        i.end();
        i.end();
        i.end();
        i.end();
        let _ = i;
        self.release_f64();
        self.release_f64();
        Ok(FLOAT)
    }

    /// The int bit family + the 64-bit wrap pair — split from
    /// lower_scalar_ext for the complexity budget.
    fn lower_int_bitops(
        &mut self,
        func: &str,
        args: &[IrExpr],
    ) -> ArmResult {
        match (func, args) {
            ("band" | "bor" | "bxor" | "bshl" | "bshr", [a, b]) => {
                self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
                self.lower_arg(b, Some(INT), ArgMode::Borrow)?;
                let mut i = self.f.instructions();
                match func {
                    "band" => i.i64_and(),
                    "bor" => i.i64_or(),
                    "bxor" => i.i64_xor(),
                    "bshl" => i.i64_shl(),
                    _ => i.i64_shr_s(),
                };
                Ok(Some(Lowered::scalar(INT)))
            }
            // #1423 stage 4: the pure bit family's unary — semantics
            // verbatim from stdlib/int_wrap.almd (`bnot(n) = bxor(n, -1)`).
            ("bnot", [a]) => {
                self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
                self.f.instructions().i64_const(-1).i64_xor();
                Ok(Some(Lowered::scalar(INT)))
            }
            // The 64-bit register (R-int-12): i64.add / i64.sub / i64.mul
            // already wrap (wrap_sub's body is two wrap_adds over bnot(b)).
            ("wrap_add" | "wrap_sub" | "wrap_mul", [a, b]) => {
                self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
                self.lower_arg(b, Some(INT), ArgMode::Borrow)?;
                let mut i = self.f.instructions();
                match func {
                    "wrap_mul" => i.i64_mul(),
                    "wrap_sub" => i.i64_sub(),
                    _ => i.i64_add(),
                };
                Ok(Some(Lowered::scalar(INT)))
            }
            _ => unsup(&format!("call:int.{func}")),
        }
    }

    /// A sized type's bit and wrapping family (R-sized-10), split from
    /// lower_scalar_ext for the complexity budget. The i64 slot already
    /// holds the value in its width (sign-extended for a signed type,
    /// zero-extended for an unsigned one, the bit pattern for a 64-bit one),
    /// so and / or / xor of two such values, a signed not, and a right shift
    /// stay in it; a left shift, an unsigned not and the wrapping arithmetic
    /// are re-wrapped to the width, as the bodies' `int.__to_*` does. A shift
    /// count is taken mod the width: for a power-of-two width that is
    /// `n & (width - 1)`, a negative n included (i64.shl / i64.shr_* take it
    /// mod 64 themselves). The right shift sign-fills a signed type and
    /// zero-fills an unsigned one, UInt64 included.
    fn lower_sized_int_ops(&mut self, module: &str, func: &str, args: &[IrExpr]) -> ArmResult {
        let Some((width, signed)) = sized_width(module) else {
            return unsup(&format!("call:{module}.{func}"));
        };
        match (func, args) {
            ("bnot", [a]) => {
                self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
                self.f.instructions().i64_const(-1).i64_xor();
                if !signed {
                    self.emit_width_wrap(width, signed);
                }
            }
            ("band" | "bor" | "bxor" | "wrap_add" | "wrap_sub" | "wrap_mul", [a, b]) => {
                self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
                self.lower_arg(b, Some(INT), ArgMode::Borrow)?;
                let mut i = self.f.instructions();
                match func {
                    "band" => i.i64_and(),
                    "bor" => i.i64_or(),
                    "bxor" => i.i64_xor(),
                    "wrap_add" => i.i64_add(),
                    "wrap_sub" => i.i64_sub(),
                    _ => i.i64_mul(),
                };
                if func.starts_with("wrap_") {
                    self.emit_width_wrap(width, signed);
                }
            }
            ("bshl" | "bshr", [a, n]) => {
                self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
                self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
                let mut i = self.f.instructions();
                if width < 64 {
                    i.i64_const(i64::from(width) - 1).i64_and();
                }
                match (func, signed) {
                    ("bshl", _) => {
                        i.i64_shl();
                        self.emit_width_wrap(width, signed);
                    }
                    (_, true) => {
                        i.i64_shr_s();
                    }
                    (_, false) => {
                        i.i64_shr_u();
                    }
                }
            }
            _ => return unsup(&format!("call:{module}.{func}")),
        }
        Ok(Some(Lowered::scalar(INT)))
    }

    /// Re-wrap the i64 on the stack to a sized type's width: sign-extend a
    /// signed one, mask an unsigned one; a 64-bit one is already its width.
    fn emit_width_wrap(&mut self, width: u32, signed: bool) {
        let mut i = self.f.instructions();
        match (width, signed) {
            (64, _) => {}
            (8, true) => {
                i.i64_extend8_s();
            }
            (16, true) => {
                i.i64_extend16_s();
            }
            (_, true) => {
                i.i64_extend32_s();
            }
            (_, false) => {
                i.i64_const(((1u64 << width) - 1) as i64).i64_and();
            }
        }
    }
}

/// (bits, signed) of a sized integer module's type.
fn sized_width(module: &str) -> Option<(u32, bool)> {
    match module {
        "int8" => Some((8, true)),
        "int16" => Some((16, true)),
        "int32" => Some((32, true)),
        "int64" => Some((64, true)),
        "uint8" => Some((8, false)),
        "uint16" => Some((16, false)),
        "uint32" => Some((32, false)),
        "uint64" => Some((64, false)),
        _ => None,
    }
}

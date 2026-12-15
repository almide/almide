use almide_ir::{CallTarget, IrExpr, IrExprKind, IrStringPart};

use almide_types::types::Ty;

use crate::emitter::Emitter;
use crate::*;

const INT_DISPLAY_MAX: u64 = 20;
const BOOL_DISPLAY_MAX: u64 = 5;

fn int_to_string_arg(e: &IrExpr) -> Option<&IrExpr> {
    match &e.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
            if module.as_str() == "int" && func.as_str() == "to_string" && args.len() == 1 =>
        {
            Some(&args[0])
        }
        _ => None,
    }
}

fn sole_int_display(arg: &IrExpr) -> Option<&IrExpr> {
    let part = match &arg.kind {
        IrExprKind::StringInterp { parts } => match parts.as_slice() {
            [IrStringPart::Expr { expr }] => expr,
            _ => return None,
        },
        _ => arg,
    };
    match int_to_string_arg(part) {
        Some(inner) => Some(inner),
        None if matches!(arg.kind, IrExprKind::StringInterp { .. }) && part.ty == Ty::Int => Some(part),
        None => None,
    }
}

fn spend(budget: &mut Option<u64>, n: u64) -> bool {
    match *budget {
        Some(rem) if n <= rem => {
            *budget = Some(rem - n);
            true
        }
        _ => {
            *budget = None;
            false
        }
    }
}

impl Emitter<'_> {
    fn bounded_rewrite(&self, applies: bool) -> bool {
        let on = applies && self.work.bounded_lines.get();
        if on {
            self.work.bounded_fired.set(true);
        }
        on
    }

    fn build_is_outermost(&self) -> bool {
        self.bounded_rewrite(self.in_main && self.build_depth == 0)
    }

    pub(crate) fn lower_int_line(&mut self, arg: &IrExpr, import: u32) -> Result<bool, EmitError> {
        let Some(e) = sole_int_display(arg).filter(|_| self.bounded_rewrite(true)) else { return Ok(false) };
        let helper = self.work.helper(Helper::PrintI64 { import });
        self.arm_scope(|em| {
            em.lower_arg(e, Some(INT), ArgMode::Borrow)?;
            em.f.instructions().call(helper);
            Ok(())
        })?;
        Ok(true)
    }

    pub(crate) fn lower_interp_build(&mut self, parts: &[IrStringPart]) -> Result<u32, EmitError> {
        let start = self.hold_i32()?;
        let outermost = self.build_is_outermost();
        let origin = if outermost { G_LINE_START } else { G_LINE_CURSOR };
        self.f
            .instructions()
            .global_get(origin)
            .local_tee(start)
            .local_set(self.cursor_local);
        let mut budget = outermost.then_some(LINE_BUF_MIN);
        self.build_depth += 1;
        let out = parts.iter().try_for_each(|part| self.lower_interp_part(part, &mut budget));
        self.build_depth -= 1;
        out.map(|()| start)
    }

    fn lower_interp_part(&mut self, part: &IrStringPart, budget: &mut Option<u64>) -> Result<(), EmitError> {
        match part {
            IrStringPart::Lit { value } => {
                if value.is_empty() {
                    return Ok(());
                }
                let base = self.pool.intern(value);
                let len = value.len();
                let append = if spend(budget, len as u64) { self.raw_append_helper(None) } else { F_APPEND_COPY };
                self.f
                    .instructions()
                    .local_get(self.cursor_local)
                    .i32_const((base + almide_layout::PAYLOAD) as i32)
                    .i32_const(len as i32)
                    .call(append)
                    .local_set(self.cursor_local);
            }
            IrStringPart::Expr { expr } => {
                self.f
                    .instructions()
                    .local_get(self.cursor_local)
                    .global_set(G_LINE_CURSOR);
                let got = self.lower(expr, None)?;
                let src = if self.rc_owned_result(expr) { None } else { self.witness_src_local(expr) };
                self.display_src = src;
                let r = self.append_display_part(got, budget, &expr.ty);
                self.display_src = None;
                r?;
            }
        }
        Ok(())
    }

    fn append_display_part(&mut self, got: SliceTy, budget: &mut Option<u64>, ir: &Ty) -> Result<(), EmitError> {
        let bound = match got {
            INT => INT_DISPLAY_MAX,
            BOOL => BOOL_DISPLAY_MAX,
            _ => {
                *budget = None;
                return self.emit_display_value(got, false, Some(ir));
            }
        };
        if !spend(budget, bound) || *ir == Ty::UInt64 {
            return self.emit_display_value(got, false, Some(ir));
        }
        let helper = self.raw_append_helper(Some(got));
        let scratch = if got == INT { self.scr_i64_local } else { self.tmp_i32_local };
        self.f.instructions().local_set(scratch);
        self.f
            .instructions()
            .local_get(self.cursor_local)
            .local_get(scratch)
            .call(helper)
            .local_set(self.cursor_local);
        Ok(())
    }

    fn raw_append_helper(&mut self, ty: Option<SliceTy>) -> u32 {
        let raw = self.work.helper(Helper::AppendRaw);
        match ty {
            Some(INT) => self.work.helper(Helper::AppendI64Raw),
            Some(_) => {
                let true_base = self.pool.intern("true");
                let false_base = self.pool.intern("false");
                self.work.helper(Helper::AppendBoolRaw { true_base, false_base })
            }
            None => raw,
        }
    }
}

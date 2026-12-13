use crate::emitter::Emitter;

impl Emitter<'_> {
    pub(crate) fn witness_guard_splits(&self, arm: &almide_ir::IrMatchArm) -> bool {
        self.witness.is_some() && arm.guard.as_ref().is_some_and(crate::witness::binds_a_local)
    }

    pub(crate) fn witness_verdict_open(&mut self, split: bool) {
        if split {
            self.witness_branch_open();
            self.witness_branch_arm();
        }
    }

    pub(crate) fn witness_verdict_close(&mut self, split: bool, failed: Option<u64>) {
        if split {
            self.witness_branch_arm();
            self.witness_branch_anchor(failed);
            self.witness_branch_close();
        }
    }

    pub(crate) fn witness_select_open(&mut self, split: bool) {
        if split {
            self.witness_branch_open();
            self.witness_branch_arm();
        }
    }

    pub(crate) fn witness_select_close(&mut self, split: bool) {
        if split {
            self.witness_branch_close();
        }
    }

    fn witness_if_sources(&self, value: &almide_ir::IrExpr) -> Option<Src> {
        let tail = crate::rc_ownership::rc_tail(value);
        let almide_ir::IrExprKind::If { then, else_, .. } = &tail.kind else {
            return None;
        };
        let source = |arm: &almide_ir::IrExpr| match self.witness_src_local(arm) {
            Some(l) => Some(Src::Local(l)),
            None if crate::witness_unwrap::is_extraction_view(arm) || self.witness_top_let_ty(arm).is_some() => Some(Src::View),
            None => self.witness_if_sources(arm),
        };
        let site = self.if_sites.get(&(tail as *const _)).copied();
        Some(Src::Select(site, Box::new([source(then)?, source(else_)?])))
    }

    pub(crate) fn witness_bind_select(&mut self, idx: u32, value: &almide_ir::IrExpr) -> bool {
        let Some(sources) = self.witness_if_sources(value) else { return false };
        let Some(w) = self.witness.as_mut() else { return true };
        record_select(w, &sources, &mut |w, src| match src {
            Some(l) if w.bind_alias(idx, l) => {}
            Some(_) => w.poison(),
            None => w.bind_view(idx),
        });
        true
    }

    pub(crate) fn witness_share_select(&mut self, e: &almide_ir::IrExpr) -> bool {
        let Some(sources) = self.witness_if_sources(e) else { return false };
        let Some(w) = self.witness.as_mut() else { return true };
        record_select(w, &sources, &mut |w, src| match src {
            Some(l) if w.arg_share_move(l) => {}
            Some(_) => w.poison(),
            None => w.view_share_move(),
        });
        true
    }
}

enum Src {
    Local(u32),
    View,
    Select(Option<(u64, [Option<u64>; 2])>, Box<[Src; 2]>),
}

fn record_select(w: &mut crate::witness::WitnessRecorder, src: &Src, leaf: &mut dyn FnMut(&mut crate::witness::WitnessRecorder, Option<u32>)) {
    match src {
        Src::Local(l) => leaf(w, Some(*l)),
        Src::View => leaf(w, None),
        Src::Select(site, arms) => {
            select_open(w, site.map(|s| s.0));
            for (k, arm) in arms.iter().enumerate() {
                select_arm(w, site.map(|s| s.0));
                if let Some(a) = site.and_then(|s| s.1[k]) {
                    w.branch_anchor(a);
                }
                record_select(w, arm, leaf);
            }
            w.branch_close();
        }
    }
}

fn select_open(w: &mut crate::witness::WitnessRecorder, site: Option<u64>) {
    match site {
        Some(id) => w.branch_open_at(id),
        None => w.branch_open(),
    }
}

fn select_arm(w: &mut crate::witness::WitnessRecorder, site: Option<u64>) {
    match site {
        Some(id) => w.branch_arm_at(id),
        None => w.branch_arm(),
    }
}

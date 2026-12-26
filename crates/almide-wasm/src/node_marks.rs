use std::collections::HashSet;
use std::rc::Rc;

use almide_ir::visit::{IrVisitor, walk_expr};
use almide_ir::{CallTarget, IrExpr, IrExprKind};

fn expr_key(e: &IrExpr) -> usize {
    e as *const IrExpr as usize
}

fn target_key(t: &CallTarget) -> usize {
    t as *const CallTarget as usize
}

#[derive(Default)]
pub(crate) struct NodeMarks {
    live: HashSet<usize>,
    marks: HashSet<usize>,
    pinned: Vec<Rc<IrExpr>>,
    pinned_args: Vec<Rc<[IrExpr]>>,
    dying: HashSet<usize>,
    last_passes: HashSet<usize>,
    moving: Option<usize>,
    takes: std::collections::HashMap<usize, u32>,
    taken: std::collections::HashMap<usize, (u32, u32)>,
}

struct Collect<'a>(&'a mut HashSet<usize>);

impl IrVisitor for Collect<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.0.insert(expr_key(e));
        if let IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } = &e.kind {
            self.0.insert(target_key(target));
        }
        walk_expr(self, e);
    }
}

impl NodeMarks {
    pub(crate) fn register(&mut self, root: &IrExpr) {
        Collect(&mut self.live).visit_expr(root);
    }

    pub(crate) fn register_frame<'t>(&mut self, body: &IrExpr, top_lets: impl Iterator<Item = &'t IrExpr>) {
        self.register(body);
        top_lets.for_each(|e| self.register(e));
    }

    pub(crate) fn pin(&mut self, tree: IrExpr) -> Rc<IrExpr> {
        let tree = Rc::new(tree);
        self.register(&tree);
        self.pinned.push(Rc::clone(&tree));
        tree
    }

    pub(crate) fn pin_args(&mut self, args: Vec<IrExpr>) -> Rc<[IrExpr]> {
        let args: Rc<[IrExpr]> = args.into();
        for a in args.iter() {
            self.register(a);
        }
        self.pinned_args.push(Rc::clone(&args));
        args
    }

    fn accept(&self, key: usize, what: &str) -> bool {
        let live = self.live.contains(&key);
        debug_assert!(
            live,
            "#3143: an ownership mark for a {what} the emitter neither borrows nor pinned — \
             a temporary's address can be reused once it drops; build it with `NodeMarks::pin`"
        );
        live
    }

    pub(crate) fn mark(&mut self, e: &IrExpr) {
        if self.accept(expr_key(e), "node") {
            self.marks.insert(expr_key(e));
        }
    }

    pub(crate) fn mark_target(&mut self, t: &CallTarget) {
        if self.accept(target_key(t), "call target") {
            self.marks.insert(target_key(t));
        }
    }

    pub(crate) fn forget(&mut self, e: &IrExpr) {
        self.marks.remove(&expr_key(e));
        if let IrExprKind::Call { target, .. } = &e.kind {
            self.marks.remove(&target_key(target));
        }
    }

    pub(crate) fn set_dying(&mut self, e: &IrExpr, on: bool) {
        if !on {
            self.dying.remove(&expr_key(e));
        } else if self.accept(expr_key(e), "dying read") {
            self.dying.insert(expr_key(e));
        }
    }

    pub(crate) fn take_dying(&mut self, e: &IrExpr) -> bool {
        self.dying.remove(&expr_key(e))
    }

    pub(crate) fn is_dying(&self, e: &IrExpr) -> bool {
        self.dying.contains(&expr_key(e))
    }

    pub(crate) fn set_last_pass(&mut self, e: &IrExpr) {
        if self.accept(expr_key(e), "last pass") {
            self.last_passes.insert(expr_key(e));
        }
    }

    pub(crate) fn is_last_pass(&self, e: &IrExpr) -> bool {
        self.last_passes.contains(&expr_key(e))
    }

    pub(crate) fn set_take(&mut self, key: usize, off: Option<u32>) {
        match off {
            Some(off) if self.accept(key, "slot take") => {
                self.takes.insert(key, off);
            }
            _ => {
                self.takes.remove(&key);
            }
        }
    }

    pub(crate) fn set_moving(&mut self, e: &IrExpr, on: bool) {
        self.moving = on.then(|| expr_key(e));
    }

    pub(crate) fn is_moving(&self, e: &IrExpr) -> bool {
        self.moving == Some(expr_key(e)) || self.is_taken(e)
    }

    pub(crate) fn set_taken(&mut self, e: &IrExpr, local: u32) {
        if self.accept(expr_key(e), "taken element") {
            self.taken.insert(expr_key(e), (local, 0));
        }
    }

    pub(crate) fn is_taken(&self, e: &IrExpr) -> bool {
        self.taken.contains_key(&expr_key(e))
    }

    pub(crate) fn use_taken(&mut self, e: &IrExpr) -> Option<u32> {
        self.taken.get_mut(&expr_key(e)).map(|(local, uses)| {
            *uses += 1;
            *local
        })
    }

    pub(crate) fn end_taken(&mut self, e: &IrExpr) -> u32 {
        self.taken.remove(&expr_key(e)).map_or(0, |(_, uses)| uses)
    }

    pub(crate) fn has_take(&self, e: &IrExpr) -> bool {
        self.takes.contains_key(&expr_key(e))
    }

    pub(crate) fn take_slot(&mut self, e: &IrExpr) -> Option<u32> {
        self.takes.remove(&expr_key(e))
    }

    pub(crate) fn is_marked(&self, e: &IrExpr) -> bool {
        self.marks.contains(&expr_key(e))
    }

    pub(crate) fn is_target_marked(&self, t: &CallTarget) -> bool {
        self.marks.contains(&target_key(t))
    }
}

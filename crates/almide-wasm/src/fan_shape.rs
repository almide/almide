use std::collections::HashMap;

use almide_types::types::Ty;

use crate::ty::slice_ty_of;
use crate::types_table::{NamedDef, TypeTable};
use crate::{Scalar, SliceTy};

/// A request is two parts: a static block of u32 words — these, then the
/// shape [`table`] — and a room of i64 slots holding the element list and the
/// captures, whose first slot takes the answer.
pub const MAGIC: u32 = 0x4641_4e33;
/// The export name of a site's chunk function, before its number.
pub const SITE_PREFIX: &str = "__fan_site_";
/// Words before the shape: magic, site, element stride, result stride, and
/// whether a value holds a Map or a Set, whose lookups the guest indexes by
/// block address.
pub const HEAD: usize = 5;
/// The guest's flat release, for the blocks of a result the host has read.
pub const RELEASE_EXPORT: &str = "__fan_release";

pub const FLAT: u32 = 0;
pub const LIST: u32 = 1;
pub const RECORD: u32 = 2;
pub const TAGGED: u32 = 3;
pub const ENTRIES: u32 = 4;
pub const RAW: u32 = u32::MAX;

type Slots = Vec<(u32, SliceTy)>;

enum Node {
    Flat,
    List(SliceTy),
    Record(Slots),
    Tagged(Vec<(u32, Slots)>),
    Entries(u32, Slots),
}

pub(crate) fn indexed(roots: &[SliceTy], types: &TypeTable) -> bool {
    let mut w = Walk { types, ids: HashMap::new(), todo: Vec::new() };
    roots.iter().for_each(|&t| {
        w.id(t);
    });
    let mut k = 0;
    while let Some(&t) = w.todo.get(k) {
        k += 1;
        let children: Slots = match node(t, types) {
            Some(Node::List(e)) => vec![(0, e)],
            Some(Node::Record(s) | Node::Entries(_, s)) => s,
            Some(Node::Tagged(cases)) => cases.into_iter().flat_map(|(_, s)| s).collect(),
            Some(Node::Flat) | None => Vec::new(),
        };
        children.iter().for_each(|&(_, c)| {
            w.id(c);
        });
    }
    w.todo.iter().any(|t| matches!(t, SliceTy::Map(..) | SliceTy::Set(_)))
}

pub(crate) fn crosses(t: &Ty, types: &TypeTable) -> bool {
    match slice_ty_of(t, types) {
        Some(SliceTy::Scalar(_)) => true,
        Some(s) => table(&[s], types).is_some(),
        None => false,
    }
}

/// `[root count, root id.., node offset.., node words..]`, offsets counted
/// from the first node word; a root that is a plain scalar reads [`RAW`].
pub(crate) fn table(roots: &[SliceTy], types: &TypeTable) -> Option<Vec<u32>> {
    let mut w = Walk { types, ids: HashMap::new(), todo: Vec::new() };
    let ids: Vec<u32> = roots.iter().map(|&t| w.id(t)).collect::<Option<_>>()?;
    let mut nodes: Vec<Vec<u32>> = Vec::new();
    while nodes.len() < w.todo.len() {
        let t = w.todo[nodes.len()];
        let words = match node(t, types)? {
            Node::Flat => vec![FLAT],
            Node::List(e) => match w.id(e)? {
                RAW => vec![FLAT],
                id => vec![LIST, id],
            },
            Node::Record(slots) => std::iter::once(RECORD).chain(w.slots(&slots)?).collect(),
            Node::Tagged(cases) => {
                let mut words = vec![TAGGED, cases.len() as u32];
                for (tag, slots) in &cases {
                    words.push(*tag);
                    words.extend(w.slots(slots)?);
                }
                words
            }
            Node::Entries(stride, slots) => match w.slots(&slots)? {
                none if none.len() == 1 => vec![FLAT],
                some => [ENTRIES, stride].into_iter().chain(some).collect(),
            },
        };
        nodes.push(words);
    }
    let mut out = vec![ids.len() as u32];
    out.extend(ids);
    out.push(nodes.len() as u32);
    let mut at = 0;
    for n in &nodes {
        out.push(at);
        at += n.len() as u32;
    }
    out.extend(nodes.into_iter().flatten());
    Some(out)
}

struct Walk<'a> {
    types: &'a TypeTable,
    ids: HashMap<SliceTy, u32>,
    todo: Vec<SliceTy>,
}

impl Walk<'_> {
    fn id(&mut self, t: SliceTy) -> Option<u32> {
        if matches!(t, SliceTy::Unit) || matches!(t, SliceTy::Scalar(s) if !matches!(s, Scalar::Str | Scalar::Bytes)) {
            return Some(RAW);
        }
        if let Some(&id) = self.ids.get(&t) {
            return Some(id);
        }
        node(t, self.types)?;
        let id = self.todo.len() as u32;
        self.ids.insert(t, id);
        self.todo.push(t);
        Some(id)
    }

    fn slots(&mut self, slots: &Slots) -> Option<Vec<u32>> {
        let mut out = vec![0];
        for &(off, t) in slots {
            let id = self.id(t)?;
            if id != RAW {
                out[0] += 1;
                out.extend([off, id]);
            }
        }
        Some(out)
    }
}

fn node(t: SliceTy, types: &TypeTable) -> Option<Node> {
    let tag = almide_layout::SUM_FIELD;
    Some(match t {
        SliceTy::Scalar(Scalar::Str | Scalar::Bytes) => Node::Flat,
        SliceTy::List(e) => Node::List(types.el(e)),
        SliceTy::Set(e) => Node::List(types.el(e)),
        SliceTy::Map(k, v) => {
            let (k, v) = (types.el(k), types.el(v));
            let (koff, voff, stride) = crate::collections::entry_layout(k, v);
            Node::Entries(stride, vec![(koff, k), (voff, v)])
        }
        SliceTy::Option(e) => Node::Record(vec![(almide_layout::OPTION_FIELD, types.el(e))]),
        SliceTy::Result(a, b) => Node::Tagged(vec![(0, vec![(tag, types.el(a))]), (1, vec![(tag, types.el(b))])]),
        SliceTy::Tuple(i) => Node::Record(types.tuple_def(i).fields.iter().map(|&(t, off)| (off, t)).collect()),
        SliceTy::Named(i) => match types.def(i) {
            NamedDef::Record(r) if r.fields.iter().any(|f| f.name == crate::ty::HTTP_CALL_FIELD) => return None,
            NamedDef::Record(r) => Node::Record(r.fields.iter().map(|f| (f.offset, f.ty)).collect()),
            NamedDef::Variant(v) => {
                Node::Tagged(v.cases.iter().map(|c| (c.tag, c.fields.iter().map(|f| (f.offset, f.ty)).collect())).collect())
            }
            NamedDef::Excluded => return None,
        },
        SliceTy::Scalar(_) | SliceTy::Unit | SliceTy::Fn(_) | SliceTy::Value | SliceTy::Matrix => {
            return None;
        }
    })
}

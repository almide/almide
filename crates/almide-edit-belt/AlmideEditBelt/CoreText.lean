import AlmideEditBelt.Core

namespace AlmideCore

structure Names where
  pre : String
  world : World

def Names.arity (N : Names) (k c : Nat) : Nat :=
  ((N.world.decls[k]?.bind (·.cases[c]?)).map (·.length)).getD 0

def Names.record (N : Names) (k : Nat) : Bool := (N.world.decls[k]?.map (·.isRecord)).getD false

def Names.vars (N : Names) (k : Nat) : Nat := (N.world.decls[k]?.map (·.vars)).getD 0

def Names.data (N : Names) (k : Nat) : String := s!"{N.pre.toUpper}T{k}"

def Names.case (N : Names) (k c : Nat) : String := s!"{N.data k}C{c}"

def Names.meth (N : Names) (p m : Nat) : String :=
  match N.world.protos[p]?.bind (·.of) with
  | some (g, _) => s!"{N.pre}g{g}m{m}"
  | none => s!"{N.pre}p{p}m{m}"

def World.implOf (W : World) (f : Nat) : Option (Nat × Nat × Nat) :=
  W.impls.findSome? fun i => (i.fns.idxOf? f).map fun m => (i.decl, i.proto, m)

def fieldName (i : Nat) : String := ["a", "b", "c", "d"].getD i "z"

def commas (xs : List String) : String := ", ".intercalate xs

def varName (i : Nat) : String := ["A", "B", "C"].getD i "Z"

def bracketed (xs : List String) : String := if xs.isEmpty then "" else s!"[{commas xs}]"

def Ty.open : Ty → Bool
  | .tv _ => true
  | .opt t | .res t | .list t | .set t => t.open
  | .pair a b | .data _ a b | .fn a b | .dict a b => a.open || b.open
  | .fn2 a b c => a.open || b.open || c.open
  | _ => false

def Ty.text (N : Names) : Ty → String
  | .unit => "Unit"
  | .int => "Int"
  | .bool => "Bool"
  | .str => "String"
  | .opt t => s!"Option[{t.text N}]"
  | .res t => s!"Result[{t.text N}, String]"
  | .pair a b => s!"({a.text N}, {b.text N})"
  | .list t => s!"List[{t.text N}]"
  | .data k a b => N.data k ++ bracketed ([a.text N, b.text N].take (N.vars k))
  | .fn a b => s!"({a.text N}) -> {b.text N}"
  | .fn2 a b c => s!"({a.text N}, {b.text N}) -> {c.text N}"
  | .dict k v => s!"Map[{k.text N}, {v.text N}]"
  | .set k => s!"Set[{k.text N}]"
  | .tv i => if i = selfIx then "Self" else varName i

def Names.generic (N : Names) (g : Nat) : String := s!"{N.pre.toUpper}G{g}"

def Names.proto (N : Names) (p : Nat) : String :=
  match N.world.protos[p]?.bind (·.of) with
  | some (g, ts) => N.generic g ++ bracketed (ts.map (·.text N))
  | none => s!"{N.pre.toUpper}P{p}"

def intText (n : Int) : String := if n < 0 then s!"({n})" else s!"{n}"

def boolText (b : Bool) : String := if b then "true" else "false"

def quoted (s : String) : String := "\"" ++ s ++ "\""

def fieldsText (args : List String) : String :=
  commas (args.zipIdx.map fun (a, i) => s!"{fieldName i}: {a}")

def shapeText (N : Names) (k c : Nat) (args : List String) : String :=
  if N.record k then s!"{N.data k} " ++ "{ " ++ fieldsText args ++ " }"
  else if args.isEmpty then N.case k c
  else s!"{N.case k c}({commas args})"

def Pat.split : Nat → Pat → List Pat
  | 0, _ => []
  | 1, p => [p]
  | n + 2, .pair p q => p :: q.split (n + 1)
  | n + 2, _ => List.replicate (n + 2) .wild

partial def Pat.text (N : Names) (n : Nat) (p : Pat) (k : Nat) : String × Nat :=
  let many (ps : List Pat) (k : Nat) : List String × Nat :=
    ps.foldl (fun (out, k) p => let (s, k) := p.text N n k; (out ++ [s], k)) ([], k)
  match p with
  | .wild => ("_", k)
  | .bind => (s!"x{n - 1 - k}", k + 1)
  | .int i => (s!"{i}", k)
  | .bool b => (boolText b, k)
  | .str s => (quoted s, k)
  | .none => ("none", k)
  | .some p => let (s, k) := p.text N n k; (s!"some({s})", k)
  | .ok p => let (s, k) := p.text N n k; (s!"ok({s})", k)
  | .err p => let (s, k) := p.text N n k; (s!"err({s})", k)
  | .pair p q => let (ss, k) := many [p, q] k; (s!"({commas ss})", k)
  | .nil => ("[]", k)
  | .cons _ _ =>
    let rec spine : Pat → List Pat × Pat
      | .cons p q => let (ps, last) := spine q; (p :: ps, last)
      | p => ([], p)
    let (ps, last) := spine p
    let (ss, k) := many ps k
    match last with
    | .wild => (s!"[{commas (ss ++ [".."])}]", k)
    | .bind => (s!"[{commas (ss ++ [s!"..x{n - 1 - k}"])}]", k + 1)
    | _ => (s!"[{commas ss}]", k)
  | .ctor j c p =>
    let (ss, k) := many (p.split (N.arity j c)) k
    (shapeText N j c ss, k)

def Op.text : Op → String
  | .add => "+" | .sub => "-" | .mul => "*" | .div => "/"
  | .cat => "+" | .eq => "==" | .ne => "!=" | .lt => "<"
  | .look => "map.get" | .has => "map.contains" | .drop => "map.remove" | .put => "map.set"
  | .member => "set.contains" | .insert => "set.insert" | .remove => "set.remove" | .union => "set.union"

def Un.text : Un → String
  | .build => "map.from_list" | .keys => "map.keys" | .vals => "map.values"
  | .entries => "map.to_list" | .size => "map.len"
  | .mkSet => "set.from_list" | .members => "set.to_list" | .count => "set.len"

def Expr.simple : Expr → Bool
  | .var _ | .int _ | .bool _ | .str _ => true
  | _ => false

def pairsOf : Expr → Option (List (Expr × Expr))
  | .nil _ => some []
  | .cons (.pair k v) rest => (pairsOf rest).map ((k, v) :: ·)
  | _ => none

def ascribed (N : Names) (t : Ty) (s : String) : String :=
  "{ let t: " ++ t.text N ++ " = " ++ s ++ "; t }"

def Hof.text : Hof → String
  | .map => "list.map" | .filter => "list.filter" | .vals => "map.map" | .sift => "map.filter"

def itemTy : Option Ty → Option Ty
  | some (.list t) => some t
  | _ => none

mutual
partial def Expr.text (N : Names) (Γ : List (Option Ty)) (want : Option Ty) : Expr → String
  | .unit => "()"
  | .int n => intText n
  | .bool b => boolText b
  | .str s => quoted s
  | .var i => nameOf Γ i
  | .op .look (.var i) k => s!"{nameOf Γ i}[{k.text N Γ none}]"
  | .op .put m (.pair k v) => s!"map.set({m.text N Γ none}, {k.text N Γ none}, {v.text N Γ none})"
  | .op .put m e => "{ " ++ s!"let m = {m.text N Γ none}; let p = {e.text N Γ none}; map.set(m, p.0, p.1)" ++ " }"
  | .op .look a b => s!"map.get({a.text N Γ none}, {b.text N Γ none})"
  | .op .has a b => s!"map.contains({a.text N Γ none}, {b.text N Γ none})"
  | .op .drop a b => s!"map.remove({a.text N Γ none}, {b.text N Γ none})"
  | .op .member a b => s!"{Op.member.text}({a.text N Γ none}, {b.text N Γ none})"
  | .op .insert a b => s!"{Op.insert.text}({a.text N Γ none}, {b.text N Γ none})"
  | .op .remove a b => s!"{Op.remove.text}({a.text N Γ none}, {b.text N Γ none})"
  | .op .union a b => s!"{Op.union.text}({a.text N Γ none}, {b.text N Γ none})"
  | .op o a b => s!"({a.text N Γ none} {o.text} {b.text N Γ none})"
  | .un .build e =>
    match pairsOf e, e with
    | some [], .nil (.pair k v) => if want = some (.dict k v) then "[:]" else ascribed N (.dict k v) "[:]"
    | some ps, _ =>
      let (wk, wv) := match want with
        | some (.dict k v) => (some k, some v)
        | _ => (none, none)
      s!"[{commas (ps.map fun (k, v) => s!"{k.text N Γ wk}: {v.text N Γ wv}")}]"
    | none, _ => s!"map.from_list({e.text N Γ none})"
  | .un .mkSet e =>
    let w := match want with
      | some (.set k) => some (.list k)
      | _ => none
    s!"set.from_list({e.text N Γ w})"
  | .un o e => s!"{o.text}({e.text N Γ none})"
  | .and a b => s!"({a.text N Γ none} and {b.text N Γ none})"
  | .or a b => s!"({a.text N Γ none} or {b.text N Γ none})"
  | .ite c a b => s!"(if {c.text N Γ none} then {a.text N Γ want} else {b.text N Γ want})"
  | .letE mu ann e body =>
    let word := if mu then "var" else "let"
    let note := match ann with
      | some t => ": " ++ t.text N
      | none => ""
    "{ " ++ s!"{word} x{Γ.length}{note} = {e.text N Γ ann}; {body.text N (ann :: Γ) want}" ++ " }"
  | .assign i e body =>
    let write := match e with
      | .op .put (.var j) (.pair k v) =>
        if i = j ∧ k.simple ∧ v.simple then s!"{nameOf Γ i}[{k.text N Γ none}] = {v.text N Γ none}"
        else s!"{nameOf Γ i} = {e.text N Γ (Γ[i]?.join)}"
      | _ => s!"{nameOf Γ i} = {e.text N Γ (Γ[i]?.join)}"
    "{ " ++ s!"{write}; {body.text N Γ want}" ++ " }"
  | .each xs i e body =>
    "{ " ++ s!"for x{Γ.length} in {xs.text N Γ none} " ++ "{ " ++
      s!"{nameOf Γ i} = {e.text N (none :: Γ) (Γ[i]?.join)}" ++ " }; " ++ body.text N Γ want ++ " }"
  | .none t => if want = some (.opt t) then "none" else ascribed N (.opt t) "none"
  | .some e =>
    let inner := match want with
      | some (.opt t) => some t
      | _ => none
    s!"some({e.text N Γ inner})"
  | .ok e =>
    match want with
    | some (.res t) => s!"ok({e.text N Γ (some t)})"
    | _ => s!"okay({e.text N Γ none})"
  | .err t e =>
    let s := s!"err({e.text N Γ (some .str)})"
    if want = some (.res t) then s else ascribed N (.res t) s
  | .pair a b =>
    let (l, r) := match want with
      | some (.pair s t) => (some s, some t)
      | _ => (none, none)
    s!"({a.text N Γ l}, {b.text N Γ r})"
  | .fst e => s!"({e.text N Γ none}).0"
  | .snd e => s!"({e.text N Γ none}).1"
  | .matchE e arms =>
    s!"(match {e.text N Γ none} " ++ "{ " ++ arms.text N Γ want ++ " })"
  | .orElse e d => s!"({e.text N Γ none} ?? {d.text N Γ none})"
  | .prop e | .propOpt _ e => s!"({e.text N Γ none})!"
  | .call f _ e =>
    let tys := (N.world.fns[f]?.map (·.params)).getD []
    let args := (e.split tys.length).zipIdx.map fun (a, i) =>
      a.text N Γ (match tys[i]? with | some t => if t.open then none else some t | none => none)
    let k := ((N.world.fns[f]?).bind (·.firstErrorOf)).getD f
    let name := match N.world.implOf k with
      | some (d, q, m) => s!"{N.data d}.{N.meth q m}"
      | none => s!"{N.pre}f{k}"
    s!"{name}({commas args})"
  | .meth p m e =>
    let tys := ((N.world.sig p m).map (·.1)).getD []
    match e.split (tys.length + 1) with
    | recv :: rest =>
      let args := rest.zipIdx.map fun (a, i) => a.text N Γ ((tys[i]?).filter fun t => !t.mentions selfIx)
      s!"({recv.text N Γ none}).{N.meth p m}({commas args})"
    | [] => "unbound"
  | .nil t => if want = some (.list t) then "[]" else ascribed N (.list t) "[]"
  | .cons a b =>
    let rec spine : Expr → List Expr × Expr
      | .cons a b => let (xs, last) := spine b; (a :: xs, last)
      | e => ([], e)
    let (xs, last) := spine (.cons a b)
    let items := s!"[{commas (xs.map (·.text N Γ (itemTy want)))}]"
    match last with
    | .nil _ => items
    | e => s!"({items} + {e.text N Γ none})"
  | .len e => s!"list.len({e.text N Γ none})"
  | .get e i => s!"list.get({e.text N Γ none}, {i.text N Γ none})"
  | .map e f => s!"list.map({e.text N Γ none}, {f.text N Γ none})"
  | .filter e f => s!"list.filter({e.text N Γ none}, {f.text N Γ none})"
  | .mapVals e f => s!"map.map({e.text N Γ none}, {f.text N Γ none})"
  | .sift e f => s!"map.filter({e.text N Γ none}, {f.text N Γ none})"
  | .data k c a b e =>
    let tys := (N.world.decls[k]?.bind (·.cases[c]?)).getD []
    let known := want = some (.data k a b) ∨ N.vars k = 0
    let told := (List.range (N.vars k)).all fun i => tys.any (·.mentions i)
    let args := (e.split (N.arity k c)).zipIdx.map fun (x, i) =>
      x.text N Γ (match tys[i]? with
        | some t => if t.open ∧ ¬known ∧ told then none else some (t.sub (args a b))
        | none => none)
    if known ∨ told then shapeText N k c args else ascribed N (.data k a b) (shapeText N k c args)
  | .field e i _ => s!"({e.text N Γ none}).{fieldName i}"
  | .update e i _ v => "{ ..." ++ s!"{e.text N Γ none}, {fieldName i}: {v.text N Γ none}" ++ " }"
  | .lam a body =>
    let inner := match want with
      | some (.fn _ b) => some b
      | _ => none
    s!"((x{Γ.length}: {a.text N}) => {body.text N (some a :: Γ) inner})"
  | .lam2 a b body =>
    let inner := match want with
      | some (.fn2 _ _ c) => some c
      | _ => none
    s!"((x{Γ.length}: {a.text N}, x{Γ.length + 1}: {b.text N}) => {body.text N (some b :: some a :: Γ) inner})"
  | .app2 f x y =>
    match f with
    | .var i => s!"{nameOf Γ i}({x.text N Γ none}, {y.text N Γ none})"
    | _ => s!"({f.text N Γ none})({x.text N Γ none}, {y.text N Γ none})"
  | .fold xs z f | .tryFold xs z f =>
    s!"list.fold({xs.text N Γ none}, {z.text N Γ none}, {f.text N Γ none})"
  | .scope lift body =>
    let inner := match lift, want with
      | false, t => t
      | true, some (.res t) => some t
      | _, _ => none
    body.text N Γ inner
  | .tryHof o e f => s!"{o.text}({e.text N Γ none}, {f.text N Γ none})"
  | .app f e =>
    match f with
    | .var i => s!"{nameOf Γ i}({e.text N Γ none})"
    | _ => s!"({f.text N Γ none})({e.text N Γ none})"
partial def Arms.text (N : Names) (Γ : List (Option Ty)) (want : Option Ty) : Arms → String
  | .nil => ""
  | .cons p e rest =>
    let k := p.binders
    let here := s!"{(p.text N (Γ.length + k) 0).1} => {e.text N (List.replicate k none ++ Γ) want}"
    match rest with
    | .nil => here
    | rest => here ++ ", " ++ rest.text N Γ want
partial def nameOf (Γ : List (Option Ty)) (i : Nat) : String :=
  if i < Γ.length then s!"x{Γ.length - 1 - i}" else "unbound"
end

partial def showText (N : Names) (t : Ty) (k : Nat) (e : String) : String :=
  match t with
  | .unit => "\"()\""
  | .int => s!"int.to_string({e})"
  | .bool => s!"(if {e} then \"true\" else \"false\")"
  | .str => e
  | .opt t =>
    s!"(match {e} " ++ "{ " ++ s!"some(v{k}) => \"some(\" + {showText N t (k + 1) s!"v{k}"} + \")\", none => \"none\"" ++ " })"
  | .res t =>
    s!"(match {e} " ++ "{ " ++ s!"ok(v{k}) => \"ok(\" + {showText N t (k + 1) s!"v{k}"} + \")\", err(v{k}) => \"err(\" + v{k} + \")\"" ++ " })"
  | .pair a b =>
    "{ " ++ s!"let v{k} = {e}; \"(\" + {showText N a (k + 1) s!"v{k}.0"} + \", \" + {showText N b (k + 1) s!"v{k}.1"} + \")\"" ++ " }"
  | .list t =>
    s!"(\"[\" + list.join(list.map({e}, (v{k}: {t.text N}) => {showText N t (k + 1) s!"v{k}"}), \", \") + \"]\")"
  | .data j a b =>
    let shows := ([a, b].take (N.vars j)).map fun t => s!", (v{k}: {t.text N}) => {showText N t (k + 1) s!"v{k}"}"
    s!"{N.pre}d{j}({e}{String.join shows})"
  | .fn _ _ | .fn2 _ _ _ => "\"fn\""
  | .dict a b =>
    let one := s!"{showText N a (k + 1) s!"v{k}.0"} + \": \" + {showText N b (k + 1) s!"v{k}.1"}"
    s!"(\"<\" + list.join(list.map(map.to_list({e}), (v{k}: ({a.text N}, {b.text N})) => {one}), \", \") + \">\")"
  | .set a =>
    s!"(\"#\{\" + list.join(list.map(set.to_list({e}), (v{k}: {a.text N}) => {showText N a (k + 1) s!"v{k}"}), \", \") + \"}\")"
  | .tv i => s!"s{i}({e})"

def showData (N : Names) (k : Nat) (d : Decl) : String :=
  let arms := d.cases.zipIdx.map fun (tys, c) =>
    let names := tys.zipIdx.map fun (_, i) => s!"w{i}"
    let shown := tys.zipIdx.map fun (t, i) => showText N t 0 s!"w{i}"
    let head := if d.isRecord then "R" else s!"C{c}"
    let body := if tys.isEmpty then s!"\"{head}\"" else s!"\"{head}(\" + " ++ " + \", \" + ".intercalate shown ++ " + \")\""
    s!"{shapeText N k c names} => {body}"
  let names := (List.range d.vars).map varName
  let shows := (List.range d.vars).map fun i => s!", s{i}: ({varName i}) -> String"
  s!"fn {N.pre}d{k}{bracketed names}(v: {N.data k}{bracketed names}{String.join shows}) -> String = match v " ++ "{ " ++ commas arms ++ " }"

def Val.split : Nat → Val → List Val
  | 0, _ => []
  | 1, v => [v]
  | n + 2, .pair a b => a :: b.split (n + 1)
  | _ + 2, v => [v]

partial def Val.text (N : Names) (v : Val) : String :=
  match v with
  | .unit => "()"
  | .int n => s!"{n}"
  | .bool b => boolText b
  | .str s => s
  | .none => "none"
  | .some v => s!"some({v.text N})"
  | .ok v => s!"ok({v.text N})"
  | .err s => s!"err({s})"
  | .pair a b => s!"({a.text N}, {b.text N})"
  | .nil => "[]"
  | .cons _ _ =>
    let rec items : Val → List Val
      | .cons v w => v :: items w
      | _ => []
    s!"[{commas ((items v).map (·.text N))}]"
  | .data k c v =>
    let args := (v.split (N.arity k c)).map (·.text N)
    let head := if N.record k then "R" else s!"C{c}"
    if args.isEmpty then head else s!"{head}({commas args})"
  | .dict d =>
    let rec entries : Val → List (Val × Val)
      | .cons (.pair k v) w => (k, v) :: entries w
      | _ => []
    s!"<{commas ((entries d).map fun (k, v) => s!"{k.text N}: {v.text N}")}>"
  | .set d =>
    let rec members : Val → List Val
      | .cons v w => v :: members w
      | _ => []
    "#{" ++ commas ((members d).map (·.text N)) ++ "}"
  | .loc _ => "loc"
  | .clo _ _ => "fn"

def declText (N : Names) (k : Nat) (d : Decl) : String :=
  let ps := (N.world.impls.filter (·.decl = k)).map fun i => N.proto i.proto
  let head := s!"type {N.data k}{bracketed ((List.range d.vars).map varName)}" ++
    (if ps.isEmpty then "" else ": " ++ commas ps)
  if d.isRecord then
    let tys := (d.cases[0]?).getD []
    head ++ " = " ++ "{ " ++ fieldsText (tys.map (·.text N)) ++ " }"
  else
    let cases := d.cases.zipIdx.map fun (tys, c) =>
      if tys.isEmpty then N.case k c else s!"{N.case k c}({commas (tys.map (·.text N))})"
    head ++ " = | " ++ " | ".intercalate cases

def methLines (N : Names) (name : Nat → String) (meths : List (List Ty × Ty)) : List String :=
  meths.zipIdx.map (fun ((as, r), m) =>
    let params := "self" :: as.zipIdx.map fun (t, i) => s!"a{i}: {t.text N}"
    s!"  fn {name m}({commas params}) -> {r.text N}") ++ ["}"]

def genericLines (N : Names) (g : Nat) (G : Generic) : List String :=
  [s!"protocol {N.generic g}{bracketed ((List.range G.vars).map varName)} " ++ "{"] ++
    methLines N (fun m => s!"{N.pre}g{g}m{m}") G.meths

def protoLines (N : Names) (p : Nat) (P : Proto) : List String :=
  if P.of.isSome then [] else
  [s!"protocol {N.proto p} " ++ "{"] ++
    P.meths.zipIdx.map (fun ((as, r), m) =>
      let params := "self" :: as.zipIdx.map fun (t, i) => s!"a{i}: {t.text N}"
      s!"  fn {N.meth p m}({commas params}) -> {r.text N}") ++ ["}"]

def Prog.lines (p : Prog) (pre : String) : List String :=
  let N : Names := ⟨pre, p.world⟩
  let protos := p.world.generics.zipIdx.flatMap (fun (G, g) => genericLines N g G) ++
    p.world.protos.zipIdx.flatMap fun (P, i) => protoLines N i P
  let types := p.world.decls.zipIdx.flatMap fun (d, k) => [declText N k d, showData N k d]
  let defs := (p.world.fns.zipIdx.filter (·.1.firstErrorOf = none)).map fun (f, k) =>
    let vars := (List.range f.vars).map fun i =>
      let bounds := (if f.eq.getD i false then ["Eq"] else []) ++ (f.protos.getD i []).map N.proto
      varName i ++ if bounds.isEmpty then "" else ": " ++ " + ".intercalate bounds
    let n := f.params.length
    let params := f.params.zipIdx.map fun (t, i) => s!"x{n - 1 - i}: {t.text N}"
    let name := match p.world.implOf k with
      | some (d, q, m) => s!"{N.data d}.{N.meth q m}"
      | none => s!"{pre}f{k}"
    s!"fn {name}{bracketed vars}({commas params}) -> {f.ret.text N} = {f.body.text N (f.params.map some) (some f.ret)}"
  protos ++ types ++ defs ++
    [s!"fn {pre}main() -> {p.ret.text N} = {p.main.text N [] (some p.ret)}",
     s!"fn {pre}show() -> String = {showText N p.ret 0 s!"{pre}main()"}"]

end AlmideCore

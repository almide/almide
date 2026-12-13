import AlmideEditBelt.Core

namespace AlmideCore

structure Names where
  pre : String
  world : World

def Names.arity (N : Names) (k c : Nat) : Nat :=
  ((N.world.decls[k]?.bind (·.cases[c]?)).map (·.length)).getD 0

def Names.record (N : Names) (k : Nat) : Bool := (N.world.decls[k]?.map (·.isRecord)).getD false

def Names.data (N : Names) (k : Nat) : String := s!"{N.pre.toUpper}T{k}"

def Names.case (N : Names) (k c : Nat) : String := s!"{N.data k}C{c}"

def fieldName (i : Nat) : String := ["a", "b", "c", "d"].getD i "z"

def commas (xs : List String) : String := ", ".intercalate xs

def Ty.text (N : Names) : Ty → String
  | .unit => "Unit"
  | .int => "Int"
  | .bool => "Bool"
  | .str => "String"
  | .opt t => s!"Option[{t.text N}]"
  | .res t => s!"Result[{t.text N}, String]"
  | .pair a b => s!"({a.text N}, {b.text N})"
  | .list t => s!"List[{t.text N}]"
  | .data k => N.data k
  | .fn a b => s!"({a.text N}) -> {b.text N}"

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

def Pat.binders : Pat → Nat
  | .bind => 1
  | .some p | .ok p | .err p | .ctor _ _ p => p.binders
  | .pair p q | .cons p q => p.binders + q.binders
  | _ => 0

def Op.text : Op → String
  | .add => "+" | .sub => "-" | .mul => "*" | .div => "/"
  | .cat => "+" | .eq => "==" | .ne => "!=" | .lt => "<"

def ascribed (N : Names) (t : Ty) (s : String) : String :=
  "{ let t: " ++ t.text N ++ " = " ++ s ++ "; t }"

def Expr.split : Nat → Expr → List Expr
  | 0, _ => []
  | 1, e => [e]
  | n + 2, .pair a b => a :: b.split (n + 1)
  | _ + 2, e => [e]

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
  | .op o a b => s!"({a.text N Γ none} {o.text} {b.text N Γ none})"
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
    "{ " ++ s!"{nameOf Γ i} = {e.text N Γ (Γ[i]?.join)}; {body.text N Γ want}" ++ " }"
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
  | .prop e => s!"({e.text N Γ none})!"
  | .call f e => s!"{N.pre}f{f}({e.text N Γ (N.world.fns[f]?.map (·.param))})"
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
  | .data k c e =>
    let tys := (N.world.decls[k]?.bind (·.cases[c]?)).getD []
    let args := (e.split (N.arity k c)).zipIdx.map fun (a, i) => a.text N Γ tys[i]?
    shapeText N k c args
  | .field e i _ => s!"({e.text N Γ none}).{fieldName i}"
  | .update e i _ v => "{ ..." ++ s!"{e.text N Γ none}, {fieldName i}: {v.text N Γ none}" ++ " }"
  | .lam a body =>
    let inner := match want with
      | some (.fn _ b) => some b
      | _ => none
    s!"((x{Γ.length}: {a.text N}) => {body.text N (some a :: Γ) inner})"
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
  | .data j => s!"{N.pre}d{j}({e})"
  | .fn _ _ => "\"fn\""

def showData (N : Names) (k : Nat) (d : Decl) : String :=
  let arms := d.cases.zipIdx.map fun (tys, c) =>
    let names := tys.zipIdx.map fun (_, i) => s!"w{i}"
    let shown := tys.zipIdx.map fun (t, i) => showText N t 0 s!"w{i}"
    let head := if d.isRecord then "R" else s!"C{c}"
    let body := if tys.isEmpty then s!"\"{head}\"" else s!"\"{head}(\" + " ++ " + \", \" + ".intercalate shown ++ " + \")\""
    s!"{shapeText N k c names} => {body}"
  s!"fn {N.pre}d{k}(v: {N.data k}) -> String = match v " ++ "{ " ++ commas arms ++ " }"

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
  | .loc _ => "loc"
  | .clo _ _ => "fn"

def declText (N : Names) (k : Nat) (d : Decl) : String :=
  if d.isRecord then
    let tys := (d.cases[0]?).getD []
    s!"type {N.data k} = " ++ "{ " ++ fieldsText (tys.map (·.text N)) ++ " }"
  else
    let cases := d.cases.zipIdx.map fun (tys, c) =>
      if tys.isEmpty then N.case k c else s!"{N.case k c}({commas (tys.map (·.text N))})"
    s!"type {N.data k} = | " ++ " | ".intercalate cases

def Prog.lines (p : Prog) (pre : String) : List String :=
  let N : Names := ⟨pre, p.world⟩
  let types := p.world.decls.zipIdx.flatMap fun (d, k) => [declText N k d, showData N k d]
  let defs := p.world.fns.zipIdx.map fun (f, k) =>
    s!"fn {pre}f{k}(x0: {f.param.text N}) -> {f.ret.text N} = {f.body.text N [some f.param] (some f.ret)}"
  types ++ defs ++
    [s!"fn {pre}main() -> {p.ret.text N} = {p.main.text N [] (some p.ret)}",
     s!"fn {pre}show() -> String = {showText N p.ret 0 s!"{pre}main()"}"]

end AlmideCore

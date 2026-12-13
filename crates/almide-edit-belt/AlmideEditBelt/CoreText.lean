import AlmideEditBelt.Core

namespace AlmideCore

def Ty.text : Ty → String
  | .int => "Int"
  | .bool => "Bool"
  | .str => "String"
  | .opt t => s!"Option[{t.text}]"
  | .res t => s!"Result[{t.text}, String]"
  | .pair a b => s!"({a.text}, {b.text})"

def intText (n : Int) : String := if n < 0 then s!"({n})" else s!"{n}"

def boolText (b : Bool) : String := if b then "true" else "false"

def quoted (s : String) : String := "\"" ++ s ++ "\""

def Pat.text (n : Nat) : Pat → Nat → String × Nat
  | .wild, k => ("_", k)
  | .bind, k => (s!"x{n - 1 - k}", k + 1)
  | .int i, k => (s!"{i}", k)
  | .bool b, k => (boolText b, k)
  | .str s, k => (quoted s, k)
  | .none, k => ("none", k)
  | .some p, k => let (s, k) := p.text n k; (s!"some({s})", k)
  | .ok p, k => let (s, k) := p.text n k; (s!"ok({s})", k)
  | .err p, k => let (s, k) := p.text n k; (s!"err({s})", k)
  | .pair p q, k =>
    let (a, k) := p.text n k
    let (b, k) := q.text n k
    (s!"({a}, {b})", k)

def Pat.binders : Pat → Nat
  | .bind => 1
  | .some p | .ok p | .err p => p.binders
  | .pair p q => p.binders + q.binders
  | _ => 0

def Op.text : Op → String
  | .add => "+" | .sub => "-" | .mul => "*" | .div => "/"
  | .cat => "+" | .eq => "==" | .ne => "!=" | .lt => "<"

structure Names where
  pre : String
  params : List Ty

def ascribed (t : Ty) (s : String) : String := "{ let t: " ++ t.text ++ " = " ++ s ++ "; t }"

mutual
def Expr.text (N : Names) (Γ : List (Option Ty)) (want : Option Ty) : Expr → String
  | .int n => intText n
  | .bool b => boolText b
  | .str s => quoted s
  | .var i => if i < Γ.length then s!"x{Γ.length - 1 - i}" else "unbound"
  | .op o a b => s!"({a.text N Γ none} {o.text} {b.text N Γ none})"
  | .and a b => s!"({a.text N Γ none} and {b.text N Γ none})"
  | .or a b => s!"({a.text N Γ none} or {b.text N Γ none})"
  | .ite c a b => s!"(if {c.text N Γ none} then {a.text N Γ want} else {b.text N Γ want})"
  | .letE mu ann e body =>
    let word := if mu then "var" else "let"
    let note := match ann with
      | some t => ": " ++ t.text
      | none => ""
    "{ " ++ s!"{word} x{Γ.length}{note} = {e.text N Γ ann}; {body.text N (ann :: Γ) want}" ++ " }"
  | .assign i e body =>
    let name := if i < Γ.length then s!"x{Γ.length - 1 - i}" else "unbound"
    "{ " ++ s!"{name} = {e.text N Γ (Γ[i]?.join)}; {body.text N Γ want}" ++ " }"
  | .none t => if want = some (.opt t) then "none" else ascribed (.opt t) "none"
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
    if want = some (.res t) then s else ascribed (.res t) s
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
  | .call f e => s!"{N.pre}f{f}({e.text N Γ N.params[f]?})"
def Arms.text (N : Names) (Γ : List (Option Ty)) (want : Option Ty) : Arms → String
  | .nil => ""
  | .cons p e rest =>
    let k := p.binders
    let here := s!"{(p.text (Γ.length + k) 0).1} => {e.text N (List.replicate k none ++ Γ) want}"
    match rest with
    | .nil => here
    | rest => here ++ ", " ++ rest.text N Γ want
end

def showText : Ty → Nat → String → String
  | .int, _, e => s!"int.to_string({e})"
  | .bool, _, e => s!"(if {e} then \"true\" else \"false\")"
  | .str, _, e => e
  | .opt t, k, e =>
    s!"(match {e} " ++ "{ " ++ s!"some(v{k}) => \"some(\" + {showText t (k + 1) s!"v{k}"} + \")\", none => \"none\"" ++ " })"
  | .res t, k, e =>
    s!"(match {e} " ++ "{ " ++ s!"ok(v{k}) => \"ok(\" + {showText t (k + 1) s!"v{k}"} + \")\", err(v{k}) => \"err(\" + v{k} + \")\"" ++ " })"
  | .pair a b, k, e =>
    "{ " ++ s!"let v{k} = {e}; \"(\" + {showText a (k + 1) s!"v{k}.0"} + \", \" + {showText b (k + 1) s!"v{k}.1"} + \")\"" ++ " }"

def Val.text : Val → String
  | .int n => s!"{n}"
  | .bool b => boolText b
  | .str s => s
  | .none => "none"
  | .some v => s!"some({v.text})"
  | .ok v => s!"ok({v.text})"
  | .err s => s!"err({s})"
  | .pair a b => s!"({a.text}, {b.text})"

def Prog.lines (p : Prog) (pre : String) : List String :=
  let N : Names := ⟨pre, p.fns.map (·.param)⟩
  let defs := p.fns.zipIdx.map fun (f, k) =>
    s!"fn {pre}f{k}(x0: {f.param.text}) -> {f.ret.text} = {f.body.text N [some f.param] (some f.ret)}"
  defs ++
    [s!"fn {pre}main() -> {p.ret.text} = {p.main.text N [] (some p.ret)}",
     s!"fn {pre}show() -> String = {showText p.ret 0 s!"{pre}main()"}"]

end AlmideCore

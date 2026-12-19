import AlmideEditBelt.CoreGen

namespace AlmideCore

mutual
partial def Expr.unbind (cut n : Nat) (e : Expr) : Expr :=
  let u := Expr.unbind cut n
  let at' (i : Nat) : Nat := if i < cut then i else if i < cut + n then 1000000 else i - n
  match e with
  | .var i => .var (at' i)
  | .op o a b => .op o (u a) (u b)
  | .un o e => .un o (u e)
  | .and a b => .and (u a) (u b)
  | .or a b => .or (u a) (u b)
  | .ite c a b => .ite (u c) (u a) (u b)
  | .letE mu ann e b => .letE mu ann (u e) (b.unbind (cut + 1) n)
  | .assign i e b => .assign (at' i) (u e) (u b)
  | .each xs i e b => .each (u xs) (at' i) (e.unbind (cut + 1) n) (u b)
  | .some e => .some (u e)
  | .ok e => .ok (u e)
  | .err t e => .err t (u e)
  | .pair a b => .pair (u a) (u b)
  | .fst e => .fst (u e)
  | .snd e => .snd (u e)
  | .matchE e arms => .matchE (u e) (arms.unbind cut n)
  | .orElse e d => .orElse (u e) (u d)
  | .prop e => .prop (u e)
  | .propOpt r e => .propOpt r (u e)
  | .scope lift e => .scope lift (u e)
  | .tryHof o e f => .tryHof o (u e) (u f)
  | .call f ts e => .call f ts (u e)
  | .meth p m e => .meth p m (u e)
  | .cons a b => .cons (u a) (u b)
  | .len e => .len (u e)
  | .get e i => .get (u e) (u i)
  | .map e f => .map (u e) (u f)
  | .filter e f => .filter (u e) (u f)
  | .mapVals e f => .mapVals (u e) (u f)
  | .sift e f => .sift (u e) (u f)
  | .data k c a b e => .data k c a b (u e)
  | .field e i m => .field (u e) i m
  | .update e i m v => .update (u e) i m (u v)
  | .lam a b => .lam a (b.unbind (cut + 1) n)
  | .app f e => .app (u f) (u e)
  | .lam2 a c b => .lam2 a c (b.unbind (cut + 2) n)
  | .app2 f x y => .app2 (u f) (u x) (u y)
  | .fold xs z f => .fold (u xs) (u z) (u f)
  | .tryFold xs z f => .tryFold (u xs) (u z) (u f)
  | e => e
partial def Arms.unbind (cut n : Nat) : Arms → Arms
  | .nil => .nil
  | .cons p e rest => .cons p (e.unbind (cut + p.binders) n) (rest.unbind cut n)
end

mutual
partial def Expr.smaller (e : Expr) : List Expr :=
  let one (f : Expr → Expr) (a : Expr) : List Expr := a :: a.smaller.map f
  let two (f : Expr → Expr → Expr) (a b : Expr) : List Expr :=
    [a, b] ++ a.smaller.map (f · b) ++ b.smaller.map (f a ·)
  let constants : List Expr := [.int 1, .bool true, .str "a"]
  match e with
  | .int 1 | .bool true | .str "a" | .unit | .var _ | .none _ | .nil _ => []
  | .int _ => [.int 1]
  | .bool _ => [.bool true]
  | .str _ => [.str "a"]
  | e => constants ++ match e with
    | .op .put a (.pair k v) =>
      [a] ++ a.smaller.map (.op .put · (.pair k v)) ++ k.smaller.map (fun k => .op .put a (.pair k v)) ++
        v.smaller.map (fun v => .op .put a (.pair k v))
    | .op o a b => two (.op o) a b
    | .un o e => one (.un o) e
    | .and a b => two .and a b
    | .or a b => two .or a b
    | .ite c a b => [a, b, c] ++ c.smaller.map (.ite · a b) ++ a.smaller.map (.ite c · b) ++ b.smaller.map (.ite c a ·)
    | .letE mu ann e b =>
      [b.unbind 0 1, e] ++ (if mu then [.letE false ann e b] else []) ++
        e.smaller.map (.letE mu ann · b) ++ b.smaller.map (.letE mu ann e ·)
    | .assign i e b => [b] ++ e.smaller.map (.assign i · b) ++ b.smaller.map (.assign i e ·)
    | .each xs i e b =>
      [b] ++ xs.smaller.map (.each · i e b) ++ e.smaller.map (.each xs i · b) ++ b.smaller.map (.each xs i e ·)
    | .some e => one .some e
    | .ok e => one .ok e
    | .err t e => one (.err t) e
    | .pair a b => two .pair a b
    | .fst e => one .fst e
    | .snd e => one .snd e
    | .matchE e arms => e :: arms.bodies ++ e.smaller.map (.matchE · arms) ++ arms.smaller.map (.matchE e ·)
    | .orElse e d => two .orElse e d
    | .prop e => one .prop e
    | .propOpt r e => one (.propOpt r) e
    | .tryHof o e f => e :: e.smaller.map (.tryHof o · f) ++ (f.smaller.filter (·.isTry)).map (.tryHof o e)
    | .call f ts e => (packedSmaller e).map (.call f ts)
    | .meth p m e => (packedSmaller e).map (.meth p m)
    | .mapVals e f => two .mapVals e f
    | .sift e f => two .sift e f
    | .cons a b => two .cons a b
    | .len e => one .len e
    | .get e i => two .get e i
    | .map e f => two .map e f
    | .filter e f => two .filter e f
    | .data k c a b e => (packedSmaller e).map (.data k c a b)
    | .field e i m => one (.field · i m) e
    | .update e i m v => two (fun a b => .update a i m b) e v
    | .lam a (.scope lift b) =>
      b.unbind 0 1 :: (b.smaller.filter (·.bangs)).flatMap fun b => [.lam a (.scope lift b), .lam a (.scope (!lift) b)]
    | .lam a b => b.unbind 0 1 :: b.smaller.map (.lam a)
    | .app f e => two .app f e
    | .lam2 a c (.scope lift b) =>
      b.unbind 0 2 :: (b.smaller.filter (·.bangs)).flatMap fun b => [.lam2 a c (.scope lift b), .lam2 a c (.scope (!lift) b)]
    | .lam2 a c b => b.unbind 0 2 :: b.smaller.map (.lam2 a c)
    | .app2 f x y =>
      [f, x, y] ++ f.smaller.map (.app2 · x y) ++ x.smaller.map (.app2 f · y) ++ y.smaller.map (.app2 f x ·)
    | .fold xs z f =>
      [xs, z, f] ++ xs.smaller.map (.fold · z f) ++ z.smaller.map (.fold xs · f) ++ f.smaller.map (.fold xs z ·)
    | .tryFold xs z f =>
      [xs, z] ++ xs.smaller.map (.tryFold · z f) ++ z.smaller.map (.tryFold xs · f) ++
        (f.smaller.filter (·.isTry)).map (.tryFold xs z ·)
    | _ => []
partial def packedSmaller : Expr → List Expr
  | .pair a b => a.smaller.map (.pair · b) ++ (packedSmaller b).map (.pair a ·)
  | .unit => []
  | e => e.smaller
partial def Arms.bodies : Arms → List Expr
  | .nil => []
  | .cons p e rest => e.unbind 0 p.binders :: rest.bodies
partial def Arms.smaller : Arms → List Arms
  | .nil => []
  | .cons p e rest =>
    (if p = .wild then [] else [.cons .wild (e.unbind 0 p.binders) .nil, .cons .wild (e.unbind 0 p.binders) rest]) ++
      [rest] ++ e.smaller.map (.cons p · rest) ++ rest.smaller.map (.cons p e ·)
end

def simpleTys : List Ty := [.int, .bool, .str]

def Prog.smaller (p : Prog) (accepted : Bool := true) : List Prog :=
  let W := p.world
  let withFn (i : Nat) (f : Fn) : Prog := { p with world := { W with fns := W.fns.set i f } }
  let mains := p.main.smaller.map fun e => { p with main := e }
  let rets := simpleTys.filterMap fun t => if p.ret = t then none else some { p with ret := t }
  let retyped := rets.flatMap fun q => p.main.smaller.map fun e => { q with main := e }
  let bodies := (W.fns.zipIdx.filter (·.1.firstErrorOf = none)).flatMap fun (f, i) =>
    f.body.smaller.map fun e => let q := withFn i { f with body := e }; { q with world := q.world.least }
  let dropFn := if W.fns.isEmpty then [] else [{ p with world := { W with fns := W.fns.dropLast } }]
  let dropDecl := if W.decls.isEmpty then [] else [{ p with world := { W with decls := W.decls.dropLast } }]
  let dropCase := W.decls.zipIdx.filterMap fun (d, i) =>
    if d.cases.length > 1 then some { p with world := { W with decls := W.decls.set i { d with cases := d.cases.dropLast } } }
    else none
  ((dropFn ++ dropDecl ++ dropCase ++ mains ++ retyped ++ bodies).map Prog.settle).filter (·.accepts = accepted)

def Prog.answer (p : Prog) (pre : String) : String :=
  if !p.accepts then "refuse\t" else
  match p.run 4000 with
  | .val _ v => "value\t" ++ v.text ⟨pre, p.world⟩
  | .abort => "abort\t"
  | _ => "BROKEN\t"

def reduced (seed : Nat) (path : List Nat) : Prog :=
  path.foldl (fun p i => (p.smaller p.accepts).getD i p) (progAt seed).1

def candidates (seed : Nat) (path : List Nat) : List String :=
  let pre := s!"p{seed}"
  let p := reduced seed path
  (p.smaller p.accepts).zipIdx.map fun (p, i) =>
    s!"{i}\tsmaller\t{p.answer pre}\t" ++ "\\n".intercalate (p.lines pre)

end AlmideCore

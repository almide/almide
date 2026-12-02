(* GuardPartOwnShape.v -- THE SHAPE OF A FUNCTION THAT STORES ONLY INTO WHAT
   IT ALLOCATED, as a computation on a tree and on what the fifth rule's
   statement lists for it; and how many functions of a module have it.

   This file needs develop's files only (the reader of a module's bytes, the
   trees, the fifth rule): the module statements of that rule compute
   `own_count` beside `all_ok`, on the same lists. What is PROVED of a
   function of this shape is GuardPartTrail.v's `own_fun_chain`.

     lone_plain, lone_grow   an instruction that writes neither memory nor a
                             global; a tree that holds a `memory.grow`
                             (GuardPartLeaves.v's `qplain` and `may_grow`,
                             written again here so as not to need that file:
                             GuardPartTrail.v shows them the same).
     own_only                the shape.
     exported_fns            the function indices a module exports.
     own_count               of a module, its allocator and the lists of a
                             statement: how many functions the statement
                             lists; how many of them have the shape; of
                             those, how many hold a store, how many a call of
                             the allocator, how many the module exports, and
                             how many it exports that hold a store.

   NOT SAID HERE: anything of the functions counted. `own_fun_chain` asks,
   besides the shape, that the kernel accepted the statement
   (`module_prov`) and that the allocator's tree is the one the heap's
   theorems are about (GuardPartAllocTree.v's `alloc_shape`, computed in the
   statements of the routines); and it speaks of executions that end, under
   the allocator's premises at each call. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed.
Import ListNotations.
Open Scope Z_scope.

(* An instruction that writes neither memory nor a global. *)
Definition lone_plain (i : plain) : bool :=
  match i with
  | QGSet _ | QStore _ _ | QCopy | QFill => false
  | _ => true
  end.

(* Whether a tree holds an instruction of the environment's that may write
   memory (`memory.grow`). *)
Fixpoint lone_grow1 (n : node) : bool :=
  match n with
  | NBlock _ _ body => existsb lone_grow1 body
  | NLoop _ _ body => existsb lone_grow1 body
  | NIf _ _ _ thn els => existsb lone_grow1 thn || existsb lone_grow1 els
  | NOther _ _ _ wm => wm
  | _ => false
  end.

Definition lone_grow (ns : list node) : bool := existsb lone_grow1 ns.

(* Every source is a call of the allocator with a constant size `n` below
   2^31 on top, and `w` bytes from offset `ofs` end within twelve and `n`. *)
Definition sized_all (ofs w : Z) (l : list src) : bool :=
  forallb (fun r => match r with
                    | SSized n => (0 <=? n) && (n <? 2147483648) && (ofs + w <=? 12 + n)
                    | _ => false
                    end) l.

(* An instruction that is no control: one that writes neither memory nor a
   global; or a store, twelve bytes or more past its address, that the fifth
   rule's statement lists (its address operand: the second from the top) with
   sources that are all such calls. No `global.set`, no copy, no fill. *)
Definition own_store (want : list (Z * nat * list src)) (qi : nat * plain) : bool :=
  match snd qi with
  | QStore op ofs =>
      match width op with
      | Some w =>
          (12 <=? ofs)
          && existsb (fun e => (fst (fst e) =? Z.of_nat (fst qi)) && Nat.eqb (snd (fst e)) 1
                               && sized_all ofs w (snd e)) want
      | None => false
      end
  | i => lone_plain i
  end.

(* A tree `tf` that asks no `memory.grow`, whose writing instructions are all
   such stores, and whose calls are all of the allocator, one operand and one
   result; and the allocator's own tree `ta` holds no call that leaves one
   result (so that what "a call of the allocator left" in the fifth rule's
   statement is what a call OF `tf` left, and nothing a call inside the
   allocator's run did). *)
Definition own_only (al : Z) (ta tf : list node) (want : list (Z * nat * list src)) : bool :=
  negb (lone_grow tf)
  && forallb (own_store want) (plains tf)
  && forallb (fun c => (snd (fst (fst c)) =? al) && Nat.eqb (snd (fst c)) 1 && Nat.eqb (snd c) 1) (calls tf)
  && forallb (fun c => negb (Nat.eqb (snd c) 1)) (calls ta).

(* The function indices a module exports (its export section's entries of
   kind 0); `None` when the section is not read. *)
Fixpoint fn_exports (n : nat) (bs : list Z) : option (list Z) :=
  match n with
  | O => Some []
  | S k =>
      match name bs with
      | Some (kd :: r) =>
          match uleb 5 r with
          | Some (x, r') =>
              match fn_exports k r' with
              | Some l => Some (if kd =? 0 then x :: l else l)
              | None => None
              end
          | None => None
          end
      | _ => None
      end
  end.

Definition exported_fns (wasm : list Z) : option (list Z) :=
  match module_sections wasm with
  | Some ss =>
      match section_of 7 ss with
      | [] => Some []
      | bs =>
          match uleb 5 bs with
          | Some (n, r) => match sized n r with Some k => fn_exports k r | None => None end
          | None => None
          end
      end
  | None => None
  end.

(* SIX NUMBERS of a module, its allocator `al` and the lists `asks` of a
   statement of the fifth rule: the functions the statement lists; those of
   them whose tree has the shape `own_only` (with the allocator's tree, and
   the list the statement gives the function); of those, the ones that hold
   a store, the ones that call the allocator, the ones the module exports,
   and the ones it exports that hold a store. A function listed twice is
   counted twice. *)
Definition own_count (wasm : list Z) (al : Z) (asks : list ask) : list nat :=
  let MT := module_trees wasm in
  match tab MT al with
  | Some ta =>
      let tree_of_ask := fun a : ask => tab MT (fst (fst a)) in
      let owns := filter (fun a : ask => match tree_of_ask a with
                                         | Some tf => own_only al ta tf (snd a)
                                         | None => false
                                         end) asks in
      let ex := match exported_fns wasm with Some l => l | None => [] end in
      let stores := filter (fun a : ask => match tree_of_ask a with
                                           | Some tf => existsb (fun qi => negb (lone_plain (snd qi))) (plains tf)
                                           | None => false
                                           end) owns in
      [length asks; length owns; length stores;
       length (filter (fun a : ask => match tree_of_ask a with
                                      | Some tf => negb (Nat.eqb (length (calls tf)) 0)
                                      | None => false
                                      end) owns);
       length (filter (fun a : ask => existsb (Z.eqb (fst (fst a))) ex) owns);
       length (filter (fun a : ask => existsb (Z.eqb (fst (fst a))) ex) stores)]
  | None => []
  end.

(* A tree that calls function 5 with 8, keeps what it answers in local 0 and
   stores a word twelve bytes past it: the shape, when the statement lists
   that store's address as what a call with 8 left; not when the store is
   four bytes past it (a header word), not when the tree sets a global, and
   not when the statement lists another source. *)
Example ex_own_only :
  let tf o := [NPlain 0 (QConst 8); NCall 2 5 1 1; NPlain 4 (QSet 0); NPlain 6 (QGet 0); NPlain 8 (QConst 7);
               NPlain 10 (QStore 54 o)] in
  own_only 5 [] (tf 12) [(10, 1%nat, [SSized 8])] = true
  /\ own_only 5 [] (tf 4) [(10, 1%nat, [SSized 8])] = false
  /\ own_only 5 [] (tf 17) [(10, 1%nat, [SSized 8])] = false
  /\ own_only 5 [] (tf 12) [(10, 1%nat, [SFresh])] = false
  /\ own_only 5 [] (tf 12 ++ [NPlain 12 (QGSet 0)]) [(10, 1%nat, [SSized 8])] = false
  /\ own_only 5 [NCall 1 9 0 1] (tf 12) [(10, 1%nat, [SSized 8])] = false
  /\ own_only 6 [] (tf 12) [(10, 1%nat, [SSized 8])] = false.
Proof. repeat split; vm_compute; reflexivity. Qed.

Print Assumptions ex_own_only.

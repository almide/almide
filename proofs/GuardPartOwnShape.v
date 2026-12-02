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
     store_class, fn_why     WHERE THE SHAPE FAILS: what the statement's list
                             says of one store; and of a tree that holds a
                             store, the first thing that keeps it outside the
                             shape, asked in a fixed order (the last three:
                             the shape but for calls of functions that only
                             read, `reads_upto`, and for `global.set`s of
                             globals other than the frontier's, `lone_gget`).
     own_why                 of a module: its listed functions that hold a
                             store, by that first thing; and the exported
                             ones of them, by it.
     own_wide                THE WIDER SHAPE: the shape, or the shape but for
                             those calls and `global.set`s
                             (GuardPartTrailWide.v's `own_wide_chain` is
                             about it).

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

(* There is a source, and every source is a call of the allocator with a
   constant size `n` below 2^31 on top, and `w` bytes from offset `ofs` end
   within twelve and `n`. (A list WITHOUT a source says the model's run never
   comes to the access: the theorem would hold of it, for nothing; the shape
   refuses it, so that a function counted as of the shape is one whose stores
   each have a source.) *)
Definition sized_all (ofs w : Z) (l : list src) : bool :=
  match l with [] => false | _ :: _ => true end
  && forallb (fun r => match r with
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

(* ── where the shape fails ── *)

(* What the statement's list `want` says of one instruction that is no
   control, when it is a store:
     0  the shape's store (`own_store`): listed, with sources that are all
        calls of the allocator with a constant size the store ends within,
        and twelve bytes or more past its address;
     1  listed so, but LESS than twelve bytes past its address (a word of the
        head of a block allocated there);
     2  listed, but with another source among them (a constant address, a
        parameter, a call whose size is no constant), past the size asked,
        or with no source at all;
     3  NOT LISTED: the fifth rule's statement says nothing of its address.
   An instruction that is no store: 0. *)
Definition store_class (want : list (Z * nat * list src)) (qi : nat * plain) : nat :=
  match snd qi with
  | QStore op ofs =>
      match width op with
      | Some w =>
          match filter (fun e => (fst (fst e) =? Z.of_nat (fst qi)) && Nat.eqb (snd (fst e)) 1) want with
          | [] => 3%nat
          | es => if existsb (fun e => sized_all ofs w (snd e)) es
                  then (if 12 <=? ofs then 0%nat else 1%nat)
                  else 2%nat
          end
      | None => 3%nat
      end
  | _ => 0%nat
  end.

(* THE FUNCTIONS THAT ONLY READ, to a depth of `k` calls: a tree that holds no
   store, no `global.set`, no copy, no fill and no `memory.grow`, and calls
   by index only, functions that only read to a depth of `k - 1`
   (GuardPartLeaves.v's `tro`, written again here so as not to need that
   file). *)
Definition reads_ok (MT : list (Z * list node)) (ro : list Z) (f : Z) : bool :=
  match tab MT f with
  | Some t =>
      forallb (fun qi => lone_plain (snd qi)) (plains t) && negb (lone_grow t)
      && forallb (fun c => (0 <=? snd (fst (fst c))) && existsb (Z.eqb (snd (fst (fst c)))) ro) (calls t)
  | None => false
  end.

Fixpoint reads_upto (MT : list (Z * list node)) (k : nat) : list Z :=
  match k with
  | O => []
  | S k' => filter (reads_ok MT (reads_upto MT k')) (map fst MT)
  end.

(* The number of the first global a tree's own list reads: of the allocator's
   tree, the frontier's global (GuardPartAllocTree.v's `first_gget`, written
   again here). *)
Fixpoint lone_gget (t : list node) : option Z :=
  match t with
  | [] => None
  | NPlain _ (QGGet g) :: _ => Some g
  | _ :: r => lone_gget r
  end.

(* THE FIRST THING THAT KEEPS A TREE OUTSIDE THE SHAPE, asked in this order
   (`ro`: the functions that only read; "another function": one that is not
   the allocator):
     1  a store the statement does not list;
     2  a store listed with another source, or past the size asked;
     3  a store into the head of a block allocated there;
     4  a copy or a fill;
     5  a `global.set` of the first global the allocator's own list reads
        (the frontier's), or any `global.set` when it reads none;
     6  a `memory.grow`;
     7  a call through the table;
     8  a call of a function the module has no tree for (an import);
     9  a call of another function that is not of `ro`;
    10  anything else the shape asks (the allocator called with other than
        one operand and one result; a call that leaves one result in the
        allocator's own tree; the allocator among the functions that only
        read);
   and, when none of those:
    11  the shape BUT FOR calls of functions of `ro`;
    12  the shape BUT FOR `global.set`s of other globals than that one;
    13  the shape but for both;
     0  the shape.
   The questions are asked in that order and the first that holds answers:
   a tree counted under one of 1 to 10 has NONE of the things asked before
   it (one under 9 holds no store that fails the first three, no copy, no
   fill, no `global.set` of the frontier's global, no `memory.grow`, no call
   through the table or of a function without a tree), and may have any of
   those asked after it. *)
Definition fn_why (MT : list (Z * list node)) (ro : list Z) (al : Z) (ta tf : list node)
  (want : list (Z * nat * list src)) : nat :=
  let cls := map (store_class want) (plains tf) in
  let other := filter (fun c => negb (snd (fst (fst c)) =? al)) (calls tf) in
  let gs := flat_map (fun qi => match snd qi with QGSet g => [g] | _ => [] end) (plains tf) in
  if existsb (Nat.eqb 3) cls then 1%nat
  else if existsb (Nat.eqb 2) cls then 2%nat
  else if existsb (Nat.eqb 1) cls then 3%nat
  else if existsb (fun qi => match snd qi with QCopy | QFill => true | _ => false end) (plains tf) then 4%nat
  else if match lone_gget ta with
          | Some gl => existsb (Z.eqb gl) gs
          | None => match gs with [] => false | _ => true end
          end then 5%nat
  else if lone_grow tf then 6%nat
  else if existsb (fun c => snd (fst (fst c)) <? 0) other then 7%nat
  else if existsb (fun c => match tab MT (snd (fst (fst c))) with None => true | Some _ => false end) other
       then 8%nat
  else if existsb (fun c => negb (existsb (Z.eqb (snd (fst (fst c)))) ro)) other then 9%nat
  else if negb (forallb (fun c => negb (snd (fst (fst c)) =? al) || (Nat.eqb (snd (fst c)) 1 && Nat.eqb (snd c) 1))
                        (calls tf)
                && forallb (fun c => negb (Nat.eqb (snd c) 1)) (calls ta)
                && negb (existsb (Z.eqb al) ro))
       then 10%nat
  else match other, gs with
       | [], [] => 0%nat
       | _ :: _, [] => 11%nat
       | [], _ :: _ => 12%nat
       | _ :: _, _ :: _ => 13%nat
       end.

(* THE WIDER SHAPE: `own_only`, but the tree may also hold `global.set`s of
   globals other than `gl`, and calls, by index, of functions of `ro` (none
   of them at the position of a call of the allocator); and the allocator is
   not of `ro`. With `gl` the first global the allocator's list reads and
   `ro` the functions that only read, a tree that holds a store has it when
   `fn_why` answers 0, 11, 12 or 13 and no two calls of it share a position
   (the tools compare the two counts; no lemma here says so). What is PROVED
   of a function of this shape is GuardPartTrailWide.v's `own_wide_chain`. *)
Definition own_wide (al gl : Z) (ro : list Z) (ta tf : list node) (want : list (Z * nat * list src)) : bool :=
  negb (lone_grow tf)
  && forallb (fun qi => match snd qi with
                        | QGSet g => negb (g =? gl)
                        | _ => own_store want qi
                        end) (plains tf)
  && forallb (fun c => if snd (fst (fst c)) =? al
                       then Nat.eqb (snd (fst c)) 1 && Nat.eqb (snd c) 1
                       else (0 <=? snd (fst (fst c))) && existsb (Z.eqb (snd (fst (fst c)))) ro
                            && negb (existsb (fun c' => Nat.eqb (fst (fst (fst c'))) (fst (fst (fst c)))
                                                        && (snd (fst (fst c')) =? al)) (calls tf)))
             (calls tf)
  && forallb (fun c => negb (Nat.eqb (snd c) 1)) (calls ta)
  && negb (existsb (Z.eqb al) ro).

(* THE WIDER SHAPE, ITS CALLS READ ONCE: what of `own_wide` does not depend
   on the functions that may be called (`wide_base`), the functions the tree
   calls besides the allocator (`wide_others`), and the two put together
   (`wide_fast`). `own_wide_fast`: the same answer as `own_wide`. The columns
   below compute this one (a tree's calls are read once, not once per call),
   so that what they count is what `own_wide` says. *)
Definition wide_base (al gl : Z) (ta tf : list node) (want : list (Z * nat * list src)) : bool :=
  let cs := calls tf in
  let ap := flat_map (fun c' => if snd (fst (fst c')) =? al then [fst (fst (fst c'))] else []) cs in
  negb (lone_grow tf)
  && forallb (fun qi => match snd qi with
                        | QGSet g => negb (g =? gl)
                        | _ => own_store want qi
                        end) (plains tf)
  && forallb (fun c => if snd (fst (fst c)) =? al
                       then Nat.eqb (snd (fst c)) 1 && Nat.eqb (snd c) 1
                       else (0 <=? snd (fst (fst c))) && negb (existsb (Nat.eqb (fst (fst (fst c)))) ap))
             cs
  && forallb (fun c => negb (Nat.eqb (snd c) 1)) (calls ta).

Definition wide_others (al : Z) (tf : list node) : list Z :=
  flat_map (fun c => if snd (fst (fst c)) =? al then [] else [snd (fst (fst c))]) (calls tf).

Definition wide_fast (base : bool) (others ro : list Z) (al : Z) : bool :=
  base && forallb (fun x => existsb (Z.eqb x) ro) others && negb (existsb (Z.eqb al) ro).

Lemma wide_pos : forall (al : Z) (p : nat) (cs : list (nat * Z * nat * nat)),
  existsb (fun c' => Nat.eqb (fst (fst (fst c'))) p && (snd (fst (fst c')) =? al)) cs
  = existsb (Nat.eqb p) (flat_map (fun c' => if snd (fst (fst c')) =? al then [fst (fst (fst c'))] else []) cs).
Proof.
  intros al p cs. induction cs as [|c r IH]; [reflexivity |].
  cbn [existsb flat_map]. rewrite IH. destruct (snd (fst (fst c)) =? al).
  - cbn [app existsb]. rewrite andb_true_r. rewrite (Nat.eqb_sym p). reflexivity.
  - cbn [app]. rewrite andb_false_r. reflexivity.
Qed.

Lemma wide_calls : forall (al : Z) (ro : list Z) (cs0 cs : list (nat * Z * nat * nat)),
  forallb (fun c => if snd (fst (fst c)) =? al
                    then Nat.eqb (snd (fst c)) 1 && Nat.eqb (snd c) 1
                    else (0 <=? snd (fst (fst c))) && existsb (Z.eqb (snd (fst (fst c)))) ro
                         && negb (existsb (fun c' => Nat.eqb (fst (fst (fst c'))) (fst (fst (fst c)))
                                                     && (snd (fst (fst c')) =? al)) cs0))
          cs
  = forallb (fun c => if snd (fst (fst c)) =? al
                      then Nat.eqb (snd (fst c)) 1 && Nat.eqb (snd c) 1
                      else (0 <=? snd (fst (fst c)))
                           && negb (existsb (Nat.eqb (fst (fst (fst c))))
                                            (flat_map (fun c' => if snd (fst (fst c')) =? al
                                                                 then [fst (fst (fst c'))] else []) cs0)))
            cs
    && forallb (fun x => existsb (Z.eqb x) ro)
               (flat_map (fun c => if snd (fst (fst c)) =? al then [] else [snd (fst (fst c))]) cs).
Proof.
  intros al ro cs0 cs. induction cs as [|c r IH]; [reflexivity |].
  cbn [forallb flat_map]. rewrite IH. rewrite (wide_pos al (fst (fst (fst c))) cs0).
  destruct (snd (fst (fst c)) =? al).
  - cbn [app]. rewrite andb_assoc. reflexivity.
  - cbn [app forallb].
    destruct (0 <=? snd (fst (fst c))); destruct (existsb (Z.eqb (snd (fst (fst c)))) ro);
      destruct (negb (existsb (Nat.eqb (fst (fst (fst c))))
                              (flat_map (fun c' => if snd (fst (fst c')) =? al then [fst (fst (fst c'))] else [])
                                        cs0)));
      cbn [andb]; try reflexivity; rewrite andb_false_r; reflexivity.
Qed.

Lemma own_wide_fast : forall al gl ro ta tf want,
  own_wide al gl ro ta tf want = wide_fast (wide_base al gl ta tf want) (wide_others al tf) ro al.
Proof.
  intros al gl ro ta tf want. unfold own_wide, wide_fast, wide_base, wide_others. cbv zeta.
  rewrite (wide_calls al ro (calls tf) (calls tf)).
  destruct (negb (lone_grow tf)); [| reflexivity]. cbn [andb].
  destruct (forallb (fun qi => match snd qi with
                               | QGSet g => negb (g =? gl)
                               | _ => own_store want qi
                               end) (plains tf)); [| reflexivity]. cbn [andb].
  destruct (forallb (fun c => negb (Nat.eqb (snd c) 1)) (calls ta)).
  - rewrite !andb_true_r. reflexivity.
  - rewrite !andb_false_r. cbn [andb]. reflexivity.
Qed.

(* The tree of `ex_own_only` below, with a `global.set` of global 1 and a
   call of function 7 after its store: the wider shape, when the frontier's
   global is 0 and function 7 only reads; not when the global set is the
   frontier's, when the function called is not among those that only read,
   when the allocator is among them, or when the call stands at the
   position of the call of the allocator. *)
Example ex_own_wide :
  let tf := [NPlain 0 (QConst 8); NCall 2 5 1 1; NPlain 4 (QSet 0); NPlain 6 (QGet 0); NPlain 8 (QConst 7);
             NPlain 10 (QStore 54 12)] in
  let w := [(10, 1%nat, [SSized 8])] in
  own_wide 5 0 [7] [] (tf ++ [NPlain 12 (QGSet 1); NCall 14 7 0 0]) w = true
  /\ own_wide 5 0 [7] [] (tf ++ [NPlain 12 (QGSet 0)]) w = false
  /\ own_wide 5 0 [7] [] (tf ++ [NCall 14 8 0 0]) w = false
  /\ own_wide 5 0 [5; 7] [] tf w = false
  /\ own_wide 5 0 [7] [] (tf ++ [NCall 2 7 0 0]) w = false.
Proof. repeat split; vm_compute; reflexivity. Qed.

(* The list a statement gives a function (the first, when it lists it more
   than once; none when it does not list it: a function that holds no load
   and no store). *)
Fixpoint want_for (asks : list ask) (f : Z) : list (Z * nat * list src) :=
  match asks with
  | [] => []
  | a :: r => if fst (fst a) =? f then snd a else want_for r f
  end.

(* THROUGH CALLS OF FUNCTIONS OF THE SAME SHAPE, to a depth of `j`: the
   functions whose tree has the wider shape (computed as `wide_fast`:
   `own_wide_fast`) when the functions it may call
   are, besides the allocator, those of the depth before (at depth 0: `ro`,
   the functions that only read). A store of such a function may then be
   into what the statement lists as left by a call of the allocator INSIDE
   a function it called. A COUNT ONLY: NO THEOREM IS ABOUT THIS LIST
   (`own_wide_chain` is of the wider shape with the functions that only
   read; an execution through a function of this list that writes is not
   spoken of). *)
Fixpoint comp_upto (MT : list (Z * list node)) (al gl : Z) (ta : list node) (asks : list ask) (ro : list Z)
  (j : nat) : list Z :=
  match j with
  | O => ro
  | S j' =>
      let G := comp_upto MT al gl ta asks ro j' in
      filter (fun f => match tab MT f with
                       | Some tf => wide_fast (wide_base al gl ta tf (want_for asks f)) (wide_others al tf) G al
                       | None => false
                       end) (map fst MT)
  end.

(* THIRTY-SIX NUMBERS of a module, its allocator and the lists of a statement
   of the fifth rule: the listed functions whose tree HOLDS A STORE, by
   `fn_why` (fourteen numbers: 0 to 13; the functions that only read are
   taken to a depth of eight calls); those of them the module exports, by
   it (fourteen more); how many of the first and of the second have the
   wider shape `own_wide` (two more); and how many of the first and of the
   second have it when the functions they may call are those of `comp_upto`
   at depth one -- the functions of the wider shape themselves, ONE CALL
   DEEP (two more: a count no theorem is about). Then FOUR DENOMINATORS:
   the functions the kernel reads a tree for; those of them that only read
   (to a depth of eight calls); the functions the module exports that have
   a tree (each once); and those of them that only read. The first of each
   fourteen is
   `own_count`'s third and sixth number. A function listed twice is counted
   twice. A COUNT OF SHAPES: nothing is said here of the functions counted
   under 1 to 13, and what a wider theorem would need of them is not
   measured by the order of the questions. *)
Definition own_why (wasm : list Z) (al : Z) (asks : list ask) : list nat :=
  let MT := module_trees wasm in
  match tab MT al with
  | Some ta =>
      let ro := reads_upto MT 8 in
      let ex := match exported_fns wasm with Some l => l | None => [] end in
      let cp := match lone_gget ta with Some gl => comp_upto MT al gl ta asks ro 1 | None => [] end in
      let ws := flat_map (fun a : ask =>
                            match tab MT (fst (fst a)) with
                            | Some tf =>
                                if existsb (fun qi => match snd qi with QStore _ _ => true | _ => false end)
                                           (plains tf)
                                then let b := match lone_gget ta with
                                              | Some gl => wide_base al gl ta tf (snd a)
                                              | None => false
                                              end in
                                     let os := wide_others al tf in
                                     [(fn_why MT ro al ta tf (snd a), existsb (Z.eqb (fst (fst a))) ex,
                                       wide_fast b os ro al, wide_fast b os cp al)]
                                else []
                            | None => []
                            end) asks in
      map (fun k => length (filter (fun w => Nat.eqb (fst (fst (fst w))) k) ws)) (seq 0 14)
      ++ map (fun k => length (filter (fun w => Nat.eqb (fst (fst (fst w))) k && snd (fst (fst w))) ws)) (seq 0 14)
      ++ [length (filter (fun w => snd (fst w)) ws); length (filter (fun w => snd (fst w) && snd (fst (fst w))) ws);
          length (filter (fun w => snd w) ws); length (filter (fun w => snd w && snd (fst (fst w))) ws)]
      ++ (let exd := filter (fun x => match tab MT x with Some _ => true | None => false end) (nodup Z.eq_dec ex) in
          [length MT; length ro; length exd; length (filter (fun x => existsb (Z.eqb x) ro) exd)])
  | None => []
  end.

(* A tree without a block, a loop, a branch or a return: instructions that
   are no control, and calls, one after the other. *)
Definition straight (t : list node) : bool :=
  forallb (fun n => match n with NPlain _ _ | NCall _ _ _ _ => true | _ => false end) t.

Definition stores_in (t : list node) : nat :=
  length (filter (fun qi => match snd qi with QStore _ _ => true | _ => false end) (plains t)).

(* The largest constant size among the sources a statement's list gives. *)
Definition size_max (want : list (Z * nat * list src)) : Z :=
  fold_left (fun m e => fold_left (fun m' r => match r with SSized n => Z.max m' n | _ => m' end) (snd e) m) want 0.

(* ELEVEN NUMBERS of a module, its allocator and the lists of a statement of
   the fifth rule:
     0  the functions the statement lists, EACH ONCE (the other columns count
        a function listed twice twice: they count what this one counts when
        this number is `own_count`'s first);
     1  the stores the trees of the listed functions hold;
     2  the stores the trees of the functions of the shape `own_only` hold;
     3  the stores the trees of the functions of the wider shape `own_wide`
        hold (the functions that only read: to a depth of eight calls);
   and, of the functions of the shape `own_only` that hold a store
   (`own_count`'s third number):
     4  those whose tree is straight (`straight`);
     5  those that call the allocator once;   6  twice;
     7  the most stores one of them holds;
     8  the most calls of the allocator one of them holds;
     9  the largest constant size its statement's lists give one of them
        (100,000 when it is larger);
    10  those every list of whose statement has a source (all of them, by
        `sized_all`, for the lists of their stores; the lists of their loads
        are asked here too). *)
Definition own_more_of (MT : list (Z * list node)) (al : Z) (asks : list ask) : list nat :=
  match tab MT al with
  | Some ta =>
      let ro := reads_upto MT 8 in
      let withs := flat_map (fun a : ask => match tab MT (fst (fst a)) with
                                            | Some tf => [(tf, snd a)]
                                            | None => []
                                            end) asks in
      let owns := filter (fun x => own_only al ta (fst x) (snd x)) withs in
      let wides := match lone_gget ta with
                   | Some gl => filter (fun x => wide_fast (wide_base al gl ta (fst x) (snd x))
                                                           (wide_others al (fst x)) ro al) withs
                   | None => []
                   end in
      let sum := fun l : list (list node * list (Z * nat * list src)) =>
                   fold_left (fun n x => (n + stores_in (fst x))%nat) l 0%nat in
      let st := filter (fun x => negb (Nat.eqb (stores_in (fst x)) 0)) owns in
      let nal := fun x : list node * list (Z * nat * list src) =>
                   length (filter (fun c => snd (fst (fst c)) =? al) (calls (fst x))) in
      [length (nodup Z.eq_dec (map (fun a : ask => fst (fst a)) asks)); sum withs; sum owns; sum wides;
       length (filter (fun x => straight (fst x)) st);
       length (filter (fun x => Nat.eqb (nal x) 1) st); length (filter (fun x => Nat.eqb (nal x) 2) st);
       fold_left (fun m x => Nat.max m (stores_in (fst x))) st 0%nat;
       fold_left (fun m x => Nat.max m (nal x)) st 0%nat;
       Z.to_nat (Z.min 100000 (fold_left (fun m x => Z.max m (size_max (snd x))) st 0));
       length (filter (fun x => forallb (fun e => match snd e with [] => false | _ :: _ => true end) (snd x)) st)]
  | None => []
  end.

Definition own_more (wasm : list Z) (al : Z) (asks : list ask) : list nat :=
  own_more_of (module_trees wasm) al asks.

(* The tree of `ex_own_only` below as function 6, the same with a second
   store sixteen bytes past a second block as function 7, and function 8
   that stores into what it was handed: three functions listed, each once;
   four stores, three of them in the two functions of the shape (and of the
   wider one); of those two functions, both straight, one that calls the
   allocator once and one twice, at most two stores and two calls, the
   largest size 24, and one with a list of a load that has no source. *)
Example ex_own_more :
  let tf := [NPlain 0 (QConst 8); NCall 2 5 1 1; NPlain 4 (QSet 0); NPlain 6 (QGet 0); NPlain 8 (QConst 7);
             NPlain 10 (QStore 54 12)] in
  let tg := tf ++ [NPlain 12 (QConst 24); NCall 14 5 1 1; NPlain 16 (QConst 7); NPlain 18 (QStore 54 16)] in
  let th := [NPlain 0 (QGet 0); NPlain 2 (QConst 7); NPlain 4 (QStore 54 12)] in
  own_more_of [(5, [NPlain 0 (QGGet 0); NPlain 2 (QGSet 0)]); (6, tf); (7, tg); (8, th)] 5
    [(6, 0%nat, [(10, 1%nat, [SSized 8])]);
     (7, 0%nat, [(10, 1%nat, [SSized 8]); (18, 1%nat, [SSized 24]); (30, 0%nat, [])]);
     (8, 1%nat, [(4, 1%nat, [SParam 0])])]
  = [3; 4; 3; 3; 2; 1; 1; 2; 2; 24; 1]%nat.
Proof. vm_compute. reflexivity. Qed.

(* The tree of `ex_own_only` below, by what keeps it outside the shape: the
   shape (0); a store the statement does not list (1); a store listed with
   an unsized source, or past the size asked (2, twice); a store four bytes
   past its address (3); a copy after it (4); a `global.set` of the global
   the allocator's list reads first (5), of another (12); a call of a function
   without a tree (8), of one that sets a global (9), of one that only
   reads (11); a call that leaves one result in the allocator's tree, and
   an allocator that itself only reads (10, twice). The module's own tree of
   the allocator is one that sets a global, but in the last. *)
Example ex_fn_why :
  let tf o := [NPlain 0 (QConst 8); NCall 2 5 1 1; NPlain 4 (QSet 0); NPlain 6 (QGet 0); NPlain 8 (QConst 7);
               NPlain 10 (QStore 54 o)] in
  let w := [(10, 1%nat, [SSized 8])] in
  let wr := [NPlain 0 (QGSet 9)] in
  map (fun x => let MT := snd (fst x) in
                fn_why MT (reads_upto MT 8) (fst (fst (fst x))) (snd (fst (fst x))) (fst (snd x)) (snd (snd x)))
      [(5, [], [(5, wr)], (tf 12, w)); (5, [], [(5, wr)], (tf 12, []));
       (5, [], [(5, wr)], (tf 12, [(10, 1%nat, [SFresh])])); (5, [], [(5, wr)], (tf 17, w));
       (5, [], [(5, wr)], (tf 4, w)); (5, [], [(5, wr)], (tf 12 ++ [NPlain 12 QCopy], w));
       (5, [NPlain 0 (QGGet 0)], [(5, wr)], (tf 12 ++ [NPlain 12 (QGSet 0)], w));
       (5, [NPlain 0 (QGGet 1)], [(5, wr)], (tf 12 ++ [NPlain 12 (QGSet 0)], w));
       (6, [], [(6, wr)], (tf 12, w)); (6, [], [(5, wr); (6, wr)], (tf 12, w));
       (6, [], [(5, []); (6, wr)], (tf 12, w));
       (5, [NCall 1 9 0 1], [(5, wr)], (tf 12, w)); (5, [], [(5, [])], (tf 12, w))]
  = [0; 1; 2; 2; 3; 4; 5; 12; 8; 9; 11; 10; 10]%nat.
Proof. vm_compute. reflexivity. Qed.

(* A tree that calls function 5 with 8, keeps what it answers in local 0 and
   stores a word twelve bytes past it: the shape, when the statement lists
   that store's address as what a call with 8 left; not when the store is
   four bytes past it (a header word), not when the tree sets a global,
   not when the statement lists another source, and not when it lists the
   store WITHOUT a source. *)
Example ex_own_only :
  let tf o := [NPlain 0 (QConst 8); NCall 2 5 1 1; NPlain 4 (QSet 0); NPlain 6 (QGet 0); NPlain 8 (QConst 7);
               NPlain 10 (QStore 54 o)] in
  own_only 5 [] (tf 12) [(10, 1%nat, [SSized 8])] = true
  /\ own_only 5 [] (tf 4) [(10, 1%nat, [SSized 8])] = false
  /\ own_only 5 [] (tf 17) [(10, 1%nat, [SSized 8])] = false
  /\ own_only 5 [] (tf 12) [(10, 1%nat, [SFresh])] = false
  /\ own_only 5 [] (tf 12 ++ [NPlain 12 (QGSet 0)]) [(10, 1%nat, [SSized 8])] = false
  /\ own_only 5 [NCall 1 9 0 1] (tf 12) [(10, 1%nat, [SSized 8])] = false
  /\ own_only 6 [] (tf 12) [(10, 1%nat, [SSized 8])] = false
  /\ own_only 5 [] (tf 12) [(10, 1%nat, [])] = false.
Proof. repeat split; vm_compute; reflexivity. Qed.

Print Assumptions ex_own_only.
Print Assumptions ex_fn_why.
Print Assumptions ex_own_wide.
Print Assumptions ex_own_more.
Print Assumptions own_wide_fast.

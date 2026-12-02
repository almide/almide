(* Almide trust spine — THE LEAVES THAT ARE STEPS: a `global.set` of a global
   that is not the frontier's (no premise), and a write into the payload of a
   live object of the list (the premise: where its bytes lie).

   GuardPartLeaves.v's `mfun_leaves` hands the question "is the code a
   sequence of steps of the chain" on to the code's leaves, one at a time: a
   writing instruction, or a call. Of the calls, GuardPartHeapWorld.v's steps
   answer for the routines (each with premises), and `calls_tro` for the
   functions that only read. Of the WRITING INSTRUCTIONS this file answers
   for one kind, of the module's bytes and with no premise on the state:

     set_not_never   a global some tree of the module holds a `global.set`
                     for is none of the globals "no body sets"
                     (GuardPartGloModule.v's `never_sets`).
     gset_step       so a `global.set g` of a tree of the module, where `g`
                     is not the frontier's global, taken from whatever state
                     a chain has come to (whatever is on the stack), is a
                     step of the chain (`CFOff`): memory as it was, the
                     frontier as it was, every global no body sets as it
                     was, the objects as they were.
     reach_same      the relation that says so: from a state a chain has come
                     to with a list of objects, to a state a chain has come
                     to with the same list.
     gsets_only, calls_gsets_only
                     a function whose writing instructions are ALL such
                     `global.set`s, that holds no `memory.grow`, and whose
                     calls are all of functions that only read
                     (GuardPartLeaves.v's `tro`): a call of it, from
                     whatever state a chain has come to, is a step of the
                     chain -- by `mfun_leaves`, leaf by leaf.

     write_step      a store, a copy or a fill whose bytes lie in the
                     PAYLOAD of an object of the list (twelve past its
                     pointer, through its capacity), taken from wherever a
                     chain that started in a world has come: a step of the
                     chain (`CFIn`), the object after it a live block of
                     which nothing more is said. What the instruction leaves
                     alone is proved, not asked (GuardWrites.v's
                     `pstep1_mem`, and the world: a live block is at or
                     above the base, a static string under it).

     write_bytes_step
                     the same of the bytes the LIST says a list or a string
                     holds (no word of memory asked): so of a write within
                     the n bytes of a block `alloc(n)` answered earlier in
                     the chain, while that block is of the list.
     mfun_access_from
                     the yardstick's fifth rule, said of the module's own
                     execution: in a run of `mfun` that ended in a state, the
                     address operand of a load or a store the rule's
                     statement lists is one of its listed sources (a local
                     as the function was entered, a constant, what a call of
                     the allocator left before).
     len_step, count_word_step
                     the same of a write of the object's LENGTH word (the
                     object after it a live block of which nothing more is
                     said), and of a write of its COUNT word that leaves it
                     at least one (every object what it was: `CFCount`).

   NOT SAID: WHERE the bytes of a store, a copy or a fill of the code lie
   (that is no reading of one instruction: it is what a rule on the path to
   it would have to say, and these theorems take it as their premise);
   anything of a write of the CAPACITY word, or of a count left at zero; or of
   a `global.set` of the frontier's global
   (GuardPartHeapWorld.v's `CFBump` and `CFRaise` say what such code may
   leave, and take it as given); that the global set is one the module
   declares (the reference run's globals are every index). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartGloModule
  GuardPartHeapWorld GuardPartReadOnly GuardPartLeaves.
Import ListNotations.
Open Scope Z_scope.

(* ── a writing instruction of a tree is one of its instructions ── *)

Lemma writes_plains_all : forall b,
  Forall (fun n => forall i, In i (writes1 n) -> exists q, In (q, i) (plains1 n)) b ->
  forall i, In i (flat_map writes1 b) -> exists q, In (q, i) (flat_map plains1 b).
Proof.
  intros b Hb. induction Hb as [|n r Hn _ IH]; intros i Hin; cbn [flat_map] in *; [contradiction |].
  apply in_app_or in Hin. destruct Hin as [Hin | Hin].
  - destruct (Hn i Hin) as (q & Hq). exists q. apply in_or_app. left. exact Hq.
  - destruct (IH i Hin) as (q & Hq). exists q. apply in_or_app. right. exact Hq.
Qed.

Lemma writes1_plains : forall n i, In i (writes1 n) -> exists q, In (q, i) (plains1 n).
Proof.
  apply (each_node (fun n => forall i, In i (writes1 n) -> exists q, In (q, i) (plains1 n))).
  - intros p res body Hb i Hin. cbn [writes1 plains1] in *. exact (writes_plains_all body Hb i Hin).
  - intros p res body Hb i Hin. cbn [writes1 plains1] in *. exact (writes_plains_all body Hb i Hin).
  - intros p res he thn els Ht He i Hin. cbn [writes1 plains1] in *.
    apply in_app_or in Hin. destruct Hin as [Hin | Hin].
    + destruct (writes_plains_all thn Ht i Hin) as (q & Hq). exists q. apply in_or_app. left. exact Hq.
    + destruct (writes_plains_all els He i Hin) as (q & Hq). exists q. apply in_or_app. right. exact Hq.
  - intros n. destruct n as [pos i0 | pos res body | pos res body | pos res he thn els | pos lb | pos lb
                            | pos ls d | pos | pos | pos fx np nr | pos np nr wm]; try exact I;
      try (intros i Hin; cbn [writes1] in Hin; contradiction).
    intros i Hin. cbn [writes1] in Hin. destruct (qplain i0); [contradiction |].
    destruct Hin as [<- | []]. exists pos. cbn [plains1]. left. reflexivity.
Qed.

Lemma writes_plains : forall ns i, In i (writes ns) -> exists q, In (q, i) (plains ns).
Proof.
  intros ns i Hin. unfold writes, plains in *.
  apply writes_plains_all; [| exact Hin]. apply Forall_forall. intros n _. exact (writes1_plains n).
Qed.

(* A global a tree of the module sets is none that no body sets. *)
Lemma set_not_never : forall MT f t g,
  In (f, t) MT -> In (QGSet g) (writes t) -> never_sets MT g = false.
Proof.
  intros MT f t g Hin Hw. destruct (never_sets MT g) eqn:En; [| reflexivity]. exfalso.
  unfold never_sets in En. rewrite forallb_forall in En. specialize (En (f, t) Hin). cbn [snd] in En.
  unfold no_gset in En. rewrite forallb_forall in En.
  destruct (writes_plains t (QGSet g) Hw) as (q & Hq). specialize (En (q, QGSet g) Hq).
  cbn [snd gsets] in En. rewrite Z.eqb_refl in En. discriminate En.
Qed.

(* ══ THE STEP ═══════════════════════════════════════════════════════════ *)

Theorem gset_step : forall uo bo wasm tbl Env Tgt al gl B mem glo os os1 f t g s s',
  In (f, t) (module_trees wasm) -> In (QGSet g) (writes t) -> g <> gl ->
  pstep1 uo bo (QGSet g) s = Some s' ->
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 ->
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') os1.
Proof.
  intros uo bo wasm tbl Env Tgt al gl B mem glo os os1 f t g s s' Hin Hw Hg Hp Hc.
  cbn [pstep1] in Hp. destruct (cstk s) as [|a r]; [discriminate Hp |]. injection Hp as <-.
  cbn [cmem cglo].
  apply (CFOff uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 (cmem s) (upd_loc (cglo s) g a) Hc).
  - unfold upd_loc. destruct (g =? gl) eqn:Eg; [apply Z.eqb_eq in Eg; contradiction | reflexivity].
  - intros g' Hn. unfold upd_loc. destruct (g =? g') eqn:Eg; [| reflexivity].
    apply Z.eqb_eq in Eg. subst g'. rewrite (set_not_never (module_trees wasm) f t g Hin Hw) in Hn. discriminate Hn.
  - intros x _. reflexivity.
  - intros l bs x _ _. reflexivity.
Qed.

(* From a state a chain has come to with a list of objects, to a state a
   chain has come to with the same list. *)
Definition reach_same (uo : Z -> Z -> Z) (bo : Z -> Z -> Z -> Z) (wasm : list Z) (tbl : list Z)
  (Env : list nat -> orc) (Tgt : list nat -> nat -> Z) (al gl B : Z) (mem glo : Z -> Z) (os : list obj)
  (a b : mg) : Prop :=
  forall os1, calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (fst a) (snd a) os1 ->
              calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (fst b) (snd b) os1.

(* ══ A FUNCTION THAT WRITES NOTHING ELSE ════════════════════════════════ *)

(* Every writing instruction of the tree is a `global.set` of a global other
   than `gl`, and it holds no `memory.grow`. *)
Definition gsets_only (gl : Z) (t : list node) : bool :=
  forallb (fun i => match i with QGSet g => negb (g =? gl) | _ => false end) (writes t) && negb (may_grow t).

Theorem calls_gsets_only : forall uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 k f t path loc ev s',
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 ->
  tab (module_trees wasm) f = Some t -> gsets_only gl t = true ->
  calls_among (tro (module_trees wasm) k) t = true ->
  ends uo bo wasm tbl Env Tgt f loc mem1 glo1 s' path ev ->
  calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') os1.
Proof.
  intros uo bo wasm tbl Env Tgt al gl B mem glo os mem1 glo1 os1 k f t path loc ev s' Hc Tf Hgo Hca
         (d & fuel & tr & o & Em & Hend).
  apply andb_prop in Hgo. destruct Hgo as [Hws Hng]. apply negb_true_iff in Hng.
  rewrite forallb_forall in Hws.
  set (R := reach_same uo bo wasm tbl Env Tgt al gl B mem glo os).
  assert (HR : across uo bo (tab (module_trees wasm)) tbl Env Tgt R f).
  { apply (mfun_leaves uo bo (tab (module_trees wasm)) tbl Env Tgt R f t).
    - intros a os2 H2. exact H2.
    - intros a b c Hab Hbc os2 H2. exact (Hbc os2 (Hab os2 H2)).
    - exact Tf.
    - (* its calls: of functions that only read *)
      intros q y np nr Hy.
      unfold calls_among in Hca. rewrite forallb_forall in Hca. specialize (Hca (q, y, np, nr) Hy).
      cbn [fst snd] in Hca. apply andb_prop in Hca. destruct Hca as [H0 Hro].
      apply Z.leb_le in H0. apply existsb_exists in Hro. destruct Hro as (z & Hz & Ez). apply Z.eqb_eq in Ez. subst z.
      split; [| split].
      + intros _ _ d2 fuel2 path2 s0 tr2 o2 sf2 Em2 He2 os2 H2.
        pose proof (tro_keeps uo bo tbl Env Tgt (module_trees wasm) k y Hz d2 fuel2 path2 s0 tr2 o2 sf2 Em2 He2) as Ek.
        cbv beta in Ek. rewrite Ek. exact H2.
      + intros _ En. exfalso. destruct (tro_tree (module_trees wasm) k y Hz) as (t2 & E2). rewrite E2 in En. discriminate En.
      + intros Hneg. lia.
    - (* its writing instructions: `global.set`s of other globals than the frontier's *)
      intros i Hi s0 s1 Hp os2 H2.
      pose proof (Hws i Hi) as Hk. destruct i; try discriminate Hk.
      apply negb_true_iff in Hk. apply Z.eqb_neq in Hk.
      exact (gset_step uo bo wasm tbl Env Tgt al gl B mem glo os os2 f t g s0 s1
               (tab_in (module_trees wasm) f t Tf) Hi Hk Hp H2).
    - intros Hg. rewrite Hng in Hg. discriminate Hg. }
  exact (HR d fuel path _ tr o s' Em Hend os1 Hc).
Qed.

(* A module of two functions: function 0 `(param i32) global.get 0 i32.const 1
   i32.add global.set 0` sets global 0; function 1 stores. The first writes
   nothing but a global other than global 1; the second does not. *)
Definition ex_gs_mod : list Z :=
  [ 0; 97; 115; 109; 1; 0; 0; 0;
    1; 8; 2; 96; 1; 127; 0; 96; 0; 0;
    3; 3; 2; 0; 1;
    5; 3; 1; 0; 1;
    6; 6; 1; 127; 1; 65; 0; 11;
    10; 21; 2;
      9; 0; 35; 0; 65; 1; 106; 36; 0; 11;
      9; 0; 65; 0; 65; 7; 54; 2; 0; 11 ].

Example ex_gsets_only :
  map (fun ft => gsets_only 1 (snd ft)) (module_trees ex_gs_mod) = [true; false].
Proof. vm_compute. reflexivity. Qed.

(* ══ A WRITE INTO A LIVE OBJECT'S BLOCK, PAST ITS HEADER ══════════════════ *)

(* A store, a copy or a fill whose bytes (GuardWrites.v's `wrange`: read of
   the stack the instruction is come to with) lie in the PAYLOAD of an object
   of the list -- from twelve past its pointer through the bytes its capacity
   word counts -- is a step of the chain, from wherever a chain that started
   in a world has come: the object is after a live block of which nothing more
   is said (GuardPartHeapWorld.v's `CFIn`), and every other object is what it
   was. No premise is left of what the instruction leaves alone: that is
   GuardWrites.v's `pstep1_mem` and the world the chain has come to (a live
   block lies at or above the heap's base, a static string under it).

   WHAT IS ASKED IS WHERE THE BYTES LIE. That an address the code computes is
   such an address is the premise here: the yardstick's fifth rule says of a
   store "within twelve and n bytes past what the allocator answered in this
   execution", and nothing here joins that statement to this one. And a write
   of a header word (the count, the length, the capacity) is none of these. *)
Theorem write_step : forall wasm al ta gl,
  tab (module_trees wasm) al = Some ta -> GuardPartAllocTree.first_gget ta = Some gl ->
  forall uo bo tbl Env Tgt, GuardFreeRun.clz_means uo ->
  forall B mem glo os L F, world B L F mem (u32 (glo gl)) os ->
  forall os1 i (s s' : cst) o lo n,
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 ->
    pstep1 uo bo i s = Some s' -> wrange i (cstk s) = Some (lo, n) ->
    In o os1 -> olive o = true ->
    u32 (optr o) + 12 <= lo -> lo + n <= u32 (optr o) + 12 + word (cmem s) (u32 (optr o) + 8) ->
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') (OBlk (optr o) :: others (optr o) os1).
Proof.
  intros wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L F W os1 i s s' o lo n Hc Hp Hw Hin Hlive Hlo Hhi.
  destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hc L F W)
    as (L1 & F1 & Inv & _ & _ & Hos).
  destruct Inv as (_ & _ & _ & Hocc & _).
  (* the object's block lies at or above the base *)
  assert (HB : B <= u32 (optr o)).
  { pose proof (Hos o Hin) as Ho. destruct o as [t c | l bs | l bs | q]; cbn [olive] in Hlive; try discriminate Hlive;
      cbn [obj_ok optr] in Ho |- *.
    - destruct Ho as (ct & Hl & _). destruct (Hocc _ (or_introl Hl)) as (_ & Bb & _). exact Bb.
    - destruct Ho as (cl & Hl & _). destruct (Hocc _ (or_introl Hl)) as (_ & Bb & _). exact Bb.
    - destruct Ho as (cq & Hl). destruct (Hocc _ (or_introl Hl)) as (_ & Bb & _). exact Bb. }
  (* a byte outside the instruction's bytes is what it was *)
  assert (Hout : forall x, ~ (lo <= x < lo + n) -> cmem s' x = cmem s x).
  { intros x Hx. apply (pstep1_mem uo bo i s s' Hp). intros lo' n' E. rewrite Hw in E. injection E as <- <-. exact Hx. }
  (* the globals are what they were *)
  assert (Eg : cglo s' = cglo s).
  { destruct i as [ | l0 | l0 | l0 | g0 | g0 | z | z | op | op | op off | op off | | | | ]; cbn [wrange] in Hw;
      try discriminate Hw; cbn [pstep1] in Hp.
    all: destruct (cstk s) as [|v1 st]; cbv beta iota in Hp; try discriminate Hp.
    all: destruct st as [|v2 st]; cbv beta iota in Hp; try discriminate Hp.
    - injection Hp as <-. reflexivity.
    - destruct st as [|v3 st]; [discriminate Hp |]. injection Hp as <-. reflexivity.
    - destruct st as [|v3 st]; [discriminate Hp |]. injection Hp as <-. reflexivity. }
  rewrite Eg.
  apply (CFIn uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 (cmem s') (cglo s) o Hc).
  - reflexivity.
  - intros g _. reflexivity.
  - exact Hin.
  - exact Hlive.
  - intros x _ _ Hx. apply Hout. lia.
  - intros l bs x Hs Hx. apply Hout.
    pose proof (Hos _ Hs) as Ho. cbn [obj_ok] in Ho. destruct Ho as (_ & Hend & _). lia.
Qed.

(* THE SAME OF THE BYTES THE LIST SAYS AN OBJECT HOLDS: a write within the
   bytes of a list or a string of the list (`OBytes r bs`: from twelve past
   `r`, `length bs` bytes) is a step -- no word of memory is asked, for the
   world says the block's capacity holds those bytes. The object the
   allocator's step puts in the list (GuardPartHeapWorld.v's `CFAlloc`: the
   block it answered, of the bytes asked for) is such an object: so A WRITE
   WITHIN THE n BYTES OF A BLOCK `alloc(n)` ANSWERED EARLIER IN THE CHAIN,
   while the block is still of the list, is a step of the chain. *)
Theorem write_bytes_step : forall wasm al ta gl,
  tab (module_trees wasm) al = Some ta -> GuardPartAllocTree.first_gget ta = Some gl ->
  forall uo bo tbl Env Tgt, GuardFreeRun.clz_means uo ->
  forall B mem glo os L F, world B L F mem (u32 (glo gl)) os ->
  forall os1 i (s s' : cst) r bs lo n,
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 ->
    pstep1 uo bo i s = Some s' -> wrange i (cstk s) = Some (lo, n) ->
    In (OBytes r bs) os1 ->
    u32 r + 12 <= lo -> lo + n <= u32 r + 12 + Z.of_nat (length bs) ->
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') (OBlk r :: others r os1).
Proof.
  intros wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L F W os1 i s s' r bs lo n Hc Hp Hw Hin Hlo Hhi.
  destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hc L F W)
    as (L1 & F1 & Inv & _ & _ & Hos).
  destruct Inv as (_ & _ & _ & _ & _ & _ & _ & Hcap).
  pose proof (Hos _ Hin) as Ho. cbn [obj_ok] in Ho. destruct Ho as (cl & Hl & _ & Hfit & _).
  pose proof (Hcap _ Hl) as Ec. cbn [fst snd] in Ec.
  apply (write_step wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L F W os1 i s s' (OBytes r bs) lo n Hc Hp Hw
           Hin eq_refl); cbn [optr]; [exact Hlo |].
  rewrite Ec. lia.
Qed.

(* What the three theorems of a write share: the block of a live object of
   the list lies at or above the base; the instruction leaves every byte
   outside its own and the globals as they were; a static string of the list
   ends at or under the base. *)
Lemma write_facts : forall wasm al ta gl,
  tab (module_trees wasm) al = Some ta -> GuardPartAllocTree.first_gget ta = Some gl ->
  forall uo bo tbl Env Tgt, GuardFreeRun.clz_means uo ->
  forall B mem glo os L F, world B L F mem (u32 (glo gl)) os ->
  forall os1 i (s s' : cst) o lo n,
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 ->
    pstep1 uo bo i s = Some s' -> wrange i (cstk s) = Some (lo, n) ->
    In o os1 -> olive o = true ->
    B <= u32 (optr o) /\ cglo s' = cglo s
    /\ (forall x, ~ (lo <= x < lo + n) -> cmem s' x = cmem s x)
    /\ (forall l bs, In (OStat l bs) os1 -> u32 l + 12 + Z.of_nat (length bs) <= B).
Proof.
  intros wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L F W os1 i s s' o lo n Hc Hp Hw Hin Hlive.
  destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hc L F W)
    as (L1 & F1 & Inv & _ & _ & Hos).
  destruct Inv as (_ & _ & _ & Hocc & _).
  split.
  { pose proof (Hos o Hin) as Ho. destruct o as [t c | l bs | l bs | q]; cbn [olive] in Hlive; try discriminate Hlive;
      cbn [obj_ok optr] in Ho |- *.
    - destruct Ho as (ct & Hl & _). destruct (Hocc _ (or_introl Hl)) as (_ & Bb & _). exact Bb.
    - destruct Ho as (cl & Hl & _). destruct (Hocc _ (or_introl Hl)) as (_ & Bb & _). exact Bb.
    - destruct Ho as (cq & Hl). destruct (Hocc _ (or_introl Hl)) as (_ & Bb & _). exact Bb. }
  split.
  { destruct i as [ | l0 | l0 | l0 | g0 | g0 | z | z | op | op | op off | op off | | | | ]; cbn [wrange] in Hw;
      try discriminate Hw; cbn [pstep1] in Hp.
    all: destruct (cstk s) as [|v1 st]; cbv beta iota in Hp; try discriminate Hp.
    all: destruct st as [|v2 st]; cbv beta iota in Hp; try discriminate Hp.
    - injection Hp as <-. reflexivity.
    - destruct st as [|v3 st]; [discriminate Hp |]. injection Hp as <-. reflexivity.
    - destruct st as [|v3 st]; [discriminate Hp |]. injection Hp as <-. reflexivity. }
  split.
  { intros x Hx. apply (pstep1_mem uo bo i s s' Hp). intros lo' n' E. rewrite Hw in E. injection E as <- <-. exact Hx. }
  intros l bs Hs. pose proof (Hos _ Hs) as Ho. cbn [obj_ok] in Ho. destruct Ho as (_ & Hend & _). exact Hend.
Qed.

(* A WRITE OF A LIVE OBJECT'S LENGTH WORD (the four bytes four past its
   pointer): a step of the chain as a write into its payload is -- the object
   is after a live block of which nothing more is said. *)
Theorem len_step : forall wasm al ta gl,
  tab (module_trees wasm) al = Some ta -> GuardPartAllocTree.first_gget ta = Some gl ->
  forall uo bo tbl Env Tgt, GuardFreeRun.clz_means uo ->
  forall B mem glo os L F, world B L F mem (u32 (glo gl)) os ->
  forall os1 i (s s' : cst) o lo n,
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 ->
    pstep1 uo bo i s = Some s' -> wrange i (cstk s) = Some (lo, n) ->
    In o os1 -> olive o = true ->
    u32 (optr o) + 4 <= lo -> lo + n <= u32 (optr o) + 8 ->
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') (OBlk (optr o) :: others (optr o) os1).
Proof.
  intros wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L F W os1 i s s' o lo n Hc Hp Hw Hin Hlive Hlo Hhi.
  destruct (write_facts wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L F W os1 i s s' o lo n Hc Hp Hw Hin
              Hlive) as (HB & Eg & Hout & Hst).
  rewrite Eg.
  apply (CFIn uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 (cmem s') (cglo s) o Hc).
  - reflexivity.
  - intros g _. reflexivity.
  - exact Hin.
  - exact Hlive.
  - intros x _ Hx _. apply Hout. lia.
  - intros l bs x Hs Hx. apply Hout. pose proof (Hst l bs Hs). lia.
Qed.

(* A WRITE OF A LIVE OBJECT'S COUNT WORD (the four bytes at its pointer) THAT
   LEAVES IT AT LEAST ONE -- a reference taken, or given back while another
   holds the object, by code that is not the routines: a step of the chain,
   every object what it was (`CFCount`). A write that leaves the count at
   zero is none: the block is then given up, which is the routines' step. *)
Theorem count_word_step : forall wasm al ta gl,
  tab (module_trees wasm) al = Some ta -> GuardPartAllocTree.first_gget ta = Some gl ->
  forall uo bo tbl Env Tgt, GuardFreeRun.clz_means uo ->
  forall B mem glo os L F, world B L F mem (u32 (glo gl)) os ->
  forall os1 i (s s' : cst) o lo n,
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 ->
    pstep1 uo bo i s = Some s' -> wrange i (cstk s) = Some (lo, n) ->
    In o os1 -> olive o = true ->
    u32 (optr o) <= lo -> lo + n <= u32 (optr o) + 4 ->
    1 <= word (cmem s') (u32 (optr o)) ->
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s') (cglo s') os1.
Proof.
  intros wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L F W os1 i s s' o lo n Hc Hp Hw Hin Hlive Hlo Hhi H1.
  destruct (write_facts wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L F W os1 i s s' o lo n Hc Hp Hw Hin
              Hlive) as (HB & Eg & Hout & Hst).
  rewrite Eg.
  apply (CFCount uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 (cmem s') (cglo s) o Hc).
  - reflexivity.
  - intros g _. reflexivity.
  - exact Hin.
  - exact Hlive.
  - intros x _ Hx. apply Hout. lia.
  - intros l bs x Hs Hx. apply Hout. pose proof (Hst l bs Hs). lia.
  - exact H1.
Qed.

(* ══ WHERE AN ADDRESS COMES FROM, IN THE MODULE'S OWN EXECUTION ═══════════ *)

(* The yardstick's fifth rule (GuardProvClosed.v's `module_prov_upto`) is
   said of an execution through the calls that has come to an access
   (GuardProv.v's `exec_r_upto`). The module's own execution that ended in a
   state IS an execution through the calls (GuardPartModExec.v's
   `mfun_exec`), and every state of it is one it has come to
   (`exec_r_is_upto`). So, of a module the kernel accepted that rule's
   statement for, and of a load or a store the statement lists: IN THE
   MODULE'S OWN EXECUTION of the function, where it ended in a state, the
   address operand at that access IS one of the listed sources -- what a
   local held when the function was entered, a constant, or what a call of
   the allocator left before the run came there (with the size it was asked,
   for a source that says one).

   This is the rule's own statement, said of `mfun`. NOT SAID: that the block
   the allocator left is an object of a chain's list at that state, or still
   live there -- what `write_bytes_step` asks before it calls the store a
   step. That is the next theorem, and it is not here. *)
Theorem mfun_access_from : forall wasm alloc K hp Sm asks,
  module_prov wasm alloc K hp Sm asks ->
  forall f n want, In (f, n, want) asks ->
  exists tree, module_tree wasm f = Some tree /\
  forall p k l, In (Z.of_nat p, k, l) want ->
  forall uo bo tbl Env Tgt d fuel path s tr o sf t1 x t2,
    mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) fuel path f s = Some (tr, o) -> outst o sf ->
    tr = t1 ++ (p, x) :: t2 ->
    forall v, nth_error (cstk x) k = Some v ->
    exists Or,
      from (cloc s)
           (alloc_before uo bo (tab (module_trees wasm)) tbl alloc d tree Or t1 x)
           (alloc_before_sz uo bo (tab (module_trees wasm)) tbl alloc d tree Or t1 x) l v.
Proof.
  intros wasm alloc K hp Sm asks Hm f n want Hin.
  pose proof (proj2 (proj2 (module_prov_upto wasm alloc K hp Sm asks Hm))) as Hall.
  destruct (Hall f n want Hin) as [_ [tree [Ht Hw]]].
  exists tree. split; [exact Ht |].
  intros p k l Hl uo bo tbl Env Tgt d fuel path s tr o sf t1 x t2 Em Hsf Etr v Hv.
  destruct (Hw p k l Hl) as (_ & Hfrom).
  destruct (mfun_exec uo bo (tab (module_trees wasm)) tbl Env Tgt (module_trees_nodup wasm) (S d) fuel path f s tr o sf
              Em Hsf) as (Or & He).
  exists Or.
  apply (Hfrom uo bo tbl d Or fuel s t1 x); [| exact Hv].
  eapply exec_r_is_upto; [exact He | exact Etr].
Qed.

Print Assumptions set_not_never.
Print Assumptions gset_step.
Print Assumptions write_step.
Print Assumptions mfun_access_from.
Print Assumptions write_bytes_step.
Print Assumptions write_facts.
Print Assumptions len_step.
Print Assumptions count_word_step.
Print Assumptions calls_gsets_only.
Print Assumptions ex_gsets_only.

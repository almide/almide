(* GuardPartTrailRef.v -- THE WIDER SHAPE, AND CALLS OF THE ROUTINE THAT TAKES
   A REFERENCE ON WHAT THE FUNCTION WAS HANDED: with a condition on the state
   the function is entered in.

   GuardPartTrailWide.v's `own_wide_chain` is of a tree that stores only into
   what it allocated, sets globals other than the frontier's and calls
   functions that only read. A tree that also calls a routine of the heap is
   outside it. Here ONE such routine is let in, the one that takes a reference
   (GuardPartInc.v's `inc_shape`: the count word of a block one more), and of
   what it may be handed ONE kind: WHAT A PARAMETER OF THE FUNCTION HELD WHEN
   THE FUNCTION WAS ENTERED.

   That asks something of the caller, and the theorem says what -- the first
   theorem here with A CONDITION ON THE ENTRY STATE:

     every parameter the function hands to that routine held, when the
     function was entered, THE POINTER OF A LIVE OBJECT OF THE LIST the
     function was entered with.

   The function gives up nothing (the shape has no call that does), so that
   object is an object of the list still when the call is come to, and the
   call is a step of the chain (GuardPartHeapWorld.v's `CFInc`).

   Which operand is "what a parameter held" is NOT read off the tree by a
   tool: it is the fifth rule's own analysis (GuardProv.v's `an1`), run with
   the summaries and the loop bound of the module's accepted statement and a
   list `argw` of what is asked at which call (`targs_ok`); `args_trees_upto`
   is GuardProvClosed.v's `prov_trees_upto` for such a list (that theorem's
   list is of loads and stores: `within_all` asks each entry to be one; a
   call is none, so the list of the calls is checked beside it).

     targs_ok          the analysis goes through with the list `argw` asked.
     args_trees_upto   then, at a state a run has come to at a listed byte,
                       the listed operand is one of the listed sources.
     ref_args          the list to ask, read off what the analysis wrote down
                       at the calls (a proposal: nothing rests on it).
     own_ref           THE SHAPE: `own_wide`, and calls of the functions `ics`
                       with one operand and no result, at a byte where `argw`
                       gives the operand on top sources that are all
                       parameters.
     ownedr            what is carried along the events: GuardPartTrail.v's
                       `owned`, with the objects the function was entered
                       with kept AT THEIR POINTERS (not only at pointers that
                       agree as addresses), and every block the function
                       allocated at another address than each of them.
     ownedr_incs       the same routine handed a pointer UNDER THE FLOOR it
                       tests (static data): `CFIncS`, nothing written.
     own_ref_chain_more  THE THEOREM, with the wider entry condition -- each
                       named parameter held the pointer of a live object of
                       the entry list OR A POINTER UNDER THE FLOOR of every
                       routine of `ics` (a global no body sets, read of the
                       globals the chain started with) -- the count word's
                       premise asked only at a call handed the pointer of a
                       live object of the entry list, and MORE SAID OF THE
                       END: the capacity word of every live object of the
                       entry list is what it was at entry, and what the
                       allocator answered is at another address than every
                       live object of the entry list. (What a caller needs
                       to go on after the call.)
     own_ref_chain     the theorem as first stated: its corollary.

   NOT SAID. Anything of a call of the routine that GIVES A BLOCK UP or of
   the free routine (after one, an object of the entry list may be none: the
   shape has no such call); of a call of the reference routine on a block the
   function allocated, on a constant, or on a value the analysis does not
   know; that a caller MEETS the entry condition (no theorem here composes a
   caller with a callee: the condition is a premise); that the count word is
   below the largest a word holds at each such call (a premise at each call,
   as `CFInc` takes it, like the allocator's premises); that the execution
   ends. Everything GuardPartTrailWide.v does not say. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate GuardModule
  GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec GuardFrameExec
  GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval GuardPartBal GuardPartRepos
  GuardPartBalExec GuardPartBalRuns GuardPartFuel GuardPartModExec GuardPartModPut GuardPartGloModule
  GuardPartInsFrame GuardFreeRun GuardAllocRun GuardPartAllocTree GuardPartModBack GuardPartModMono GuardPartHeap
  GuardPartHeapCount GuardPartHeapAlloc GuardPartHeapSeq GuardPartInc GuardPartHeapWorld GuardPartReadOnly
  GuardPartLeaves GuardPartLeafSteps GuardPartOwnShape GuardPartTrail GuardPartTrailWide.
From AlmideTrust Require GuardPartStrictGrow GuardPartResv.
Import ListNotations.
Open Scope Z_scope.

(* ══ WHAT THE ANALYSIS KNOWS AT A CALL ══════════════════════════════════ *)

Section Args.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable trees : Z -> option (list node).
Variable tbl : list Z.
Variable alloc : Z.
Variable K : nat.

(* The fifth rule's analysis of `f`'s tree goes through with the list `argw`
   asked (byte, which operand from the top, the sources it may be one of). *)
Definition targs_ok (Sm : list entry) (f : Z) (n : nat) (argw : list (Z * nat * list src)) : bool :=
  match trees f with
  | Some t =>
      match seqa (an1 alloc (sm_of Sm) K (note_chk argw)) t (init n) with
      | Some _ => true
      | None => false
      end
  | None => false
  end.

(* Then whenever a run of `f` has COME TO a state `x` standing at a listed
   byte, the listed operand is one of the listed sources (what a parameter
   held when the function was entered, a constant, what a call of the
   allocator left before). The byte may be a call's. *)
Theorem args_trees_upto : forall Sm f n argw,
  tsums_ok trees alloc K Sm = true ->
  targs_ok Sm f n argw = true ->
  exists tree,
    trees f = Some tree
    /\ forall p k l, In (Z.of_nat p, k, l) argw ->
       forall d Or fuel s t1 x,
         exec_r_upto uo bo trees tbl d f Or fuel s t1 p x ->
         forall v, nth_error (cstk x) k = Some v ->
         from (cloc s) (alloc_before uo bo trees tbl alloc d tree Or t1 x)
              (alloc_before_sz uo bo trees tbl alloc d tree Or t1 x) l v.
Proof.
  intros Sm f n argw Hs Hp. unfold targs_ok in Hp.
  destruct (trees f) as [t|] eqn:Et; [| discriminate Hp].
  destruct (seqa (an1 alloc (sm_of Sm) K (note_chk argw)) t (init n)) as [R|] eqn:ER; [| discriminate Hp].
  exists t. split; [reflexivity |].
  intros p k l Hw d Or fuel s t1 x E v Hn.
  destruct (prov_upto uo bo trees tbl alloc (sm_of Sm) K (tsums_ok_sound trees alloc K Sm Hs)
              d f Or fuel s t1 p x E (note_chk argw) (note_chk_stk argw) t n R Et ER)
    as (nd & a & Hp' & Hnn & Hsim).
  apply (noted_chk _ _ _ argw [(p, x)]) with (p := p) (k := k) (x := x);
    [| exact Hw | left; reflexivity | exact Hn].
  intros p' x' [Hx | []]. injection Hx as <- <-.
  exists nd, a. split; [exact Hp' | split; [exact Hnn | exact Hsim]].
Qed.

End Args.

(* ══ THE SHAPE ══════════════════════════════════════════════════════════ *)

(* There is a source, and every source is a parameter. *)
Definition par_all (l : list src) : bool :=
  match l with [] => false | _ :: _ => true end
  && forallb (fun r => match r with SParam _ => true | _ => false end) l.

(* At byte `q` the list gives the operand on top such sources. *)
Definition ref_at (argw : list (Z * nat * list src)) (q : nat) : bool :=
  existsb (fun e => (fst (fst e) =? Z.of_nat q) && Nat.eqb (snd (fst e)) 0 && par_all (snd e)) argw.

(* GuardPartOwnShape.v's `own_wide`, and a call, by index, of a function of
   `ics` with one operand and no result, at a byte where `argw` gives the
   operand such sources (and where no call of the allocator stands). *)
Definition own_ref (al gl : Z) (ro ics : list Z) (ta tf : list node) (want argw : list (Z * nat * list src))
  : bool :=
  negb (lone_grow tf)
  && forallb (fun qi => match snd qi with
                        | QGSet g => negb (g =? gl)
                        | _ => own_store want qi
                        end) (plains tf)
  && forallb (fun c => if snd (fst (fst c)) =? al
                       then Nat.eqb (snd (fst c)) 1 && Nat.eqb (snd c) 1
                       else (0 <=? snd (fst (fst c)))
                            && negb (existsb (fun c' => Nat.eqb (fst (fst (fst c'))) (fst (fst (fst c)))
                                                        && (snd (fst (fst c')) =? al)) (calls tf))
                            && (existsb (Z.eqb (snd (fst (fst c)))) ro
                                || (existsb (Z.eqb (snd (fst (fst c)))) ics && Nat.eqb (snd (fst c)) 1
                                    && Nat.eqb (snd c) 0 && ref_at argw (fst (fst (fst c))))))
             (calls tf)
  && forallb (fun c => negb (Nat.eqb (snd c) 1)) (calls ta)
  && negb (existsb (Z.eqb al) ro).

Lemma par_all_in : forall l, par_all l = true -> forall r, In r l -> exists i, r = SParam i.
Proof.
  intros l H r Hr. unfold par_all in H. apply andb_prop in H. destruct H as [_ H].
  rewrite forallb_forall in H. specialize (H r Hr). destruct r as [| i | c | m]; try discriminate H.
  exists i. reflexivity.
Qed.

Lemma ref_at_in : forall argw q, ref_at argw q = true ->
  exists l, In (Z.of_nat q, 0%nat, l) argw /\ par_all l = true.
Proof.
  intros argw q H. unfold ref_at in H. apply existsb_exists in H. destruct H as ([[p k] l] & Hin & Hc).
  cbn [fst snd] in Hc. apply andb_prop in Hc. destruct Hc as [Hc Hpa]. apply andb_prop in Hc. destruct Hc as [Hp Hk].
  apply Z.eqb_eq in Hp. apply Nat.eqb_eq in Hk. subst p k. exists l. split; [exact Hin | exact Hpa].
Qed.

(* THE LIST TO ASK, read off what the analysis wrote down at the calls
   (`fs`: at a call's byte, operand 0 and what is known of it -- GuardPartOnce.v's
   `note_args` writes that): of each call of a function of `ics`, the operand
   on top with its sources, when there is one and all are parameters. A
   proposal: `targs_ok` checks the list, `own_ref` asks it at each such call. *)
Definition ref_args (ics : list Z) (tf : list node) (fs : list fact) : list (Z * nat * list src) :=
  flat_map (fun c =>
              if existsb (Z.eqb (snd (fst (fst c)))) ics
              then match List.find (fun x : fact => Nat.eqb (fst (fst x)) (fst (fst (fst c)))
                                                  && Nat.eqb (snd (fst x)) 0) fs with
                   | Some (_, _, Some l) => if par_all l then [(Z.of_nat (fst (fst (fst c))), 0%nat, l)] else []
                   | _ => []
                   end
              else []) (calls tf).

(* A tree that stores into what it allocated and hands its parameter to
   function 21; the same handing it the block it allocated (the list gives
   that operand no parameter: outside the shape). *)
Example ex_own_ref :
  let tf := [NPlain 0 (QConst 8); NCall 2 5 1 1; NPlain 4 (QSet 1); NPlain 6 (QGet 1); NPlain 8 (QConst 7);
             NPlain 10 (QStore 54 12)] in
  let ta := [NPlain 0 (QGGet 0); NPlain 2 (QGSet 0)] in
  let w := [(10, 1%nat, [SSized 8])] in
  own_ref 5 0 [] [21] ta (tf ++ [NPlain 14 (QGet 0); NCall 16 21 1 0]) w [(16, 0%nat, [SParam 0])] = true
  /\ own_ref 5 0 [] [21] ta (tf ++ [NPlain 14 (QGet 1); NCall 16 21 1 0]) w [(16, 0%nat, [SSized 8])] = false
  /\ own_ref 5 0 [] [21] ta (tf ++ [NPlain 14 (QGet 0); NCall 16 21 1 0]) w [] = false.
Proof. vm_compute. repeat split. Qed.

(* ══ WHAT IS CARRIED ALONG THE EVENTS ═══════════════════════════════════ *)

Section Ref.

Variable wasm : list Z.
Variable al gl : Z.
Variable ta tf : list node.
Hypothesis Ta : tab (module_trees wasm) al = Some ta.
Hypothesis Hgl : first_gget ta = Some gl.
Hypothesis Hsh : alloc_shape (module_trees wasm) al = true.
Hypothesis NDf : NoDup (poss tf).

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable tbl : list Z.
Variable Env : list nat -> orc.
Variable Tgt : list nat -> nat -> Z.
Hypothesis Hclz : clz_means uo.

Variable B : Z.
Variable mem glo : Z -> Z.
Variable os : list obj.
Variable L0 : blk -> Prop.
Variable F0 : Z -> list Z.
Hypothesis W0 : world B L0 F0 mem (u32 (glo gl)) os.

Variable Or : orc.
Variable osA : list obj.
Variable memA : Z -> Z.

(* GuardPartTrail.v's `owned`, and more: memory and the globals are a state
   of the chain; for every event before that is a call of the allocator by
   `tf`, what the table of answers gives for it is the pointer of a live
   object of the chain's list, of the capacity asked or more, AND AT ANOTHER
   ADDRESS THAN EVERY LIVE OBJECT THE FUNCTION WAS ENTERED WITH; and every
   live object the function was entered with (`osA`) has, AT ITS OWN POINTER,
   a live object of the list still, AND ITS CAPACITY WORD IS WHAT IT WAS IN
   THE MEMORY THE FUNCTION WAS ENTERED WITH (`memA`). *)
Definition ownedr (pre : trace) (a : mg) : Prop :=
  exists os1,
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (fst a) (snd a) os1
    /\ (forall q np y n0 rest, In (q, al, np, 1%nat) (calls tf) -> In (q, y) pre -> cstk y = n0 :: rest ->
          (exists o, In o os1 /\ olive o = true /\ u32 (optr o) = u32 (oval Or (cev y) 0%nat)
                     /\ u32 n0 <= word (fst a) (u32 (optr o) + 8))
          /\ forall o, In o osA -> olive o = true -> u32 (optr o) <> u32 (oval Or (cev y) 0%nat))
    /\ forall o, In o osA -> olive o = true ->
         exists o', In o' os1 /\ olive o' = true /\ optr o' = optr o
                    /\ word (fst a) (u32 (optr o) + 8) = word memA (u32 (optr o) + 8).

(* One event more, at an instruction that is no call. *)
Lemma ownedr_stay : forall pre q y a, In q (ncalls tf) -> ownedr pre a -> ownedr (pre ++ [(q, y)]) a.
Proof.
  intros pre q y a Hq (os1 & Hc & Hall & Hkeep). exists os1. split; [exact Hc |]. split; [| exact Hkeep].
  intros q' np y' n0 rest Hcl Hin Est. apply in_app_or in Hin. destruct Hin as [Hin | [E | []]].
  - exact (Hall q' np y' n0 rest Hcl Hin Est).
  - injection E as <- <-. exfalso. exact (ncalls_apart tf NDf q al np 1%nat Hq Hcl).
Qed.

(* One event more, at a byte where no call of the allocator stands. *)
Lemma ownedr_more : forall pre q y a,
  (forall np, ~ In (q, al, np, 1%nat) (calls tf)) -> ownedr pre a -> ownedr (pre ++ [(q, y)]) a.
Proof.
  intros pre q y a Hno (os1 & Hc & Hall & Hkeep). exists os1. split; [exact Hc |]. split; [| exact Hkeep].
  intros q' np y' n0 rest Hcl Hin Est. apply in_app_or in Hin. destruct Hin as [Hin | [E | []]].
  - exact (Hall q' np y' n0 rest Hcl Hin Est).
  - injection E as <- <-. exfalso. exact (Hno np Hcl).
Qed.

(* A `global.set` of a global other than the frontier's. *)
Lemma ownedr_gset : forall pre f q g y s',
  tab (module_trees wasm) f = Some tf -> In (q, QGSet g) (plains tf) -> g <> gl ->
  pstep1 uo bo (QGSet g) y = Some s' ->
  ownedr pre (mg_of y) -> ownedr pre (mg_of s').
Proof.
  intros pre f q g y s' Tf Hq Hg Hp (os1 & Hc & Hall & Hkeep).
  unfold mg_of in Hc, Hall, Hkeep. cbn [fst snd] in Hc, Hall, Hkeep.
  cbn [pstep1] in Hp. destruct (cstk y) as [|a r]; [discriminate Hp |]. injection Hp as <-.
  exists os1. unfold mg_of. cbn [fst snd cmem cglo].
  split; [| split; [exact Hall | exact Hkeep]].
  apply (CFOff uo bo wasm tbl Env Tgt al gl B mem glo os (cmem y) (cglo y) os1 (cmem y) (upd_loc (cglo y) g a) Hc).
  - unfold upd_loc. destruct (g =? gl) eqn:Eg; [apply Z.eqb_eq in Eg; contradiction | reflexivity].
  - intros g' Hn. unfold upd_loc. destruct (g =? g') eqn:Eg; [| reflexivity].
    apply Z.eqb_eq in Eg. subst g'. exfalso.
    unfold never_sets in Hn. rewrite forallb_forall in Hn.
    specialize (Hn (f, tf) (tab_in (module_trees wasm) f tf Tf)). cbn [snd] in Hn.
    unfold no_gset in Hn. rewrite forallb_forall in Hn. specialize (Hn (q, QGSet g) Hq).
    cbn [snd gsets] in Hn. rewrite Z.eqb_refl in Hn. discriminate Hn.
  - intros x _. reflexivity.
  - intros l bs x _ _. reflexivity.
Qed.

(* A CALL OF THE ALLOCATOR: `CFAlloc`; what it answers is a live object of
   the list after, and at another address than every object of the entry
   list (its block is off every block that was live). *)
Lemma ownedr_alloc : forall pre q y n rest sf r rest' path,
  ownedr pre (mg_of y) -> cstk y = n :: rest ->
  ends uo bo wasm tbl Env Tgt al (floc 1 [n]) (cmem y) (cglo y) sf (cev y :: path) 0%nat ->
  cstk sf = r :: rest' -> al_ok uo Env gl path (cev y) (cmem y) (cglo y) n ->
  oval Or (cev y) 0%nat = r ->
  ownedr (pre ++ [(q, y)]) (cmem sf, cglo sf).
Proof.
  intros pre q y n rest sf r rest' path (os1 & Hc & Hall & Hkeep) Ey He Esf Hal Er.
  unfold mg_of in Hc, Hall, Hkeep. cbn [fst snd] in Hc, Hall, Hkeep.
  destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hc L0 F0 W0)
    as (L1 & F1 & Inv & _ & _ & Hos).
  destruct (alloc_left wasm al gl ta Ta Hgl Hsh uo bo tbl Env Tgt Hclz B L1 F1 (cmem y) (cglo y) path (cev y) n sf r
              rest' Inv He Esf Hal)
    as (c & Hc13 & Hn & Hoff & H100 & Hcap & Hfr).
  pose proof Inv as (HB0 & _ & _ & Hib & _).
  pose proof (bsz_range c Hc13) as Rc.
  exists (OBytes r (bytes_at (cmem sf) r (Z.to_nat (u32 n))) :: os1). cbn [fst snd].
  split; [eapply CFAlloc; [exact Hc | exact Hsh | exact He | exact Esf | exact Hal] |].
  split.
  2:{ intros o0 Ho0 Hv0. destruct (Hkeep o0 Ho0 Hv0) as (o' & Ho' & Hv' & Hp' & Hcw).
      exists o'. split; [right; exact Ho' |]. split; [exact Hv' |]. split; [exact Hp' |].
      destruct (obj_blk B L1 (cmem y) o' (Hos o' Ho') Hv') as (co & Lo).
      destruct (Hib _ (or_introl Lo)) as (Hco & Bo & _). cbn [fst snd] in Hco, Bo.
      pose proof (Hoff _ Lo) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob.
      pose proof (bsz_range co Hco) as Rco.
      rewrite <- Hcw. rewrite Hp' in Bo, Ob. apply word_ext. intros x Hx. apply Hfr; lia. }
  intros q' np y' n0 rest0 Hcl Hin Est. apply in_app_or in Hin. destruct Hin as [Hin | [E | []]].
  - destruct (Hall q' np y' n0 rest0 Hcl Hin Est) as ((o & Ho & Hv & Hp & Hw) & Hap).
    split; [| exact Hap].
    exists o. split; [right; exact Ho |]. split; [exact Hv |]. split; [exact Hp |].
    destruct (obj_blk B L1 (cmem y) o (Hos o Ho) Hv) as (co & Lo).
    destruct (Hib _ (or_introl Lo)) as (Hco & Bo & _). cbn [fst snd] in Hco, Bo.
    pose proof (Hoff _ Lo) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob.
    pose proof (bsz_range co Hco) as Rco.
    rewrite (word_ext (cmem sf) (cmem y) (u32 (optr o) + 8)); [exact Hw |].
    intros x Hx. apply Hfr; lia.
  - injection E as _ <-. rewrite Ey in Est. injection Est as <- _.
    split.
    + exists (OBytes r (bytes_at (cmem sf) r (Z.to_nat (u32 n)))). split; [left; reflexivity |].
      split; [reflexivity |]. cbn [optr]. split; [rewrite Er; reflexivity |].
      rewrite Hcap. lia.
    + intros o0 Ho0 Hv0 Heq. destruct (Hkeep o0 Ho0 Hv0) as (o' & Ho' & Hv' & Hp' & _).
      destruct (obj_blk B L1 (cmem y) o' (Hos o' Ho') Hv') as (co & Lo).
      destruct (Hib _ (or_introl Lo)) as (Hco & _). cbn [fst snd] in Hco.
      pose proof (Hoff _ Lo) as Ob. unfold off, bend in Ob. cbn [fst snd] in Ob.
      pose proof (bsz_range co Hco) as Rco.
      rewrite Hp' in Ob. rewrite Er in Heq. lia.
Qed.

(* A STORE WITHIN THE BYTES ASKED OF AN EARLIER CALL of the allocator, past
   the header of what it answered: GuardPartLeafSteps.v's `write_step`. The
   object written in is none of the entry list's (another address). *)
Lemma ownedr_store : forall pre q y s' op ofs w v a rest n0 q0 np0 y0 rest0,
  ownedr pre (mg_of y) -> In q (ncalls tf) ->
  pstep1 uo bo (QStore op ofs) y = Some s' -> width op = Some w -> cstk y = v :: a :: rest ->
  12 <= ofs -> 0 <= n0 < 2147483648 -> ofs + w <= 12 + n0 ->
  In (q0, al, np0, 1%nat) (calls tf) -> In (q0, y0) pre -> cstk y0 = n0 :: rest0 -> a = oval Or (cev y0) 0%nat ->
  ownedr (pre ++ [(q, y)]) (mg_of s').
Proof.
  intros pre q y s' op ofs w v a rest n0 q0 np0 y0 rest0 (os1 & Hc & Hall & Hkeep) Hq Hp Ew Ey H12 Hn0 Hfit Hcl0 Hin0 Ey0
         Ea.
  unfold mg_of in Hc, Hall, Hkeep. cbn [fst snd] in Hc, Hall, Hkeep.
  destruct (Hall q0 np0 y0 n0 rest0 Hcl0 Hin0 Ey0) as ((o & Ho & Hv & Hpo & Hwo) & Hap0).
  assert (Un : u32 n0 = n0) by (apply u32_id; unfold M32; lia).
  assert (Epo : u32 a = u32 (optr o)) by (rewrite Ea; symmetry; exact Hpo).
  assert (Hw : wrange (QStore op ofs) (cstk y) = Some (u32 a + ofs, w)).
  { cbn [wrange]. rewrite Ey, Ew. reflexivity. }
  pose proof (write_step wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L0 F0 W0 os1 (QStore op ofs) y s' o
                (u32 a + ofs) w Hc Hp Hw Ho Hv) as Kstep.
  assert (K1 : u32 (optr o) + 12 <= u32 a + ofs) by lia.
  assert (K2 : u32 a + ofs + w <= u32 (optr o) + 12 + word (cmem y) (u32 (optr o) + 8)) by lia.
  specialize (Kstep K1 K2).
  destruct (write_facts wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L0 F0 W0 os1 (QStore op ofs) y s' o
              (u32 a + ofs) w Hc Hp Hw Ho Hv) as (_ & _ & Hout & _).
  destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hc L0 F0 W0)
    as (L1 & F1 & Inv & _ & _ & Hos).
  (* the capacity word of every live object of the list is as it was *)
  assert (HsameAll : forall o1, In o1 os1 -> olive o1 = true ->
            word (cmem s') (u32 (optr o1) + 8) = word (cmem y) (u32 (optr o1) + 8)).
  { intros o1 Ho1 Hv1. apply word_ext. intros x Hx. apply Hout.
    destruct (obj_blk B L1 (cmem y) o (Hos o Ho) Hv) as (co & Lo).
    destruct (obj_blk B L1 (cmem y) o1 (Hos o1 Ho1) Hv1) as (c1 & L1o).
    pose proof Inv as (_ & _ & _ & Hib & Hdis & _ & _ & Hcapw).
    destruct (Hib _ (or_introl Lo)) as (Hco & _). destruct (Hib _ (or_introl L1o)) as (Hc1 & _).
    cbn [fst snd] in Hco, Hc1.
    pose proof (bsz_range co Hco) as Rco. pose proof (bsz_range c1 Hc1) as Rc1.
    pose proof (Hcapw _ Lo) as Ecap. cbn [fst snd] in Ecap.
    destruct (Hdis _ _ (or_introl Lo) (or_introl L1o)) as [Eb | Ob].
    - injection Eb as E1 E2. lia.
    - unfold off, bend in Ob. cbn [fst snd] in Ob. lia. }
  exists (OBlk (optr o) :: others (optr o) os1). unfold mg_of. cbn [fst snd].
  split; [exact Kstep |].
  split.
  2:{ intros o0 Ho0 Hv0. destruct (Hkeep o0 Ho0 Hv0) as (o' & Ho' & Hv' & Hp' & Hcw).
      exists o'. split; [| split; [exact Hv' | split; [exact Hp' |]]].
      - right. unfold others. apply filter_In. split; [exact Ho' |]. apply negb_true_iff. apply Z.eqb_neq.
        rewrite Hp', Hpo. exact (Hap0 o0 Ho0 Hv0).
      - rewrite <- Hcw, <- Hp'. exact (HsameAll o' Ho' Hv'). }
  intros q' np y' n1 rest1 Hcl Hin Est. apply in_app_or in Hin. destruct Hin as [Hin | [E | []]].
  2:{ injection E as <- _. exfalso. exact (ncalls_apart tf NDf q al np 1%nat Hq Hcl). }
  destruct (Hall q' np y' n1 rest1 Hcl Hin Est) as ((o1 & Ho1 & Hv1 & Hp1 & Hw1) & Hap1).
  split; [| exact Hap1].
  pose proof (HsameAll o1 Ho1 Hv1) as Hsame.
  destruct (Z.eq_dec (u32 (optr o1)) (u32 (optr o))) as [Eq | Ne].
  - exists (OBlk (optr o)). split; [left; reflexivity |]. split; [reflexivity |]. cbn [optr].
    split; [rewrite <- Eq; exact Hp1 |]. rewrite <- Eq, Hsame. exact Hw1.
  - exists o1. split.
    + right. unfold others. apply filter_In. split; [exact Ho1 |]. apply negb_true_iff. apply Z.eqb_neq. exact Ne.
    + split; [exact Hv1 |]. split; [exact Hp1 |]. rewrite Hsame. exact Hw1.
Qed.

(* A CALL OF THE ROUTINE THAT TAKES A REFERENCE, ON THE POINTER OF A LIVE
   OBJECT OF THE ENTRY LIST: `CFInc`, the list as it was. The word written is
   the count word of that object's block; the capacity word of every block
   the function allocated is as it was. *)
Lemma ownedr_inc : forall pre q y v rest sf ic path o0,
  ownedr pre (mg_of y) -> cstk y = v :: rest ->
  (forall np, ~ In (q, al, np, 1%nat) (calls tf)) ->
  inc_shape (module_trees wasm) ic = true ->
  ends uo bo wasm tbl Env Tgt ic (floc 1 [v]) (cmem y) (cglo y) sf (cev y :: path) 0%nat ->
  In o0 osA -> olive o0 = true -> optr o0 = v ->
  word (cmem y) (u32 v) < 4294967295 ->
  ownedr (pre ++ [(q, y)]) (cmem sf, cglo sf).
Proof.
  intros pre q y v rest sf ic path o0 (os1 & Hc & Hall & Hkeep) Ey Hno Hic He Ho0 Hv0 Ep Hmax.
  unfold mg_of in Hc, Hall, Hkeep. cbn [fst snd] in Hc, Hall, Hkeep.
  destruct (Hkeep o0 Ho0 Hv0) as (o' & Ho' & Hv' & Hp' & _).
  assert (Epv : optr o' = v) by (rewrite Hp'; exact Ep).
  destruct (module_calls_world wasm al ta gl Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os _ _ _ Hc L0 F0 W0)
    as (L1 & F1 & Inv & Hcn & _ & Hos).
  destruct (obj_blk B L1 (cmem y) o' (Hos o' Ho') Hv') as (co & Lo).
  assert (E0 : floc 1 [v] 0 = v) by reflexivity.
  destruct (module_inc_heap wasm ic Hic) as (gi & _ & Inc).
  assert (Lv : L1 (u32 (floc 1 [v] 0), co)) by (rewrite E0, <- Epv; exact Lo).
  assert (Mv : word (cmem y) (u32 (floc 1 [v] 0)) < 4294967295) by (rewrite E0; exact Hmax).
  destruct (Inc uo bo tbl Env Tgt B L1 F1 co (u32 (cglo y gl)) (cev y :: path) (floc 1 [v]) (cmem y) (cglo y) 0%nat
              Inv Hcn Lv Mv)
    as (d & tr & o & s2 & Fu & HF & Hend & _ & _ & _ & Hfr & _).
  pose proof (ends_same uo bo wasm tbl Env Tgt ic (floc 1 [v]) (cmem y) (cglo y) sf (cev y :: path) 0%nat d Fu tr o s2
                He HF Hend) as E.
  subst s2.
  (* the capacity word of every live object of the list is as it was *)
  assert (HsameAll : forall o1, In o1 os1 -> olive o1 = true ->
            word (cmem sf) (u32 (optr o1) + 8) = word (cmem y) (u32 (optr o1) + 8)).
  { intros o1 Ho1 Hv1.
    destruct (obj_blk B L1 (cmem y) o1 (Hos o1 Ho1) Hv1) as (c1 & L1o).
    pose proof Inv as (_ & _ & _ & Hib & Hdis & _).
    destruct (Hib _ (or_introl Lo)) as (Hco & _). destruct (Hib _ (or_introl L1o)) as (Hc1 & _).
    cbn [fst snd] in Hco, Hc1.
    pose proof (bsz_range co Hco) as Rco. pose proof (bsz_range c1 Hc1) as Rc1.
    apply word_ext. intros x Hx. apply Hfr. rewrite E0.
    destruct (Hdis _ _ (or_introl Lo) (or_introl L1o)) as [Eb | Ob].
    - injection Eb as E1 E2. rewrite Epv in E1. lia.
    - unfold off, bend in Ob. cbn [fst snd] in Ob. rewrite Epv in Ob. lia. }
  exists os1. cbn [fst snd].
  split.
  { apply (CFInc uo bo wasm tbl Env Tgt al gl B mem glo os (cmem y) (cglo y) os1 ic (cev y :: path) (floc 1 [v]) 0%nat
             sf o' Hc Hic Ho' Hv').
    - rewrite E0. symmetry. exact Epv.
    - rewrite Epv. exact Hmax.
    - exact He. }
  split.
  2:{ intros o2 Ho2 Hv2. destruct (Hkeep o2 Ho2 Hv2) as (o3 & Ho3 & Hv3 & Hp3 & Hcw).
      exists o3. split; [exact Ho3 |]. split; [exact Hv3 |]. split; [exact Hp3 |].
      rewrite <- Hcw, <- Hp3. exact (HsameAll o3 Ho3 Hv3). }
  intros q' np y' n0 rest0 Hcl Hin Est. apply in_app_or in Hin. destruct Hin as [Hin | [E | []]].
  2:{ injection E as <- _. exfalso. exact (Hno np Hcl). }
  destruct (Hall q' np y' n0 rest0 Hcl Hin Est) as ((o1 & Ho1 & Hv1 & Hp1 & Hw1) & Hap1).
  split; [| exact Hap1].
  exists o1. split; [exact Ho1 |]. split; [exact Hv1 |]. split; [exact Hp1 |].
  rewrite (HsameAll o1 Ho1 Hv1). exact Hw1.
Qed.

(* THE SAME ROUTINE ON A POINTER UNDER THE FLOOR IT TESTS (static data):
   `CFIncS` -- nothing is written. The floor is read of the globals the chain
   started with (`glo`), in a global no body of the module sets. *)
Lemma ownedr_incs : forall pre q y v rest sf ic gi path,
  ownedr pre (mg_of y) -> cstk y = v :: rest ->
  (forall np, ~ In (q, al, np, 1%nat) (calls tf)) ->
  inc_shape (module_trees wasm) ic = true ->
  GuardPartStrictGrow.floor_of wasm ic gi -> never_sets (module_trees wasm) gi = true -> GuardPartResv.rv_below glo gi v = true ->
  ends uo bo wasm tbl Env Tgt ic (floc 1 [v]) (cmem y) (cglo y) sf (cev y :: path) 0%nat ->
  ownedr (pre ++ [(q, y)]) (cmem sf, cglo sf).
Proof.
  intros pre q y v rest sf ic gi path (os1 & Hc & Hall & Hkeep) Ey Hno Hic Hfl Hns Hbel He.
  unfold mg_of in Hc, Hall, Hkeep. cbn [fst snd] in Hc, Hall, Hkeep.
  assert (E0 : floc 1 [v] 0 = v) by reflexivity.
  destruct (module_inc_runs wasm ic Hic) as (gi' & Hfl' & Runs).
  pose proof (GuardPartStrictGrow.floor_one wasm ic gi gi' Hfl Hfl') as Egf. subst gi'.
  destruct (Runs uo bo tbl Env Tgt (cev y :: path) (floc 1 [v]) (cmem y) (cglo y) 0%nat)
    as (d & tr & o & s2 & Fu & HF & Hend & _ & Em).
  pose proof (ends_same uo bo wasm tbl Env Tgt ic (floc 1 [v]) (cmem y) (cglo y) sf (cev y :: path) 0%nat d Fu tr o s2
                He HF Hend) as E.
  subst s2.
  pose proof (calls_keep_global uo bo wasm tbl Env Tgt al gl B gi Hns mem glo os (cmem y) (cglo y) os1 Hc) as Egl.
  assert (Emem : cmem sf = cmem y).
  { rewrite Em, E0. unfold inc_end. rewrite (proj1 (floor_same glo (cglo y) gi Egl) v), Hbel. reflexivity. }
  exists os1. cbn [fst snd].
  split.
  { apply (calls_inc_static uo bo wasm tbl Env Tgt al gl B mem glo os (cmem y) (cglo y) os1 ic gi (cev y :: path)
             (floc 1 [v]) 0%nat sf Hc Hic Hfl Hns); [rewrite E0; exact Hbel | exact He]. }
  rewrite Emem.
  split; [| exact Hkeep].
  intros q' np y' n0 rest0 Hcl Hin Est. apply in_app_or in Hin. destruct Hin as [Hin | [E | []]].
  - exact (Hall q' np y' n0 rest0 Hcl Hin Est).
  - injection E as <- _. exfalso. exact (Hno np Hcl).
Qed.

End Ref.

(* ══ THE THEOREM ════════════════════════════════════════════════════════ *)

(* A function `f` of a module the kernel accepted the fifth rule's statement
   for (`module_prov`, `(f, n, want)` one of its entries), whose tree is
   `own_ref` with `gl` the frontier's global, the functions that only read to
   a depth of `k` calls, functions `ics` that each have the body of the
   routine that takes a reference, and a list `argw` the fifth rule's
   analysis goes through with (`targs_ok`, with that statement's summaries
   and loop bound).

   THE MODULE'S OWN EXECUTION OF `f`, entered at a state of the chain and
   ended in a state, under the allocator's premises at each of its calls,
   under THE ENTRY CONDITION -- every parameter `argw` names held, at entry,
   the pointer of a live object of the list the function was entered with, OR
   a value under the floor of every routine of `ics` (a static object: each
   floor a global no body of the module sets, the routine writes nothing
   there) -- and with the count word below the largest at each call of a
   function of `ics` THAT IS HANDED THE POINTER OF A LIVE OBJECT of that list,
   ENDS AT A STATE OF THE CHAIN; every live object of the list it was entered
   with has, at its own pointer, a live object of the list it ends with, ITS
   CAPACITY WORD (at +8) AS IT WAS AT ENTRY; and what the allocator answered
   at each call of it by this tree is the pointer of a live object of the
   list at the end, whose capacity word is the size asked or more, AND IS THE
   POINTER OF NO LIVE OBJECT OF THE LIST THE FUNCTION WAS ENTERED WITH.
   (`own_ref_chain`, the statement before these were added, is its
   corollary.) *)
Theorem own_ref_chain_more : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall f n want, In (f, n, want) asks ->
  forall ta gl tf k ics argw,
    tab (module_trees wasm) al = Some ta -> first_gget ta = Some gl ->
    alloc_shape (module_trees wasm) al = true ->
    tab (module_trees wasm) f = Some tf ->
    forallb (inc_shape (module_trees wasm)) ics = true ->
    targs_ok (tab (module_trees wasm)) al K Sm f n argw = true ->
    own_ref al gl (reads_upto (module_trees wasm) k) ics ta tf want argw = true ->
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B mem glo os L F, world B L F mem (u32 (glo gl)) os ->
  forall d fuel path s tr o sf os1,
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 ->
    mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) fuel path f s = Some (tr, o) -> outst o sf ->
    (forall q np y n0 rest, In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n0 :: rest ->
       al_ok uo Env gl path (cev y) (cmem y) (cglo y) n0) ->
    (forall q l i, In (q, 0%nat, l) argw -> In (SParam i) l ->
       (exists o0, In o0 os1 /\ olive o0 = true /\ optr o0 = cloc s (Z.of_nat i))
       \/ (forall x, In x ics ->
              exists gi, GuardPartStrictGrow.floor_of wasm x gi /\ never_sets (module_trees wasm) gi = true
                         /\ GuardPartResv.rv_below glo gi (cloc s (Z.of_nat i)) = true)) ->
    (forall q x y v rest, In (q, x, 1%nat, 0%nat) (calls tf) -> In x ics -> In (q, y) tr -> cstk y = v :: rest ->
       (exists o0, In o0 os1 /\ olive o0 = true /\ optr o0 = v) ->
       word (cmem y) (u32 v) < 4294967295) ->
    exists os2, calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem sf) (cglo sf) os2
      /\ (forall o0, In o0 os1 -> olive o0 = true ->
            exists o', In o' os2 /\ olive o' = true /\ optr o' = optr o0
                       /\ word (cmem sf) (u32 (optr o0) + 8) = word (cmem s) (u32 (optr o0) + 8))
      /\ forall q np y n0 rest tr' o' sf' r rest',
           In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n0 :: rest ->
           mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) al (GuardPartModExec.frame 1 y)
             = Some (tr', o') ->
           end_state o' = Some sf' -> cstk sf' = r :: rest' ->
           (exists o1, In o1 os2 /\ olive o1 = true /\ u32 (optr o1) = u32 r
                       /\ u32 n0 <= word (cmem sf) (u32 (optr o1) + 8))
           /\ forall o0, In o0 os1 -> olive o0 = true -> u32 (optr o0) <> u32 r.
Proof.
  intros wasm al K hp Sm asks Hm f n want Hin ta gl tf k ics argw Ta Hgl Hsh Tf Hics Hargs Hown uo bo tbl Env Tgt Hclz
         B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom Hentry Hcount.
  (* the shape *)
  unfold own_ref in Hown.
  apply andb_prop in Hown. destruct Hown as [Hown Hnal].
  apply andb_prop in Hown. destruct Hown as [Hown Hta].
  apply andb_prop in Hown. destruct Hown as [Hown Hcalls].
  apply andb_prop in Hown. destruct Hown as [Hgrow Hplains].
  apply negb_true_iff in Hgrow. rewrite lone_grow_is in Hgrow.
  rewrite forallb_forall in Hplains. rewrite forallb_forall in Hcalls. rewrite forallb_forall in Hta.
  rewrite forallb_forall in Hics.
  assert (Hnal' : ~ In al (reads_upto (module_trees wasm) k)).
  { intros Hi. apply negb_true_iff in Hnal. apply not_true_iff_false in Hnal. apply Hnal.
    apply existsb_exists. exists al. split; [exact Hi | apply Z.eqb_refl]. }
  (* the fifth rule's statement, of this function; and the list of the calls *)
  pose proof (proj2 (proj2 (module_prov_upto wasm al K hp Sm asks Hm))) as Hall.
  destruct (Hall f n want Hin) as [_ [tree [Ht Hw]]].
  pose proof (module_trees_sound wasm f tf (tab_in (module_trees wasm) f tf Tf)) as Ht'.
  rewrite Ht in Ht'. injection Ht' as Etree. subst tree.
  assert (Hs : tsums_ok (tab (module_trees wasm)) al K Sm = true).
  { destruct Hm as (_ & _ & Hok). unfold all_ok in Hok. cbv zeta in Hok. apply andb_prop in Hok. exact (proj1 Hok). }
  destruct (args_trees_upto uo bo (tab (module_trees wasm)) tbl al K Sm f n argw Hs Hargs) as (tree & Ht2 & Hwa).
  rewrite Tf in Ht2. injection Ht2 as Etree. subst tree.
  pose proof (module_trees_nodup wasm f tf Tf) as NDf.
  destruct (alloc_shape_at wasm al Hsh) as (H0al & _).
  (* every call of the tree: of the allocator; of a function that only reads; or of a function of `ics`, one operand
     and no result, at a byte where the list gives the operand parameters *)
  assert (Hkind : forall q x np nr, In (q, x, np, nr) (calls tf) ->
            (x = al /\ np = 1%nat /\ nr = 1%nat)
            \/ (x <> al /\ 0 <= x /\ (forall np', ~ In (q, al, np', 1%nat) (calls tf))
                /\ (In x (reads_upto (module_trees wasm) k)
                    \/ (In x ics /\ np = 1%nat /\ nr = 0%nat /\ ref_at argw q = true)))).
  { intros q x np nr Hq. pose proof (Hcalls _ Hq) as Hk. cbn [fst snd] in Hk.
    destruct (x =? al) eqn:Ex.
    - apply Z.eqb_eq in Ex. apply andb_prop in Hk. destruct Hk as [Enp Enr].
      apply Nat.eqb_eq in Enp. apply Nat.eqb_eq in Enr. left. split; [exact Ex |]. split; [exact Enp | exact Enr].
    - apply Z.eqb_neq in Ex. apply andb_prop in Hk. destruct Hk as [Hk Hkk].
      apply andb_prop in Hk. destruct Hk as [H0 Hap]. apply Z.leb_le in H0.
      right. split; [exact Ex |]. split; [exact H0 |]. split.
      + intros np' Hq'. apply negb_true_iff in Hap. apply not_true_iff_false in Hap. apply Hap.
        apply existsb_exists. exists (q, al, np', 1%nat). split; [exact Hq' |]. cbn [fst snd].
        rewrite Nat.eqb_refl, Z.eqb_refl. reflexivity.
      + apply orb_prop in Hkk. destruct Hkk as [Hro | Hrf].
        * left. apply existsb_exists in Hro. destruct Hro as (z & Hz & Ez). apply Z.eqb_eq in Ez. subst z. exact Hz.
        * right. apply andb_prop in Hrf. destruct Hrf as [Hrf Hra]. apply andb_prop in Hrf. destruct Hrf as [Hrf Enr].
          apply andb_prop in Hrf. destruct Hrf as [Hi Enp].
          apply existsb_exists in Hi. destruct Hi as (z & Hz & Ez). apply Z.eqb_eq in Ez. subst z.
          apply Nat.eqb_eq in Enp. apply Nat.eqb_eq in Enr.
          split; [exact Hz |]. split; [exact Enp |]. split; [exact Enr | exact Hra]. }
  (* the table of answers under which the reference run is this execution *)
  cbn [mfun] in Em. rewrite Tf in Em. injection Em as Em.
  match type of Em with mrun _ _ _ ?h _ _ _ = _ => set (Hd := h) in * end.
  destruct (sim uo bo (Env path) Hd fuel tf s tr o sf NDf Em Hsf (Env path)) as (Or & _ & Lr & C).
  pose proof (Lr Or (fun j _ => agree_refl Or j)) as Rr.
  (* every call of the tree is answered by the callee's own execution *)
  assert (Hcall : forall q x np nr y, In (q, x, np, nr) (calls tf) -> In (q, y) tr ->
            0 <= x /\ (np <= length (cstk y))%nat
            /\ exists tr' o' sf',
                 mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) x
                      (GuardPartModExec.frame np y) = Some (tr', o')
                 /\ end_state o' = Some sf' /\ (nr <= length (cstk sf'))%nat
                 /\ omem Or (cev y) = cmem sf' /\ oglo Or (cev y) = cglo sf'
                 /\ oval Or (cev y) = (fun j => nth j (cstk sf') 0)).
  { intros q x np nr y Hq Hy.
    assert (Hx : 0 <= x /\ exists tx, tab (module_trees wasm) x = Some tx).
    { destruct (Hkind q x np nr Hq) as [(Ex & _ & _) | (_ & H0 & _ & [Hro | (Hi & _)])].
      - subst x. split; [exact H0al |]. exists ta. exact Ta.
      - split; [exact H0 |]. exact (reads_tree (module_trees wasm) k x Hro).
      - split; [exact H0 |]. pose proof (Hics x Hi) as Hsx. unfold inc_shape in Hsx.
        destruct (tab (module_trees wasm) x) as [tx|]; [| discriminate Hsx]. exists tx. reflexivity. }
    destruct Hx as (H0x & tx & Tx).
    destruct (C q x np nr y Hy Hq) as (Hnp & a & Ha & (B1 & B2 & B3) & _).
    split; [exact H0x |]. split; [exact Hnp |].
    unfold Hd in Ha. cbv beta iota in Ha.
    assert (E0 : (0 <=? x) = true) by (apply Z.leb_le; exact H0x).
    rewrite E0, Tx in Ha. unfold hand in Ha.
    destruct (mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) x (GuardPartModExec.frame np y))
      as [[tr' o']|] eqn:Ef; [| discriminate Ha].
    destruct (end_state o') as [sf'|] eqn:Ee; [| discriminate Ha].
    destruct (nr <=? length (cstk sf'))%nat eqn:E1; [| discriminate Ha]. injection Ha as <-.
    exists tr', o', sf'. split; [reflexivity |]. split; [exact Ee |]. split; [apply Nat.leb_le; exact E1 |].
    unfold take_ans in B1, B2, B3. cbn [fst snd] in B1, B2, B3.
    split; [exact B1 |]. split; [exact B2 | exact B3]. }
  (* so the run is one the fifth rule's statement speaks of, up to each of its states *)
  assert (Hupto : forall t1 p x t2, tr = t1 ++ (p, x) :: t2 ->
            exec_r_upto uo bo (tab (module_trees wasm)) tbl d f Or fuel s t1 p x).
  { intros t1 p x t2 Etr. unfold exec_r_upto. exists tf, tr, o, t2.
    split; [exact Tf |]. split; [exact Rr |]. split; [exact Etr |].
    intros q c np nr y Hq Hy _.
    assert (Hy' : In (q, y) tr) by (rewrite Etr; apply in_or_app; left; exact Hy).
    destruct (Hcall q c np nr y Hq Hy') as (H0c & Hnp & tr' & o' & sf' & Ef & Ee & Hlen & B1 & B2 & B3).
    split; [exact Hnp |]. left. split; [exact H0c |].
    destruct (mfun_exec uo bo (tab (module_trees wasm)) tbl Env Tgt (module_trees_nodup wasm) d fuel (cev y :: path) c
                (GuardPartModExec.frame np y) tr' o' sf' Ef (end_outst _ _ Ee)) as (O' & He').
    exists O', fuel, (GuardPartModExec.frame np y), tr', o', sf'.
    split; [exact He' |]. split; [| split; [exact (end_outst _ _ Ee) |]].
    - unfold entered, GuardPartModExec.frame. cbn [cmem cglo cloc]. split; [reflexivity |]. split; [reflexivity |].
      intros i Hi. unfold floc.
      replace ((0 <=? Z.of_nat i) && (Z.of_nat i <? Z.of_nat np)) with true
        by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
      rewrite Nat2Z.id. reflexivity.
    - unfold handed_back. split; [exact B1 |]. split; [exact B2 |].
      intros Enr. subst nr. rewrite B3. destruct (cstk sf') as [|v0 rest0]; [cbn [length] in Hlen; lia |].
      exists rest0. reflexivity. }
  assert (Hprov : forall p j l t1 x t2 v, In (Z.of_nat p, j, l) want -> tr = t1 ++ (p, x) :: t2 ->
            nth_error (cstk x) j = Some v ->
            from (cloc s) (alloc_before uo bo (tab (module_trees wasm)) tbl al d tf Or t1 x)
                 (alloc_before_sz uo bo (tab (module_trees wasm)) tbl al d tf Or t1 x) l v).
  { intros p j l t1 x t2 v Hl Etr Hv. destruct (Hw p j l Hl) as (_ & Hfrom).
    exact (Hfrom uo bo tbl d Or fuel s t1 x (Hupto t1 p x t2 Etr) v Hv). }
  (* along the events *)
  set (J := ownedr wasm al gl tf uo bo tbl Env Tgt B mem glo os Or os1 (cmem s)).
  assert (J0 : J [] (mg_of s)).
  { exists os1. unfold mg_of. cbn [fst snd]. split; [exact Hc |]. split; [intros q np y n0 rest _ [] |].
    intros o0 Ho0 Hv0. exists o0. split; [exact Ho0 |]. split; [exact Hv0 |]. split; reflexivity. }
  assert (Hst : steps_ok uo bo Or J [] (ncalls tf) (plains tf) (calls tf) tr).
  { split; [| split].
    - (* an instruction that is no call and writes nothing *)
      intros t1 q y t2 Et Hq Hj. cbn [app] in Hj |- *.
      exact (ownedr_stay wasm al gl tf NDf uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) t1 q y _ Hq Hj).
    - (* a writing instruction *)
      intros t1 q i y t2 s' Et Hqi Hwq Hp Hj. cbn [app] in Hj |- *.
      pose proof (Hplains _ Hqi) as Hpi. cbn [snd] in Hpi.
      assert (Hi : (exists g, i = QGSet g) \/ own_store want (q, i) = true).
      { destruct i; try (right; exact Hpi). left. eexists. reflexivity. }
      destruct Hi as [(g & Ei) | Hos].
      + (* a `global.set` of a global other than the frontier's *)
        subst i. cbv beta iota in Hpi. apply negb_true_iff in Hpi. apply Z.eqb_neq in Hpi.
        exact (ownedr_gset wasm al gl tf uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) (t1 ++ [(q, y)]) f q g y s' Tf Hqi Hpi Hp
                 (ownedr_stay wasm al gl tf NDf uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) t1 q y _
                    (plains_ncalls tf q _ Hqi) Hj)).
      + (* a store into what the allocator answered before *)
        destruct (own_store_writes want q i Hos Hwq) as (op & ofs & w & l & Ei & Ew & H12 & Hl & Hsz).
        subst i.
        assert (Ey : exists v a rest, cstk y = v :: a :: rest).
        { cbn [pstep1] in Hp. destruct (cstk y) as [|v st]; cbv beta iota in Hp; try discriminate Hp.
          destruct st as [|a rest]; cbv beta iota in Hp; try discriminate Hp. exists v, a, rest. reflexivity. }
        destruct Ey as (v & a & rest & Ey).
        assert (Hv : nth_error (cstk y) 1 = Some a) by (rewrite Ey; reflexivity).
        destruct (Hprov q 1%nat l t1 y t2 a Hl Et Hv) as (r & Hr & Hsrc).
        destruct (Hsz r Hr) as (n0 & Er & Hn0 & Hfit). subst r. cbn [is_src] in Hsrc.
        destruct Hsrc as [Hsrc | Hsrc].
        * destruct Hsrc as (q0 & np0 & y0 & rest0 & Hq0 & Hy0 & _ & Ea & Ey0).
          exact (ownedr_store wasm al gl ta tf Ta Hgl NDf uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 (cmem s) t1 q y s' op ofs
                   w v a rest n0 q0 np0 y0 rest0 Hj (plains_ncalls tf q _ Hqi) Hp Ew Ey H12 Hn0 Hfit Hq0 Hy0 Ey0 Ea).
        * (* nothing a call inside a callee's run left *)
          exfalso.
          destruct Hsrc as (q0 & c & np0 & y0 & O' & fuel' & s'' & tr' & o' & sf0 & Hq0 & _ & _ & _ & _ & _ & _ & Hai).
          destruct (Hkind q0 c np0 1%nat Hq0) as [(Ec & _ & _) | (_ & _ & _ & [Hro | (_ & _ & Enr & _)])].
          -- (* the allocator: its tree holds no call that leaves one result *)
             subst c.
             destruct d as [|d']; [exact Hai |]. cbn [alloc_in_sz] in Hai.
             destruct Hai as (tree0 & Ht0 & Hx). rewrite Ta in Ht0. injection Ht0 as Et0. subst tree0.
             destruct Hx as [Hx | Hx].
             ++ destruct Hx as (q1 & np1 & y1 & rest1 & Hq1 & _).
                pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
             ++ destruct Hx as (q1 & x1 & np1 & y1 & O1 & fuel1 & s1 & tr1 & o1 & sf1 & Hq1 & _).
                pose proof (Hta _ Hq1) as Hn. cbn [snd] in Hn. discriminate Hn.
          -- (* a function that only reads: no call of the allocator runs inside it *)
             exact (reads_no_alloc uo bo (module_trees wasm) tbl al k Hnal' d c O' fuel' s'' tr' o' n0 a Hro Hai).
          -- (* a function of `ics`: its call leaves no result *)
             discriminate Enr.
    - (* a call *)
      intros t1 q x np nr y t2 Et Hq Hnp Hj. cbn [app] in Hj |- *.
      assert (Hy : In (q, y) tr) by (rewrite Et; apply in_or_app; right; left; reflexivity).
      destruct (Hcall q x np nr y Hq Hy) as (_ & _ & tr' & o' & sf' & Ef & Ee & Hlen & B1 & B2 & B3).
      destruct (Hkind q x np nr Hq) as [(Ex & Enp & Enr) | (_ & _ & Hno & [Hro | (Hi & Enp & Enr & Hra)])].
      + (* of the allocator *)
        subst x np nr.
        destruct (cstk y) as [|n00 rest00] eqn:Ey; [cbn [length] in Hnp; lia |].
        destruct (cstk sf') as [|r rest'] eqn:Esf; [cbn [length] in Hlen; lia |].
        rewrite B1, B2.
        apply (ownedr_alloc wasm al gl ta tf Ta Hgl Hsh uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 (cmem s) t1 q y n00 rest00
                 sf' r rest' path Hj Ey).
        * exists d, fuel, tr', o'. split; [| exact Ee].
          unfold GuardPartModExec.frame in Ef. rewrite Ey in Ef. exact Ef.
        * exact Esf.
        * exact (Hroom q 1%nat y n00 rest00 Hq Hy Ey).
        * rewrite B3. reflexivity.
      + (* of a function that only reads: memory and the globals as they were *)
        pose proof (tro_keeps uo bo tbl Env Tgt (module_trees wasm) k x (reads_in_tro (module_trees wasm) k x Hro)
                      d fuel (cev y :: path) (GuardPartModExec.frame np y) tr' o' sf' Ef Ee) as Ek.
        unfold mg_of, GuardPartModExec.frame in Ek. cbn [cmem cglo] in Ek. injection Ek as Em' Eg'.
        rewrite B1, B2, Em', Eg'.
        exact (ownedr_more wasm al gl tf uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) t1 q y _ Hno Hj).
      + (* of the routine that takes a reference, handed what a parameter held at entry *)
        subst np nr.
        destruct (cstk y) as [|v rest00] eqn:Ey; [cbn [length] in Hnp; lia |].
        destruct (ref_at_in argw q Hra) as (l & Hl & Hpa).
        assert (Hv : nth_error (cstk y) 0 = Some v) by (rewrite Ey; reflexivity).
        destruct (Hwa q 0%nat l Hl d Or fuel s t1 y (Hupto t1 q y t2 Et) v Hv) as (r & Hr & Hsrc).
        destruct (par_all_in l Hpa r Hr) as (i & Er). subst r. cbn [is_src] in Hsrc.
        assert (Hends : ends uo bo wasm tbl Env Tgt x (floc 1 [v]) (cmem y) (cglo y) sf' (cev y :: path) 0%nat).
        { exists d, fuel, tr', o'. split; [| exact Ee].
          unfold GuardPartModExec.frame in Ef. rewrite Ey in Ef. exact Ef. }
        rewrite B1, B2.
        destruct (Hentry (Z.of_nat q) l i Hl Hr) as [(o0 & Ho0 & Hv0 & Ep) | Hst].
        * (* the pointer of a live object of the entry list *)
          apply (ownedr_inc wasm al gl ta tf Ta Hgl uo bo tbl Env Tgt Hclz B mem glo os L F W Or os1 (cmem s) t1 q y v
                   rest00 sf' x path o0 Hj Ey Hno (Hics x Hi) Hends Ho0 Hv0).
          -- rewrite Ep. symmetry. exact Hsrc.
          -- apply (Hcount q x y v rest00 Hq Hi Hy Ey). exists o0. split; [exact Ho0 |]. split; [exact Hv0 |].
             rewrite Ep. symmetry. exact Hsrc.
        * (* a pointer under the routine's floor *)
          destruct (Hst x Hi) as (gi & Hfl & Hns & Hbel).
          apply (ownedr_incs wasm al gl tf uo bo tbl Env Tgt B mem glo os Or os1 (cmem s) t1 q y v rest00 sf' x gi path
                   Hj Ey Hno (Hics x Hi) Hfl Hns); [| exact Hends].
          rewrite Hsrc. exact Hbel. }
  destruct (walk uo bo Or J fuel tf s tr o [] Rr Hgrow J0 Hst sf Hsf) as (os2 & Hc2 & Hall2 & Hkeep).
  exists os2. split; [exact Hc2 |]. split; [exact Hkeep |].
  (* what the allocator answered at a call of this tree: a live object of the list at the end *)
  intros q np y n0 rest tr' o' sf' r rest' Hq Hy Ey Ef Ee Esf.
  assert (Er : oval Or (cev y) 0%nat = r).
  { destruct (Hkind q al np 1%nat Hq) as [(_ & Enp & _) | (Hne & _)]; [| exfalso; apply Hne; reflexivity].
    subst np.
    destruct (Hcall q al 1%nat 1%nat y Hq Hy) as (_ & _ & tr'' & o'' & sf'' & Ef' & Ee' & _ & _ & _ & B3).
    rewrite Ef in Ef'. injection Ef' as <- <-. rewrite Ee in Ee'. injection Ee' as <-.
    rewrite B3, Esf. reflexivity. }
  destruct (Hall2 q np y n0 rest Hq Hy Ey) as ((o1 & Ho1 & Hv1 & Hp1 & Hw1) & Hap).
  rewrite Er in Hp1, Hap.
  split; [| exact Hap].
  exists o1. split; [exact Ho1 |]. split; [exact Hv1 |]. split; [exact Hp1 | exact Hw1].
Qed.

(* THE THEOREM AS IT WAS FIRST STATED: every named parameter the pointer of a
   live object of the entry list, and of the end what is said without the
   capacity words of the entry list and without "at another address". *)
Theorem own_ref_chain : forall wasm al K hp Sm asks,
  module_prov wasm al K hp Sm asks ->
  forall f n want, In (f, n, want) asks ->
  forall ta gl tf k ics argw,
    tab (module_trees wasm) al = Some ta -> first_gget ta = Some gl ->
    alloc_shape (module_trees wasm) al = true ->
    tab (module_trees wasm) f = Some tf ->
    forallb (inc_shape (module_trees wasm)) ics = true ->
    targs_ok (tab (module_trees wasm)) al K Sm f n argw = true ->
    own_ref al gl (reads_upto (module_trees wasm) k) ics ta tf want argw = true ->
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B mem glo os L F, world B L F mem (u32 (glo gl)) os ->
  forall d fuel path s tr o sf os1,
    calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem s) (cglo s) os1 ->
    mfun uo bo (tab (module_trees wasm)) tbl Env Tgt (S d) fuel path f s = Some (tr, o) -> outst o sf ->
    (forall q np y n0 rest, In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n0 :: rest ->
       al_ok uo Env gl path (cev y) (cmem y) (cglo y) n0) ->
    (forall q l i, In (q, 0%nat, l) argw -> In (SParam i) l ->
       exists o0, In o0 os1 /\ olive o0 = true /\ optr o0 = cloc s (Z.of_nat i)) ->
    (forall q x y v rest, In (q, x, 1%nat, 0%nat) (calls tf) -> In x ics -> In (q, y) tr -> cstk y = v :: rest ->
       word (cmem y) (u32 v) < 4294967295) ->
    exists os2, calls_from uo bo wasm tbl Env Tgt al gl B mem glo os (cmem sf) (cglo sf) os2
      /\ (forall o0, In o0 os1 -> olive o0 = true ->
            exists o', In o' os2 /\ olive o' = true /\ optr o' = optr o0)
      /\ forall q np y n0 rest tr' o' sf' r rest',
           In (q, al, np, 1%nat) (calls tf) -> In (q, y) tr -> cstk y = n0 :: rest ->
           mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel (cev y :: path) al (GuardPartModExec.frame 1 y)
             = Some (tr', o') ->
           end_state o' = Some sf' -> cstk sf' = r :: rest' ->
           exists o1, In o1 os2 /\ olive o1 = true /\ u32 (optr o1) = u32 r
                      /\ u32 n0 <= word (cmem sf) (u32 (optr o1) + 8).
Proof.
  intros wasm al K hp Sm asks Hm f n want Hin ta gl tf k ics argw Ta Hgl Hsh Tf Hics Hargs Hown uo bo tbl Env Tgt Hclz
         B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom Hentry Hcount.
  destruct (own_ref_chain_more wasm al K hp Sm asks Hm f n want Hin ta gl tf k ics argw Ta Hgl Hsh Tf Hics Hargs Hown
              uo bo tbl Env Tgt Hclz B mem glo os L F W d fuel path s tr o sf os1 Hc Em Hsf Hroom
              (fun q l i Hq Hi => or_introl (Hentry q l i Hq Hi))
              (fun q x y v rest Hq Hi Hy Ey _ => Hcount q x y v rest Hq Hi Hy Ey)) as (os2 & Hc2 & Hkeep & Hfin).
  exists os2. split; [exact Hc2 |]. split.
  - intros o0 Ho0 Hv0. destruct (Hkeep o0 Ho0 Hv0) as (o' & Ho' & Hv' & Hp' & _).
    exists o'. split; [exact Ho' |]. split; [exact Hv' | exact Hp'].
  - intros q np y n0 rest tr' o' sf' r rest' Hq Hy Ey Ef Ee Esf.
    exact (proj1 (Hfin q np y n0 rest tr' o' sf' r rest' Hq Hy Ey Ef Ee Esf)).
Qed.

Print Assumptions args_trees_upto.
Print Assumptions ownedr_inc.
Print Assumptions ownedr_incs.
Print Assumptions own_ref_chain_more.
Print Assumptions own_ref_chain.

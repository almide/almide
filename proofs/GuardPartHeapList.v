(* Almide trust spine — one predicate for a live list, kept by every push,
   with what the list holds.

   GuardPartHeapGrow.v says of the routine that appends eight bytes each of
   its two paths apart: the one with room (`module_push8_room_heap`) and the
   one that takes a list of more room and gives the old one up
   (`module_push8_heap`). Here the two as one step on one predicate, and any
   number of such steps one after another:

     list_live          a live list in a heap in the invariant THAT HOLDS
                        the bytes `bs`: the heap's invariant, the live
                        blocks' counts at least one, the list a live block,
                        its length word the number of the bytes, the bytes
                        inside its block, and the block's bytes past its
                        header those bytes in order.
     le8                the eight bytes of a value, the low one first.
     module_push8_live  the push, whichever way it goes: from a live list
                        that holds `bs`, the module's own execution ends
                        (returning from the routine or at its end) with a
                        live list that holds `bs` and then the eight bytes
                        of the value pushed. The allocator's premises are
                        asked only when the list is full.
     module_resv_live   the same of the routine that keeps room for more:
                        from a live list that holds `bs` to a live list that
                        holds `bs` -- the same list, or one of more room.
     pushes_from        the pushes the module's own execution makes one
                        after another: each an answer of `mfun` for the
                        routine -- at whatever fuel and depth -- that is a
                        state, from the memory and the globals the one
                        before ended with, the list the one before answered
                        in local 0.
     module_pushes_live from a live list that holds `bs`, after any such
                        pushes the list answered last is a live list, in a
                        heap in the invariant, that holds `bs` and then the
                        bytes of every value pushed, in the order pushed.

   The two bundled steps also carry what GuardPartHeapGrow.v says of the
   bytes under the heap's base: none written but the heads.

   NOT SAID: that between two pushes the module's execution leaves the
   memory and the globals as they were (`pushes_from` takes each push FROM
   the state the one before ended with; what the code between them does is
   not followed here); a list whose count word is more than one and that is
   pushed to when full -- the old list then stays live with its count one
   less (`after_list`), which the statement keeps but does not follow
   further; that the list the routine that keeps room answers has the room
   asked WHEN THE NUMBER ASKED IS 2^30 OR MORE (under it, it has:
   GuardPartHeapGrow.v's `module_resv_heap` and `rv_newcap_fits`); the allocator's premises at a full
   list (GuardPartHeapAlloc.v's `al_room`: room below the memory's end, or
   the environment's answer to `memory.grow`). *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval
  GuardPartBal GuardPartRepos GuardPartBalExec GuardPartBalRuns GuardPartIns GuardPartPush8 GuardPartMSet
  GuardPartResv GuardPartFuel GuardPartCmp GuardPartCmpOn GuardPartCopyRuns GuardPartGrow GuardPartInsWhole
  GuardPartInsFrame GuardPartMNew GuardPartTabRoom GuardPartFirstPut GuardPartInsRuns GuardPartPutRuns
  GuardPartInsState GuardPartPutSame GuardPartInsStr GuardPartEvalTame GuardPartAllocTree GuardPartAllocRuns
  GuardPartFreeRuns GuardPartHeapCalls GuardPartDec GuardPartPutHeap GuardPartGrowHeap GuardPartPutFullRuns
  GuardPartGrowRuns GuardPartAsks GuardPartDecEnd GuardPartModExec GuardPartModBack GuardPartModMono
  GuardPartStrictNew GuardPartStrictBal GuardPartStrictFull GuardPartStrictGrow GuardPartHeap GuardPartHeapCount
  GuardPartHeapAlloc GuardPartHeapNew GuardPartHeapGrow.
Import ListNotations.
Open Scope Z_scope.

(* ══ WHAT A LIST HOLDS ═════════════════════════════════════════════════ *)

Definition list_live (B : Z) (L : blk -> Prop) (F : Z -> list Z) (m : Z -> Z) (p l cl : Z) (bs : list Z) : Prop :=
  heap_inv B L F m p /\ counted L m /\ L (u32 l, cl)
  /\ word m (u32 l + 4) = Z.of_nat (length bs) /\ 12 + Z.of_nat (length bs) <= bsz cl
  /\ (forall i, (i < length bs)%nat -> mbyte m (u32 l + 12 + Z.of_nat i) = nth i bs 0).

Definition le8 (v : Z) : list Z := map (fun j => (v / 256 ^ Z.of_nat j) mod 256) (seq 0 8).

Lemma le8_nth : forall v j, (j < 8)%nat -> nth j (le8 v) 0 = (v / 256 ^ Z.of_nat j) mod 256.
Proof. intros v j Hj. do 8 (destruct j as [|j]; [reflexivity |]). lia. Qed.

Lemma len_push : forall (bs : list Z) v, length (bs ++ le8 v) = (length bs + 8)%nat.
Proof. intros bs v. induction bs as [|b bs IH]; [reflexivity |]. cbn [app length]. rewrite IH. reflexivity. Qed.

(* The bytes before as they were and the eight bytes past them: the list
   holds the old bytes and then the value's. *)
Lemma holds_push : forall (M' mem : Z -> Z) r l bs v,
  (forall i, 0 <= i < Z.of_nat (length bs) -> mbyte M' (r + 12 + i) = mbyte mem (l + 12 + i)) ->
  (forall j, 0 <= j < 8 -> mbyte M' (r + 12 + Z.of_nat (length bs) + j) = (v / 256 ^ j) mod 256) ->
  (forall i, (i < length bs)%nat -> mbyte mem (l + 12 + Z.of_nat i) = nth i bs 0) ->
  forall i, (i < length (bs ++ le8 v))%nat -> mbyte M' (r + 12 + Z.of_nat i) = nth i (bs ++ le8 v) 0.
Proof.
  intros M' mem r l bs v Hold Hnew Hbs i Hi. rewrite len_push in Hi.
  destruct (Nat.lt_ge_cases i (length bs)) as [Hlt | Hge].
  - rewrite app_nth1 by exact Hlt. rewrite Hold by lia. apply Hbs. exact Hlt.
  - rewrite app_nth2 by exact Hge.
    replace (r + 12 + Z.of_nat i) with (r + 12 + Z.of_nat (length bs) + Z.of_nat (i - length bs)) by lia.
    rewrite Hnew by lia. symmetry. apply le8_nth. lia.
Qed.

(* ══ THE PUSH, WHICHEVER WAY IT GOES ═══════════════════════════════════ *)

Theorem module_push8_live : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
  exists ta gl, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B L F cl l bs mem path loc glo ev,
    list_live B L F mem (u32 (glo gl)) l cl bs -> loc 0 = l ->
    (p8_full mem l = true ->
       al_over (p8_newcap mem l) = false /\ al_classed uo (al_sz (p8_newcap mem l)) = true
       /\ (al_head uo mem (al_sz (p8_newcap mem l)) = 0 ->
              al_wrap uo (glo gl) (al_sz (p8_newcap mem l)) = false
              /\ al_room uo (Env (ev :: path)) mem (glo gl) (al_sz (p8_newcap mem l)))) ->
    exists d tr o s' Fu r cr (L' : blk -> Prop) F',
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev) = Some (tr, o))
      /\ end_state o = Some s' /\ cstk s' = [r]
      /\ list_live B L' F' (cmem s') (u32 (cglo s' gl)) r cr (bs ++ le8 (loc 1))
      /\ (forall x, L' x -> x = (u32 r, cr) \/ L x)
      /\ (forall x, L x -> x <> (u32 l, cl) -> L' x)
      /\ (forall b a, L b -> b <> (u32 l, cl) -> fst b <= a < bend b -> cmem s' a = mem a)
      /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem s' x = mem x).
Proof.
  intros wasm cs f al cp dc H.
  destruct (module_push8_heap wasm cs f al cp dc H) as (ta & gl & gd & Ta & Hgl & _ & Full).
  assert (Hw : In ((f, al, cp, dc), true) (push8s_all wasm [(f, al, cp, dc)])).
  { pose proof H as H0. unfold push8s_heap in H0. apply in_map_iff in H0.
    destruct H0 as ([[[f' al'] cp'] dc'] & E & _). injection E as -> -> -> -> E.
    apply andb_true_iff in E. destruct E as [E _]. apply andb_true_iff in E. destruct E as [E1 _].
    apply one_b_in; [eexists; reflexivity | exact E1]. }
  exists ta, gl. split; [exact Ta |]. split; [exact Hgl |].
  intros uo bo tbl Env Tgt Hclz B L F cl l bs mem path loc glo ev (Inv & Hcn & Hl & Hlen & Hin & Hbs) Ht Hfull.
  subst l.
  assert (Ul : u32 (p8_len mem (loc 0)) = Z.of_nat (length bs)).
  { unfold p8_len. rewrite word_u32. exact Hlen. }
  pose proof (eq_refl : M32 = 4294967296) as EM.
  destruct (p8_full mem (loc 0)) eqn:Hroom.
  - (* full: a list with more room *)
    destruct (Hfull eq_refl) as (Hov & Hcl & Hrm).
    destruct (Full uo bo tbl Env Tgt Hclz B L F cl path loc mem glo ev Inv Hl ltac:(rewrite Ul; exact Hin)
                Hroom Hcn Hov Hcl Hrm)
      as (c2 & r & d & tr & s' & Fu & F' & HF & Sst & R1 & R2 & R3 & Hc2 & Hfit2 & _ & InvF & _ & Hlive & Hkeep
          & CntF & Hlow).
    rewrite Ul in R1, R2, R3, Hfit2.
    pose proof (bsz_range c2 Hc2) as B2.
    exists d, tr, (ONext s'), s', Fu, r, c2,
      (after_list L (u32 r, c2) (u32 (loc 0), cl) (list_gone (cglo s') gd mem (loc 0))), F'.
    split; [exact HF |]. split; [reflexivity |]. split; [exact Sst |].
    split.
    { split; [exact InvF |]. split; [exact CntF |].
      split.
      { unfold after_list. split; [left; reflexivity |]. intros _ E.
        pose proof (Hlive (u32 (loc 0), cl) Hl) as O. unfold off, bend in O. cbn [fst snd] in O.
        pose proof Inv as (_ & _ & _ & Hib & _). destruct (Hib (u32 (loc 0), cl) (or_introl Hl)) as (Hct & _ & _).
        cbn [snd] in Hct. pose proof (bsz_range cl Hct) as Bt.
        injection E as E1 E2. lia. }
      rewrite len_push. split; [rewrite R3; rewrite Z.mod_small by lia; lia |]. split; [lia |].
      rewrite <- len_push with (v := loc 1). exact (holds_push (cmem s') mem (u32 r) (u32 (loc 0)) bs (loc 1) R1 R2 Hbs). }
    split; [intros x Hx; exact (proj1 Hx) |].
    split; [intros x Hx Nx; unfold after_list; split; [right; exact Hx | intros _; exact Nx] |].
    split; [exact Hkeep | exact Hlow].
  - (* into the room the list has *)
    destruct (module_push8_room_heap wasm _ f al cp dc Hw uo bo tbl Env Tgt B L F (u32 (glo gl)) cl path loc mem
                glo ev Inv Hl ltac:(rewrite Ul; exact Hin) Hroom)
      as (tr & s' & Fu & HF & Sst & Sg & _ & R1 & R2 & R3 & Hfit2 & Inv' & Hkeep & Hcn' & Hlow).
    rewrite Ul in R1, R2, R3, Hfit2.
    exists 1%nat, tr, (ORet s'), s', Fu, (loc 0), cl, L, F.
    split; [exact HF |]. split; [reflexivity |]. split; [exact Sst |].
    split.
    { rewrite Sg. split; [exact Inv' |]. split; [exact (Hcn' Hcn) |]. split; [exact Hl |].
      rewrite len_push. split; [rewrite R3; lia |]. split; [lia |].
      rewrite <- len_push with (v := loc 1).
      exact (holds_push (cmem s') mem (u32 (loc 0)) (u32 (loc 0)) bs (loc 1) R1 R2 Hbs). }
    split; [intros x Hx; right; exact Hx |]. split; [intros x Hx _; exact Hx |]. split; [exact Hkeep | exact Hlow].
Qed.

(* The push of a FULL list that the routine does not give up -- the list lies
   under the floor the releasing routine tests, or its count word is not one
   (a second owner holds it): the old list STAYS LIVE beside the list
   answered, every byte of it past its count word as it was, and so does
   every other live block. *)
Theorem module_push8_kept : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
  exists ta gl gd, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\ floor_of wasm dc gd /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B L F cl l bs mem path loc glo ev,
    list_live B L F mem (u32 (glo gl)) l cl bs -> loc 0 = l ->
    p8_full mem l = true ->
    al_over (p8_newcap mem l) = false -> al_classed uo (al_sz (p8_newcap mem l)) = true ->
    (al_head uo mem (al_sz (p8_newcap mem l)) = 0 ->
       al_wrap uo (glo gl) (al_sz (p8_newcap mem l)) = false
       /\ al_room uo (Env (ev :: path)) mem (glo gl) (al_sz (p8_newcap mem l))) ->
    exists d tr o s' Fu r cr (L' : blk -> Prop) F',
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev) = Some (tr, o))
      /\ end_state o = Some s' /\ cstk s' = [r]
      /\ list_live B L' F' (cmem s') (u32 (cglo s' gl)) r cr (bs ++ le8 (loc 1))
      /\ (list_gone (cglo s') gd mem l = false ->
            (forall x, L x -> L' x)
            /\ (forall b a, L b -> fst b + 4 <= a < bend b -> cmem s' a = mem a))
      /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem s' x = mem x).
Proof.
  intros wasm cs f al cp dc H.
  destruct (module_push8_heap wasm cs f al cp dc H) as (ta & gl & gd & Ta & Hgl & Fl & Full).
  exists ta, gl, gd. split; [exact Ta |]. split; [exact Hgl |]. split; [exact Fl |].
  intros uo bo tbl Env Tgt Hclz B L F cl l bs mem path loc glo ev (Inv & Hcn & Hl & Hlen & Hin & Hbs) Ht Hroom Hov Hcl
    Hrm.
  subst l.
  assert (Ul : u32 (p8_len mem (loc 0)) = Z.of_nat (length bs)).
  { unfold p8_len. rewrite word_u32. exact Hlen. }
  pose proof (eq_refl : M32 = 4294967296) as EM.
  destruct (Full uo bo tbl Env Tgt Hclz B L F cl path loc mem glo ev Inv Hl ltac:(rewrite Ul; exact Hin)
              Hroom Hcn Hov Hcl Hrm)
    as (c2 & r & d & tr & s' & Fu & F' & HF & Sst & R1 & R2 & R3 & Hc2 & Hfit2 & _ & InvF & Hst & Hlive & Hkeep
        & CntF & Hlow).
  rewrite Ul in R1, R2, R3, Hfit2.
  pose proof (bsz_range c2 Hc2) as B2.
  pose proof Inv as (_ & _ & _ & Hib & Hoff & _).
  destruct (Hib (u32 (loc 0), cl) (or_introl Hl)) as (Hct & _ & _). cbn [snd] in Hct.
  pose proof (bsz_range cl Hct) as Bt.
  exists d, tr, (ONext s'), s', Fu, r, c2,
    (after_list L (u32 r, c2) (u32 (loc 0), cl) (list_gone (cglo s') gd mem (loc 0))), F'.
  split; [exact HF |]. split; [reflexivity |]. split; [exact Sst |].
  split.
  { split; [exact InvF |]. split; [exact CntF |].
    split.
    { unfold after_list. split; [left; reflexivity |]. intros _ E.
      pose proof (Hlive (u32 (loc 0), cl) Hl) as O. unfold off, bend in O. cbn [fst snd] in O.
      injection E as E1 E2. lia. }
    rewrite len_push. split; [rewrite R3; rewrite Z.mod_small by lia; lia |]. split; [lia |].
    rewrite <- len_push with (v := loc 1). exact (holds_push (cmem s') mem (u32 r) (u32 (loc 0)) bs (loc 1) R1 R2 Hbs). }
  split; [| exact Hlow].
  intros Hg. destruct (Hst Hg) as [Hpast _]. split.
  - intros x Hx. unfold after_list. split; [right; exact Hx |]. rewrite Hg. intros E. discriminate E.
  - intros b a Hb Ha.
    destruct (Hoff b (u32 (loc 0), cl) (or_introl Hb) (or_introl Hl)) as [E | O].
    + subst b. unfold bend in Ha. cbn [fst snd] in Ha. apply Hpast. lia.
    + assert (Nb : b <> (u32 (loc 0), cl)).
      { intros E. subst b. unfold off, bend in O. cbn [fst snd] in O. lia. }
      apply (Hkeep b a Hb Nb). lia.
Qed.

(* ══ THE ROUTINE THAT KEEPS ROOM, WHICHEVER WAY IT GOES ════════════════ *)

(* From a live list that holds `bs`, the module's own execution of the
   routine that keeps room for more ends with a live list that holds `bs`:
   the same list when it has the room, a list of more room (the old one
   given up) when it has not. Asked only when it has not: the list's count
   word one (the routine stops a shared list's growing in a trap), and the
   allocator's premises. *)
Theorem module_resv_live : forall wasm cs f al cp ex dc g,
  In ((f, al, cp, ex, dc, g), true) (resvs_heap wasm cs) ->
  exists ta gl, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall B L F cl l bs mem path loc glo ev,
    list_live B L F mem (u32 (glo gl)) l cl bs -> loc 0 = l ->
    (rv_short mem l (loc 1) = true ->
       rv_shared mem l = false
       /\ al_over (rv_newcap mem l (loc 1)) = false /\ al_classed uo (al_sz (rv_newcap mem l (loc 1))) = true
       /\ (al_head uo mem (al_sz (rv_newcap mem l (loc 1))) = 0 ->
              al_wrap uo (glo gl) (al_sz (rv_newcap mem l (loc 1))) = false
              /\ al_room uo (Env (ev :: path)) mem (glo gl) (al_sz (rv_newcap mem l (loc 1))))) ->
    exists d tr o s' Fu r cr (L' : blk -> Prop) F',
      (forall fuel, (Fu <= fuel)%nat ->
         mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem glo ev) = Some (tr, o))
      /\ end_state o = Some s' /\ cstk s' = [r]
      /\ list_live B L' F' (cmem s') (u32 (cglo s' gl)) r cr bs
      /\ (forall x, L' x -> x = (u32 r, cr) \/ L x)
      /\ (forall x, L x -> x <> (u32 l, cl) -> L' x)
      /\ (forall b a, L b -> b <> (u32 l, cl) -> fst b <= a < bend b -> cmem s' a = mem a)
      /\ (forall x, x < B -> ~ (48 <= x < 100) -> cmem s' x = mem x).
Proof.
  intros wasm cs f al cp ex dc g H.
  destruct (module_resv_heap wasm cs f al cp ex dc g H) as (ta & gl & gd & Ta & Hgl & _ & Full).
  assert (Hw : In ((f, al, cp, ex, dc, g), true) (resvs_all wasm [(f, al, cp, ex, dc, g)])).
  { pose proof H as H0. unfold resvs_heap in H0. apply in_map_iff in H0.
    destruct H0 as ([[[[[f' al'] cp'] ex'] dc'] g'] & E & _). injection E as -> -> -> -> -> -> E.
    apply andb_true_iff in E. destruct E as [E _]. apply andb_true_iff in E. destruct E as [E1 _].
    apply one_b_in; [eexists; reflexivity | exact E1]. }
  exists ta, gl. split; [exact Ta |]. split; [exact Hgl |].
  intros uo bo tbl Env Tgt Hclz B L F cl l bs mem path loc glo ev (Inv & Hcn & Hl & Hlen & Hin & Hbs) Ht Hfull.
  subst l.
  assert (Ul : u32 (rv_len mem (loc 0)) = Z.of_nat (length bs)).
  { unfold rv_len. rewrite word_u32. exact Hlen. }
  destruct (rv_short mem (loc 0) (loc 1)) eqn:Hshort.
  - (* short: a list with more room *)
    destruct (Hfull eq_refl) as (Hsh & Hov & Hcl & Hrm).
    destruct (Full uo bo tbl Env Tgt Hclz B L F cl path loc mem glo ev Inv Hl ltac:(rewrite Ul; exact Hin)
                Hshort Hsh Hcn Hov Hcl Hrm)
      as (c2 & r & d & tr & s' & Fu & F' & HF & Sst & R1 & R3 & Hc2 & Hfit2 & _ & InvF & _ & Hlive & Hkeep & CntF
          & Hlow & _).
    rewrite Ul in R1, R3, Hfit2.
    exists d, tr, (ONext s'), s', Fu, r, c2,
      (after_list L (u32 r, c2) (u32 (loc 0), cl) (list_gone (cglo s') gd mem (loc 0))), F'.
    split; [exact HF |]. split; [reflexivity |]. split; [exact Sst |].
    split.
    { split; [exact InvF |]. split; [exact CntF |].
      split.
      { unfold after_list. split; [left; reflexivity |]. intros _ E.
        pose proof (Hlive (u32 (loc 0), cl) Hl) as O. unfold off, bend in O. cbn [fst snd] in O.
        pose proof Inv as (_ & _ & _ & Hib & _). destruct (Hib (u32 (loc 0), cl) (or_introl Hl)) as (Hct & _ & _).
        cbn [snd] in Hct. pose proof (bsz_range cl Hct) as Bt. pose proof (bsz_range c2 Hc2) as B2.
        injection E as E1 E2. lia. }
      split; [exact R3 |]. split; [exact Hfit2 |].
      intros i Hi. rewrite R1 by lia. apply Hbs. exact Hi. }
    split; [intros x Hx; exact (proj1 Hx) |].
    split; [intros x Hx Nx; unfold after_list; split; [right; exact Hx | intros _; exact Nx] |].
    split; [exact Hkeep | exact Hlow].
  - (* the list has the room *)
    destruct (module_resv_room_heap wasm _ f al cp ex dc g Hw uo bo tbl Env Tgt path loc mem glo ev Hshort)
      as (tr & s' & Fu & HF & Sst & Sg & Sm & _).
    exists 1%nat, tr, (ORet s'), s', Fu, (loc 0), cl, L, F.
    split; [exact HF |]. split; [reflexivity |]. split; [exact Sst |].
    split; [rewrite Sg, Sm; split; [exact Inv |]; split; [exact Hcn |]; split; [exact Hl |];
            split; [exact Hlen |]; split; [exact Hin | exact Hbs] |].
    split; [intros x Hx; right; exact Hx |]. split; [intros x Hx _; exact Hx |].
    split; [intros b a _ _ _; rewrite Sm; reflexivity | intros x _ _; rewrite Sm; reflexivity].
Qed.

(* ══ ANY NUMBER OF PUSHES ══════════════════════════════════════════════ *)

Section Pushes.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable wasm : list Z.
Variable tbl : list Z.
Variable Env : list nat -> orc.
Variable Tgt : list nat -> nat -> Z.
Variable f gl : Z.

(* The pushes the module's own execution makes one after another, and the
   bytes they push: each an answer of `mfun` for the routine -- at whatever
   fuel and depth -- that is a state, from the memory and the globals the
   one before ended with, the list the one before answered in local 0 and
   the value in local 1. At a step where the list is full, the allocator's
   premises are asked of that step's state. *)
Inductive pushes_from (mem glo : Z -> Z) (l : Z) : list Z -> (Z -> Z) -> (Z -> Z) -> Z -> Prop :=
  | PU0 : pushes_from mem glo l [] mem glo l
  | PUS : forall ws mem1 glo1 l1 d fuel path loc ev tr o s' r rest,
      pushes_from mem glo l ws mem1 glo1 l1 ->
      loc 0 = l1 ->
      mfun uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel path f (mkC loc [] mem1 glo1 ev) = Some (tr, o) ->
      end_state o = Some s' ->
      cstk s' = r :: rest ->
      (p8_full mem1 l1 = true ->
         al_over (p8_newcap mem1 l1) = false /\ al_classed uo (al_sz (p8_newcap mem1 l1)) = true
         /\ (al_head uo mem1 (al_sz (p8_newcap mem1 l1)) = 0 ->
                al_wrap uo (glo1 gl) (al_sz (p8_newcap mem1 l1)) = false
                /\ al_room uo (Env (ev :: path)) mem1 (glo1 gl) (al_sz (p8_newcap mem1 l1)))) ->
      pushes_from mem glo l (ws ++ le8 (loc 1)) (cmem s') (cglo s') r.

End Pushes.

Theorem module_pushes_live : forall wasm cs f al cp dc,
  In ((f, al, cp, dc), true) (push8s_heap wasm cs) ->
  exists ta gl, tab (module_trees wasm) al = Some ta /\ first_gget ta = Some gl /\
  forall uo bo tbl Env Tgt, clz_means uo ->
  forall mem glo l ws mem' glo' l',
    pushes_from uo bo wasm tbl Env Tgt f gl mem glo l ws mem' glo' l' ->
    forall B L F cl bs, list_live B L F mem (u32 (glo gl)) l cl bs ->
    exists L' F' cl', list_live B L' F' mem' (u32 (glo' gl)) l' cl' (bs ++ ws).
Proof.
  intros wasm cs f al cp dc H.
  destruct (module_push8_live wasm cs f al cp dc H) as (ta & gl & Ta & Hgl & Push).
  exists ta, gl. split; [exact Ta |]. split; [exact Hgl |].
  intros uo bo tbl Env Tgt Hclz mem glo l ws mem' glo' l' Hp.
  induction Hp as [| ws mem1 glo1 l1 d fuel path loc ev tr o s' r rest Hp IH E0 Em Hend Est Hfull];
    intros B L F cl bs Live.
  - exists L, F, cl. rewrite app_nil_r. exact Live.
  - destruct (IH B L F cl bs Live) as (L1 & F1 & cl1 & Live1).
    destruct (Push uo bo tbl Env Tgt Hclz B L1 F1 cl1 l1 (bs ++ ws) mem1 path loc glo1 ev Live1 E0 Hfull)
      as (d' & tr' & o' & s'' & Fu & r' & cr & L' & F' & HF & Hend' & Sst & Live' & _).
    destruct (ended_not o s' Hend) as [N1 N2]. destruct (ended_not o' s'' Hend') as [N1' N2'].
    destruct (mfun_same uo bo (tab (module_trees wasm)) tbl Env Tgt d fuel d' Fu path f _ tr o tr' o' Em N1 N2
                (HF Fu (Nat.le_refl Fu)) N1' N2') as [_ Eo].
    subst o'. rewrite Hend in Hend'. injection Hend' as <-. rewrite Sst in Est. injection Est as <- _.
    exists L', F', cr. rewrite app_assoc. exact Live'.
Qed.

Print Assumptions le8_nth.
Print Assumptions holds_push.
Print Assumptions module_push8_live.
Print Assumptions module_push8_kept.
Print Assumptions module_resv_live.
Print Assumptions module_pushes_live.

(* Almide trust spine — what is passed to the routine that makes an empty
   keyed table: the kernel reads, per module, every function that calls it.

   GuardPartMNewHeap.v's theorem of that routine has the premise that the
   room asked is at least 1 (with none, a table loses a slot each time it
   grows). In the modules the compiler ships the routine is called from two
   places, and neither passes a constant:

     ask_a   the head of the routine that makes an ordered index over a block
             with no index: the count of entries (the block's length word
             over the entry's size), or 16 when that is at most 16;
     ask_b   the head of the routine that makes one from a hash index: the
             word at +16 of the index (its mask: one less than its capacity),
             one added, halved.

     heads qs t          the nodes of `t` after the instructions `qs`, when
                         `t` begins with them (their bytes are not compared).
     asks_with qs f t    `t` begins with `qs`, then calls `f` -- at a byte that
                         is no other instruction's -- and calls `f` nowhere
                         else.
     asked_at            then in ANY run of `t`, every event at a call of `f`
                         is the state `qs` leaves from the state the run began
                         in.
     ask_a_room          from an empty stack `ask_a` leaves one value, at
                         least 16, and memory, the globals and the count of
                         answers as they were.
     ask_b_room          from an empty stack `ask_b` leaves `room_b`: half of
                         the mask word and one; `half_room`: at least 1 when
                         the word is at least 1 and not all ones.
     rooms_asked wasm fs ONE LIST the kernel computes, per candidate `f`:
                         `true` when every function of the module the kernel
                         reads a tree of either does not call `f` or
                         `asks_with` one of the two heads.
     room_counts wasm fs how many functions call it with each head, and how
                         many otherwise.
     rooms_asked_sound   from one row `true`: in any run, from an empty stack,
                         of any function of the module the kernel reads a tree
                         of (GuardPartOnce.v's `rooms_asked_all`: of EVERY
                         function the module defines, when the kernel's two
                         counts `a_bodies` are equal), every event at a call
                         of `f` has one value on the stack -- at least 16, or
                         half of the mask word and one -- with memory, the
                         globals and the count of answers as the run began.
     rooms_entered       so in an execution that follows its calls `f` is
                         entered, at every call of it, with that room in its
                         first local: the premise of GuardPartMNewHeap.v's
                         theorem (a room of at least 1) holds there with the
                         first head, and with the second when the mask word
                         is at least 1 and not all ones (`half_room`).

   NOT SAID: a function whose body the kernel reads no tree of (the lists go
   over the module's trees; GuardPartOnce.v's `a_bodies` counts the bodies
   with none, and where it counts none `rooms_asked_all` says the list's
   statement of every function the module defines); that the mask word is at least 1 and not all ones (the compiler's
   source says a hash index's mask is its capacity less one, at least 31: the
   routines that make and grow a hash index have no theorem here); a call of
   `f` through the table (`call_indirect`); that `f` is the routine (the row
   of GuardPartMNewHeap.v's list says that). Division by a zero entry size is
   whatever the reference run makes of it (0): the value is at least 16
   either way. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardFreeRun GuardAllocRun GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic
  GuardRulesAdequate GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal
  GuardCalleeExec GuardFrameExec GuardProv GuardProvClosed GuardPartPrint GuardPartCopy GuardPartRot GuardPartEval.
Import ListNotations.
Open Scope Z_scope.

Definition ask_a : list plain :=
  [QGet 0; QLoad 40 4; QTee 4; QGet 1; QBin 110; QSet 6; QGet 6; QConst 16; QGet 6; QConst 16; QBin 75; QSelect].

Definition ask_b : list plain :=
  [QGet 1; QLoad 40 16; QConst 1; QBin 106; QConst 1; QBin 118].

(* The instructions, at byte 0 each: `psteps` does not read the bytes. *)
(* What `ask_b` asks: the word at +16 of its second parameter, one added,
   halved. *)
Definition room_b (loc mem : Z -> Z) : Z := u32 (add32 (word mem (u32 (loc 1) + 16)) 1) / 2 ^ (u32 1 mod 32).

Definition at0 (qs : list plain) : list (nat * plain) := map (fun q => (0%nat, q)) qs.

Fixpoint heads (qs : list plain) (t : list node) : option (list node) :=
  match qs with
  | [] => Some t
  | q :: qs' =>
      match t with
      | NPlain _ q' :: t' => if plain_eqb q q' then heads qs' t' else None
      | _ => None
      end
  end.

Definition calls_none (f : Z) (t : list node) : bool :=
  forallb (fun c => negb (snd (fst (fst c)) =? f)) (calls t).

Definition asks_with (qs : list plain) (f : Z) (t : list node) : bool :=
  match heads qs t with
  | Some (NCall p x 1 1 :: rest) =>
      (x =? f) && negb (has p (firstn (length qs) t)) && negb (has p rest) && calls_none f rest
  | _ => false
  end.

(* ── lists ── *)

Lemma heads_split : forall qs t r, heads qs t = Some r ->
  exists ps, map snd ps = qs /\ t = plains_of ps ++ r.
Proof.
  induction qs as [|q qs IH]; intros t r H.
  - cbn [heads] in H. injection H as <-. exists []. split; reflexivity.
  - cbn [heads] in H. destruct t as [|n t']; [discriminate H |].
    destruct n as [p0 q0 | p0 res body | p0 res body | p0 res he thn els | p0 l | p0 l | p0 ls d
                   | p0 | p0 | p0 x0 np0 nr0 | p0 np0 nr0 wm]; try discriminate H.
    destruct (plain_eqb q q0) eqn:E; [| discriminate H].
    apply plain_eqb_eq in E. subst q0.
    destruct (IH t' r H) as (ps & Hs & Ht). exists ((p0, q) :: ps).
    split; [cbn [map snd]; rewrite Hs; reflexivity | rewrite Ht; reflexivity].
Qed.

Lemma psteps_snd : forall uo bo ps ps' s, map snd ps = map snd ps' -> psteps uo bo ps s = psteps uo bo ps' s.
Proof.
  intros uo bo. induction ps as [|[p q] r IH]; intros ps' s H.
  - destruct ps' as [|x r']; [reflexivity | discriminate H].
  - destruct ps' as [|[p' q'] r']; [discriminate H |].
    cbn [map snd] in H. injection H as -> H. cbn [psteps snd].
    destruct (pstep1 uo bo q' s) as [s1|]; [exact (IH r' s1 H) | reflexivity].
Qed.

Lemma poss_plains : forall ps, poss (plains_of ps) = map fst ps.
Proof. induction ps as [|[p q] r IH]; [reflexivity |]. unfold poss, plains_of in *. cbn. rewrite IH. reflexivity. Qed.

Lemma calls_plains : forall ps, calls (plains_of ps) = [].
Proof. induction ps as [|[p q] r IH]; [reflexivity |]. unfold calls, plains_of in *. cbn. exact IH. Qed.

Lemma calls_app : forall a b, calls (a ++ b) = calls a ++ calls b.
Proof. intros a b. unfold calls. apply flat_map_app. Qed.

Lemma calls_none_in : forall f t q np nr, calls_none f t = true -> ~ In (q, f, np, nr) (calls t).
Proof.
  intros f t q np nr H Hin. unfold calls_none in H. rewrite forallb_forall in H.
  specialize (H _ Hin). cbn [fst snd] in H. rewrite Z.eqb_refl in H. discriminate H.
Qed.

Lemma firstn_plains : forall ps r, firstn (length (map snd ps)) (plains_of ps ++ r) = plains_of ps.
Proof.
  intros ps r. rewrite length_map. unfold plains_of.
  rewrite <- (length_map (fun pi : nat * plain => NPlain (fst pi) (snd pi)) ps).
  rewrite firstn_app. rewrite Nat.sub_diag. cbn [firstn]. rewrite firstn_all. apply app_nil_r.
Qed.

(* ══ EVERY EVENT AT THE CALL ═══════════════════════════════════════════ *)

Section Asked.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Theorem asked_at : forall qs f t fuel s tr o,
  asks_with qs f t = true ->
  run uo bo O fuel t s = (tr, o) ->
  forall q np nr y, In (q, f, np, nr) (calls t) -> In (q, y) tr ->
    np = 1%nat /\ nr = 1%nat /\ psteps uo bo (at0 qs) s = Some y.
Proof.
  intros qs f t fuel s tr o Ha E q np nr y Hc Hy.
  unfold asks_with in Ha.
  destruct (heads qs t) as [r|] eqn:Eh; [| discriminate Ha].
  destruct r as [|n rest]; [discriminate Ha |].
  destruct n as [p0 q0 | p0 res body | p0 res body | p0 res he thn els | p0 l | p0 l | p0 ls d
                 | p0 | p0 | p x np0 nr0 | p0 np0 nr0 wm]; try discriminate Ha.
  destruct np0 as [|[|np0]]; try discriminate Ha.
  destruct nr0 as [|[|nr0]]; try discriminate Ha.
  apply andb_true_iff in Ha. destruct Ha as [Ha Hn]. apply andb_true_iff in Ha. destruct Ha as [Ha Hr].
  apply andb_true_iff in Ha. destruct Ha as [Hx Hf]. apply Z.eqb_eq in Hx. subst x.
  apply negb_true_iff in Hf. apply negb_true_iff in Hr.
  destruct (heads_split qs t _ Eh) as (ps & Hs & Ht). subst t.
  rewrite <- Hs in Hf. rewrite firstn_plains in Hf.
  pose proof (has_not p _ Hf) as Np1. rewrite poss_plains in Np1.
  pose proof (has_not p _ Hr) as Np2.
  (* the call of `f` is the one after the head *)
  assert (Eq : q = p /\ np = 1%nat /\ nr = 1%nat).
  { rewrite calls_app, calls_plains in Hc. cbn [app] in Hc.
    change (calls (NCall p f 1 1 :: rest)) with ((p, f, 1%nat, 1%nat) :: calls rest) in Hc.
    destruct Hc as [Hc | Hc]; [injection Hc as <- <- <-; repeat split |].
    exfalso. exact (calls_none_in f rest q np nr Hn Hc). }
  destruct Eq as (-> & -> & ->). split; [reflexivity |]. split; [reflexivity |].
  assert (Ep : psteps uo bo (at0 qs) s = psteps uo bo ps s).
  { apply psteps_snd. unfold at0. rewrite map_map. cbn [snd]. rewrite map_id. symmetry. exact Hs. }
  rewrite Ep.
  destruct (run_seg uo bo O ps _ fuel s tr o E) as [[Hin _] | (s' & f' & t1 & t2 & Hp & _ & Hrun & -> & Hin)].
  - exfalso. exact (Np1 (Hin _ _ Hy)).
  - apply in_app_or in Hy. destruct Hy as [Hy | Hy]; [exfalso; exact (Np1 (Hin _ _ Hy)) |].
    rewrite Hp. f_equal.
    destruct f' as [|f']; [cbn [run] in Hrun; injection Hrun as <- _; destruct Hy |].
    cbn [run node_run] in Hrun.
    destruct (1 <=? length (cstk s'))%nat.
    + destruct (run uo bo O f' rest _) as [t3 o3] eqn:E3 in Hrun. injection Hrun as <- _.
      destruct Hy as [Hy | Hy]; [injection Hy as <-; reflexivity |].
      exfalso. exact (Np2 (trace_poss uo bo O f' _ _ t3 o3 E3 _ _ Hy)).
    + injection Hrun as <- _. destruct Hy as [Hy | []]. injection Hy as <-. reflexivity.
Qed.

(* ── what the two heads leave ── *)

(* The count of entries, and what `ask_a` asks: that, or 16. *)
Definition room_n (loc mem : Z -> Z) : Z := u32 (mload mem 40 (u32 (loc 0) + 4)) / u32 (loc 1).
Definition room_a (loc mem : Z -> Z) : Z :=
  if u32 (if u32 16 <? u32 (room_n loc mem) then 1 else 0) =? 0 then 16 else room_n loc mem.

Lemma ask_a_steps : forall loc mem glo ev,
  psteps uo bo (at0 ask_a) (mkC loc [] mem glo ev)
  = Some (mkC (upd_loc (upd_loc loc 4 (mload mem 40 (u32 (loc 0) + 4))) 6 (room_n loc mem))
              [room_a loc mem] mem glo ev).
Proof. reflexivity. Qed.

Lemma room_a_big : forall loc mem, 16 <= u32 (room_a loc mem).
Proof.
  intros loc mem. unfold room_a. destruct (u32 16 <? u32 (room_n loc mem)) eqn:E.
  - change (u32 1 =? 0) with false. cbv iota. apply Z.ltb_lt in E. change (u32 16) with 16 in E. lia.
  - change (u32 0 =? 0) with true. cbv iota. change (u32 16) with 16. lia.
Qed.

Theorem ask_a_room : forall loc mem glo ev y,
  psteps uo bo (at0 ask_a) (mkC loc [] mem glo ev) = Some y ->
  exists v, cstk y = [v] /\ 16 <= u32 v /\ cmem y = mem /\ cglo y = glo /\ cev y = ev.
Proof.
  intros loc mem glo ev y H. rewrite ask_a_steps in H. injection H as <-.
  exists (room_a loc mem). split; [reflexivity |]. split; [exact (room_a_big loc mem) |]. repeat split.
Qed.

Theorem ask_b_room : forall loc mem glo ev y,
  psteps uo bo (at0 ask_b) (mkC loc [] mem glo ev) = Some y ->
  cstk y = [room_b loc mem]
  /\ cloc y = loc /\ cmem y = mem /\ cglo y = glo /\ cev y = ev.
Proof.
  intros loc mem glo ev y H.
  assert (E : psteps uo bo (at0 ask_b) (mkC loc [] mem glo ev)
              = Some (mkC loc [room_b loc mem] mem glo ev)) by reflexivity.
  rewrite E in H. injection H as <-. repeat split.
Qed.

End Asked.

Lemma half_room : forall loc mem,
  1 <= word mem (u32 (loc 1) + 16) <= 4294967294 -> 1 <= u32 (room_b loc mem).
Proof.
  intros loc mem H. unfold room_b. set (w := word mem (u32 (loc 1) + 16)) in *.
  assert (Uw : u32 w = w) by (unfold u32; apply Z.mod_small; unfold M32; lia).
  unfold add32. rewrite Uw. change (u32 1) with 1. change (1 mod 32) with 1. change (2 ^ 1) with 2.
  rewrite (Z.mod_small (w + 1) M32) by (unfold M32; lia).
  assert (U : u32 (w + 1) = w + 1) by (unfold u32; apply Z.mod_small; unfold M32; lia).
  rewrite U.
  assert (Q : 1 <= (w + 1) / 2 < M32).
  { split; [apply Z.div_le_lower_bound; lia | apply Z.div_lt_upper_bound; unfold M32; lia]. }
  unfold u32. rewrite Z.mod_small by lia. lia.
Qed.

Print Assumptions asked_at.
Print Assumptions ask_a_room.
Print Assumptions ask_b_room.
Print Assumptions half_room.

(* ══ ONE LIST ══════════════════════════════════════════════════════════ *)

Definition room_asker (f : Z) (t : list node) : bool :=
  calls_none f t || asks_with ask_a f t || asks_with ask_b f t.

Definition rooms_of (MT : list (Z * list node)) (fs : list Z) : list (Z * bool) :=
  map (fun f => (f, forallb (fun gt => room_asker f (snd gt)) MT)) fs.

Definition rooms_asked (wasm : list Z) (fs : list Z) : list (Z * bool) := rooms_of (module_trees wasm) fs.

(* How many functions call `f` with each head, and how many otherwise. *)
Definition counts_of (MT : list (Z * list node)) (fs : list Z) : list (Z * (nat * nat * nat)) :=
  map (fun f => (f, (length (filter (fun gt => asks_with ask_a f (snd gt)) MT),
                     length (filter (fun gt => asks_with ask_b f (snd gt)) MT),
                     length (filter (fun gt => negb (room_asker f (snd gt))) MT)))) fs.

Definition room_counts (wasm : list Z) (fs : list Z) : list (Z * (nat * nat * nat)) :=
  counts_of (module_trees wasm) fs.

Theorem rooms_asked_sound : forall wasm fs f,
  In (f, true) (rooms_asked wasm fs) ->
  forall g t, tab (module_trees wasm) g = Some t ->
  forall uo bo O fuel loc mem glo ev tr o,
    run uo bo O fuel t (mkC loc [] mem glo ev) = (tr, o) ->
    forall q np nr y, In (q, f, np, nr) (calls t) -> In (q, y) tr ->
      np = 1%nat /\ nr = 1%nat /\ cmem y = mem /\ cglo y = glo /\ cev y = ev
      /\ exists v, cstk y = [v]
           /\ (16 <= u32 v \/ v = room_b loc mem).
Proof.
  intros wasm fs f H g t Ht uo bo O fuel loc mem glo ev tr o E q np nr y Hc Hy.
  unfold rooms_asked, rooms_of in H. apply in_map_iff in H. destruct H as (f' & Ef & _). injection Ef as -> Ef.
  rewrite forallb_forall in Ef. specialize (Ef (g, t) (tab_in _ g t Ht)). cbn [snd] in Ef.
  unfold room_asker in Ef. apply orb_true_iff in Ef. destruct Ef as [Ef | Eb].
  - apply orb_true_iff in Ef. destruct Ef as [En | Ea].
    + exfalso. exact (calls_none_in f t q np nr En Hc).
    + destruct (asked_at uo bo O ask_a f t fuel _ tr o Ea E q np nr y Hc Hy) as (Hnp & Hnr & P).
      destruct (ask_a_room uo bo loc mem glo ev y P) as (v & Sv & Hv & Hm & Hg & He).
      split; [exact Hnp |]. split; [exact Hnr |].
      split; [exact Hm |]. split; [exact Hg |]. split; [exact He |].
      exists v. split; [exact Sv | left; exact Hv].
  - destruct (asked_at uo bo O ask_b f t fuel _ tr o Eb E q np nr y Hc Hy) as (Hnp & Hnr & P).
    destruct (ask_b_room uo bo loc mem glo ev y P) as (Sv & _ & Hm & Hg & He).
    split; [exact Hnp |]. split; [exact Hnr |].
    split; [exact Hm |]. split; [exact Hg |]. split; [exact He |].
    eexists. split; [exact Sv | right; reflexivity].
Qed.

(* ... so in an execution that follows its calls, the routine is ENTERED --
   at every call of it, from whichever function of the module -- with that
   room in its first local, in the memory and the globals the caller was
   entered with. *)
Theorem rooms_entered : forall wasm fs f tf,
  In (f, true) (rooms_asked wasm fs) -> 0 <= f -> tab (module_trees wasm) f = Some tf ->
  forall g t, tab (module_trees wasm) g = Some t ->
  forall uo bo tbl d Or fuel loc mem glo ev tr o,
    exec_r uo bo (tab (module_trees wasm)) tbl (S d) g Or fuel (mkC loc [] mem glo ev) tr o ->
    forall q np nr y, In (q, f, np, nr) (calls t) -> In (q, y) tr ->
      exists O' fuel' s' tr' o' sf,
        exec_r uo bo (tab (module_trees wasm)) tbl d f O' fuel' s' tr' o'
        /\ cmem s' = mem /\ cglo s' = glo
        /\ (16 <= u32 (cloc s' 0) \/ cloc s' 0 = room_b loc mem)
        /\ outst o' sf /\ handed_back Or 1 y sf.
Proof.
  intros wasm fs f tf H F0 Tf g t Ht uo bo tbl d Or fuel loc mem glo ev tr o He q np nr y Hc Hy.
  cbn [exec_r] in He. destruct He as (t' & Ht' & Hrun & Hcalls). rewrite Ht in Ht'. injection Ht' as <-.
  destruct (rooms_asked_sound wasm fs f H g t Ht uo bo Or fuel loc mem glo ev tr o Hrun q np nr y Hc Hy)
    as (-> & -> & Ym & Yg & _ & v & Ys & Hv).
  destruct (Hcalls q f 1%nat 1%nat y Hc Hy) as (_ & [Hin | [Hneg | Hnone]]).
  - destruct Hin as (_ & O' & fuel' & s' & tr' & o' & sf & He' & (Em & Eg & El) & Hsf & Hback).
    exists O', fuel', s', tr', o', sf.
    split; [exact He' |]. split; [rewrite Em; exact Ym |]. split; [rewrite Eg; exact Yg |].
    split; [| split; [exact Hsf | exact Hback]].
    pose proof (El 0%nat ltac:(lia)) as L0. rewrite Ys in L0. cbn [nth Nat.sub] in L0.
    change (Z.of_nat 0) with 0 in L0. rewrite L0. exact Hv.
  - destruct Hneg as (Hneg & _). lia.
  - destruct Hnone as (_ & Hn & _). rewrite Tf in Hn. discriminate Hn.
Qed.

Print Assumptions rooms_asked_sound.
Print Assumptions rooms_entered.

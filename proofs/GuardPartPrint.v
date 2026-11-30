(* Probe, not a gate: a runtime routine's BODY, proved on the reference run.

   The four proven routines of the spine (StructuralRuntime.v, StructuralAlloc.v)
   are each read into a small language of their own, and the theorems are about
   that language. Here the routine is the tree GuardFunction.v's `module_tree`
   reads from the module's own bytes, and the theorem is about GuardWasmRef.v's
   `run` of that tree: the same run every rule about a function's accesses is
   stated on, with its memory byte by byte and its numbers as the instructions
   compute them.

   The routine: the one that prints a line (crates/almide-wasi/src/wasi_shims.rs,
   `shim_print`). `(ptr, len) -> ()`. It keeps a small area at a constant
   address `park`: an iovec at `park` (address, length), the host's count at
   `park + 16`, a newline byte at `park + 24`. It hands the host the bytes in
   slices of at most 65536, each starting where the host's own counts say the
   last one ended, until none is left, the host answers an error, or the host
   writes nothing; and then the newline, in a call of its own.

     `print_tree fd park`   the tree, as the kernel reads it from a module
     `print_hands`          in EVERY run of it (any fuel, any answers of the
                            host): at a call the stack is `fd`, `park`, 1,
                            `park + 16`; in the loop the iovec at `park` names
                            `m` bytes at `q` with `q` the address the bytes not
                            yet written start at, `m` at most 65536 and at most
                            what is left -- so, as long as the host never
                            counted more than it was handed, a slice INSIDE the
                            string the routine was called with; and at the last
                            call the iovec names the one byte at `park + 24`,
                            which holds 10.

   What it does NOT say. That the loop ends, or that every byte is handed
   over (a host that keeps answering an error ends it early: that is the
   routine's stated behavior). What the host does with what it is handed, or
   to memory (the host's answers are the run's oracle: any). That `park` is
   the area the linker keeps free: it is the constant in the body. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardCalleeFirst GuardReturnsFirst GuardGlobalLocal GuardCalleeExec
  GuardFrameExec GuardProv GuardProvClosed.
Import ListNotations.
Open Scope Z_scope.

(* ══ FOUR BYTES ════════════════════════════════════════════════════════ *)

Lemma le4 : forall v,
  v mod 256 + 256 * ((v / 256) mod 256 + 256 * ((v / 65536) mod 256 + 256 * ((v / 16777216) mod 256)))
  = v mod 4294967296.
Proof.
  intro v.
  pose proof (Z.div_mod v 256 ltac:(lia)) as H1.
  pose proof (Z.div_mod (v / 256) 256 ltac:(lia)) as H2.
  pose proof (Z.div_mod (v / 256 / 256) 256 ltac:(lia)) as H3.
  pose proof (Z.div_mod (v / 256 / 256 / 256) 256 ltac:(lia)) as H4.
  pose proof (Z.mod_pos_bound v 256 ltac:(lia)) as B1.
  pose proof (Z.mod_pos_bound (v / 256) 256 ltac:(lia)) as B2.
  pose proof (Z.mod_pos_bound (v / 256 / 256) 256 ltac:(lia)) as B3.
  pose proof (Z.mod_pos_bound (v / 256 / 256 / 256) 256 ltac:(lia)) as B4.
  replace (v / 65536) with (v / 256 / 256) by (rewrite Z.div_div by lia; reflexivity).
  replace (v / 16777216) with (v / 256 / 256 / 256) by (rewrite !Z.div_div by lia; reflexivity).
  apply (Z.mod_unique v 4294967296 (v / 256 / 256 / 256 / 256)); [left; lia | lia].
Qed.

(* A 32-bit store, read back. *)
Lemma mload_mstore_same : forall m a v, mload (mstore m 4 a v) 40 a = u32 v.
Proof.
  intros m a v. unfold mload. change (40 =? 40) with true. cbv iota. cbn [mle]. unfold mbyte, mstore.
  replace ((a <=? a) && (a <? a + 4)) with true by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
  replace ((a <=? a + 1) && (a + 1 <? a + 4)) with true
    by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
  replace ((a <=? a + 1 + 1) && (a + 1 + 1 <? a + 4)) with true
    by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
  replace ((a <=? a + 1 + 1 + 1) && (a + 1 + 1 + 1 <? a + 4)) with true
    by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
  replace (a - a) with 0 by lia. replace (a + 1 - a) with 1 by lia.
  replace (a + 1 + 1 - a) with 2 by lia. replace (a + 1 + 1 + 1 - a) with 3 by lia.
  change (256 ^ 0) with 1. change (256 ^ 1) with 256. change (256 ^ 2) with 65536. change (256 ^ 3) with 16777216.
  rewrite Z.div_1_r. rewrite !Z.mod_mod by lia. rewrite Z.add_0_r.
  unfold u32, M32. exact (le4 v).
Qed.

(* A store that touches none of the four bytes read. *)
Lemma mload_mstore_other : forall m w a v b,
  b + 4 <= a \/ a + w <= b -> mload (mstore m w a v) 40 b = mload m 40 b.
Proof.
  intros m w a v b H. unfold mload. change (40 =? 40) with true. cbv iota. cbn [mle]. unfold mbyte, mstore.
  assert (E : forall x, b <= x < b + 4 -> (a <=? x) && (x <? a + w) = false).
  { intros x Hx. apply andb_false_iff. destruct H as [H | H]; [left; apply Z.leb_gt | right; apply Z.ltb_ge]; lia. }
  rewrite (E b) by lia. rewrite (E (b + 1)) by lia. rewrite (E (b + 1 + 1)) by lia.
  rewrite (E (b + 1 + 1 + 1)) by lia. reflexivity.
Qed.

(* A byte stored, read back. *)
Lemma mbyte_mstore1 : forall m a v, mbyte (mstore m 1 a v) a = v mod 256.
Proof.
  intros m a v. unfold mbyte, mstore.
  replace ((a <=? a) && (a <? a + 1)) with true
    by (symmetry; apply andb_true_intro; split; [apply Z.leb_le | apply Z.ltb_lt]; lia).
  replace (a - a) with 0 by lia. change (256 ^ 0) with 1. rewrite Z.div_1_r, Z.mod_mod by lia. reflexivity.
Qed.

Lemma mbyte_mstore_other : forall m w a v b, b < a \/ a + w <= b -> mbyte (mstore m w a v) b = mbyte m b.
Proof.
  intros m w a v b H. unfold mbyte, mstore.
  replace ((a <=? b) && (b <? a + w)) with false; [reflexivity |].
  symmetry. apply andb_false_iff. destruct H as [H | H]; [left; apply Z.leb_gt | right; apply Z.ltb_ge]; lia.
Qed.

(* ══ A RUN OF INSTRUCTIONS THAT ARE NOT CONTROL ════════════════════════ *)

Section Part.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

Definition plains_of (ps : list (nat * plain)) : list node := map (fun pi => NPlain (fst pi) (snd pi)) ps.

Fixpoint psteps (ps : list (nat * plain)) (s : cst) : option cst :=
  match ps with
  | [] => Some s
  | pi :: r => match pstep1 uo bo (snd pi) s with Some s' => psteps r s' | None => None end
  end.

(* A list that begins with instructions that are not control: either the run
   stops among them (out of fuel, or a trap), or it comes through them to the
   state `psteps` gives and goes on with the rest. Its events among them are
   at their bytes. *)
Lemma run_seg : forall ps rest f s tr o,
  run uo bo O f (plains_of ps ++ rest) s = (tr, o) ->
  ((forall q y, In (q, y) tr -> In q (map fst ps)) /\ (o = OFuel \/ o = OTrap))
  \/ exists s' f' tr1 tr2,
       psteps ps s = Some s' /\ (f' <= f)%nat /\ run uo bo O f' rest s' = (tr2, o)
       /\ tr = tr1 ++ tr2 /\ (forall q y, In (q, y) tr1 -> In q (map fst ps)).
Proof.
  induction ps as [|[p i] r IH]; intros rest f s tr o E.
  - right. exists s, f, [], tr. cbn [plains_of map app] in E.
    split; [reflexivity |]. split; [lia |]. split; [exact E |]. split; [reflexivity | intros q y []].
  - destruct f as [|f].
    + cbn [run] in E. injection E as <- <-. left. split; [intros q y [] | left; reflexivity].
    + change (plains_of ((p, i) :: r) ++ rest) with (NPlain p i :: (plains_of r ++ rest)) in E.
      cbn [run node_run] in E.
      destruct (pstep1 uo bo i s) as [s1|] eqn:E1.
      * destruct (run uo bo O f (plains_of r ++ rest) s1) as [t2 o2] eqn:E2. injection E as <- <-.
        destruct (IH rest f s1 t2 o2 E2) as [[Hin Ho] | (s' & f' & tr1 & tr2 & Hp & Hf & Hr & -> & Hin)].
        -- left. split; [| exact Ho]. intros q y [Hq | Hq].
           ++ injection Hq as <- _. left. reflexivity.
           ++ right. exact (Hin q y Hq).
        -- right. exists s', f', ((p, s) :: tr1), tr2. cbn [psteps snd]. rewrite E1.
           split; [exact Hp |]. split; [lia |]. split; [exact Hr |]. split; [reflexivity |].
           intros q y [Hq | Hq]; [injection Hq as <- _; left; reflexivity | right; exact (Hin q y Hq)].
      * injection E as <- <-. left. split; [| right; reflexivity].
        intros q y [Hq | []]. injection Hq as <- _. left. reflexivity.
Qed.

End Part.

(* ══ THE ROUTINE THAT PRINTS A LINE ════════════════════════════════════ *)

Section Print.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* The descriptor written to, and the constant address of the routine's area. *)
Variable fd park : Z.

Definition seg0 : list (nat * plain) := [(0%nat, QConst park); (4%nat, QSet 3)].
Definition seg1 : list (nat * plain) := [(10%nat, QGet 1); (12%nat, QUn 69)].
Definition seg2 : list (nat * plain) :=
  [(15%nat, QGet 3); (17%nat, QGet 0); (19%nat, QStore 54 0); (22%nat, QGet 3); (24%nat, QGet 1);
   (26%nat, QConst 65536); (30%nat, QGet 1); (32%nat, QConst 65536); (36%nat, QBin 73); (37%nat, QSelect);
   (38%nat, QStore 54 4); (41%nat, QConst fd); (43%nat, QGet 3); (45%nat, QConst 1);
   (47%nat, QConst (park + 16))].
Definition seg3 : list (nat * plain) := [(55%nat, QGet 3); (57%nat, QLoad 40 16); (60%nat, QTee 2); (62%nat, QUn 69)].
Definition seg4 : list (nat * plain) :=
  [(65%nat, QGet 0); (67%nat, QGet 2); (69%nat, QBin 106); (70%nat, QSet 0);
   (72%nat, QGet 1); (74%nat, QGet 2); (76%nat, QBin 107); (77%nat, QSet 1)].
Definition seg5 : list (nat * plain) :=
  [(83%nat, QGet 3); (85%nat, QConst 10); (87%nat, QStore 58 24); (90%nat, QGet 3);
   (92%nat, QConst (park + 24)); (96%nat, QStore 54 0); (99%nat, QGet 3); (101%nat, QConst 1);
   (103%nat, QStore 54 4); (106%nat, QConst fd); (108%nat, QGet 3); (110%nat, QConst 1);
   (112%nat, QConst (park + 16))].

Definition loop_body : list node :=
  plains_of seg1 ++ NBrIf 13 1 :: plains_of seg2 ++ NCall 51 0 4 1 :: NBrIf 53 1
    :: plains_of seg3 ++ NBrIf 63 1 :: plains_of seg4 ++ [NBr 79 0].

Definition print_tree : list node :=
  plains_of seg0 ++ NBlock 6 false [NLoop 8 false loop_body]
    :: plains_of seg5 ++ [NCall 116 0 4 1; NPlain 118 QDrop].

(* ── what the segments do to a state ── *)

Lemma seg1_steps : forall loc mem glo ev,
  psteps uo bo seg1 (mkC loc [] mem glo ev)
  = Some (mkC loc [if u32 (loc 1) =? 0 then 1 else 0] mem glo ev).
Proof. reflexivity. Qed.

Definition chunk (len : Z) : Z := if u32 (if u32 len <? u32 65536 then 1 else 0) =? 0 then 65536 else len.

Lemma seg2_steps : forall loc mem glo ev,
  psteps uo bo seg2 (mkC loc [] mem glo ev)
  = Some (mkC loc [park + 16; 1; loc 3; fd]
              (mstore (mstore mem 4 (u32 (loc 3) + 0) (loc 0)) 4 (u32 (loc 3) + 4) (chunk (loc 1))) glo ev).
Proof. reflexivity. Qed.

Lemma seg3_steps : forall loc mem glo ev,
  psteps uo bo seg3 (mkC loc [] mem glo ev)
  = Some (mkC (upd_loc loc 2 (mload mem 40 (u32 (loc 3) + 16)))
              [if u32 (mload mem 40 (u32 (loc 3) + 16)) =? 0 then 1 else 0] mem glo ev).
Proof. reflexivity. Qed.

Lemma seg4_steps : forall loc mem glo ev,
  psteps uo bo seg4 (mkC loc [] mem glo ev)
  = Some (mkC (upd_loc (upd_loc loc 0 ((u32 (loc 0) + u32 (loc 2)) mod M32)) 1
                       ((u32 (upd_loc loc 0 ((u32 (loc 0) + u32 (loc 2)) mod M32) 1)
                         - u32 (upd_loc loc 0 ((u32 (loc 0) + u32 (loc 2)) mod M32) 2)) mod M32))
              [] mem glo ev).
Proof. reflexivity. Qed.

Lemma seg5_steps : forall loc mem glo ev,
  psteps uo bo seg5 (mkC loc [] mem glo ev)
  = Some (mkC loc [park + 16; 1; loc 3; fd]
              (mstore (mstore (mstore mem 1 (u32 (loc 3) + 24) 10) 4 (u32 (loc 3) + 0) (park + 24))
                      4 (u32 (loc 3) + 4) 1) glo ev).
Proof. reflexivity. Qed.

(* ── what a call is handed ── *)

(* The area lies in the address space. *)
Hypothesis Hpark : 0 <= park /\ park + 28 <= M32.

(* The string the routine was called with: its address and its length. *)
Variable p0 l0 : Z.
Hypothesis Hstr : 0 <= p0 /\ 0 <= l0 /\ p0 + l0 <= M32.

(* In the loop: the stack is the four operands of the host's write, and the
   iovec at `park` names the bytes not yet written -- `rem` of them are left,
   they start `l0 - rem` past the string's address -- cut at 65536. *)
Definition slice_ok (y : cst) : Prop :=
  cstk y = [park + 16; 1; park; fd]
  /\ exists rem, 0 < rem <= l0
       /\ mload (cmem y) 40 park = p0 + (l0 - rem)
       /\ mload (cmem y) 40 (park + 4) = Z.min rem 65536.

(* After the loop: the iovec names the one byte at `park + 24`, a newline. *)
Definition newline_ok (y : cst) : Prop :=
  cstk y = [park + 16; 1; park; fd]
  /\ mload (cmem y) 40 park = park + 24
  /\ mload (cmem y) 40 (park + 4) = 1
  /\ mbyte (cmem y) (park + 24) = 10.

Definition Q (q : nat) (y : cst) : Prop := (q = 51%nat -> slice_ok y) /\ (q = 116%nat -> newline_ok y).

(* The host never counted more than it was handed: after a write in the loop
   that answered no error, the count at `park + 16` is at most the length the
   iovec named. *)
Definition host_ok (tr : trace) : Prop :=
  forall y, In (51%nat, y) tr -> u32 (oval O (cev y) 0%nat) = 0 ->
  mload (omem O (cev y)) 40 (park + 16) <= mload (cmem y) 40 (park + 4).

Lemma host_ok_app_r : forall a b, host_ok (a ++ b) -> host_ok b.
Proof. intros a b H y Hy. apply H. apply in_or_app. right. exact Hy. Qed.

Lemma host_ok_cons : forall e b, host_ok (e :: b) -> host_ok b.
Proof. intros e b H y Hy. apply H. right. exact Hy. Qed.

Lemma Q_other : forall q y, q <> 51%nat -> q <> 116%nat -> Q q y.
Proof. intros q y H1 H2. split; intro E; [exact (False_ind _ (H1 E)) | exact (False_ind _ (H2 E))]. Qed.

(* The locals at the head of the loop: the area's address, what is left, and
   where it starts. *)
Definition inv3 (loc : Z -> Z) : Prop :=
  loc 3 = park /\ 0 <= u32 (loc 1) <= l0 /\ u32 (loc 0) = u32 (p0 + (l0 - u32 (loc 1))).

(* How the body of the loop may end: by a branch to the loop with the locals
   as the head wants them, or by a branch out with the area's address kept.
   It never falls through and never returns. *)
Definition bpost (ob : outcome) : Prop :=
  match ob with
  | OBr 0%nat s' => inv3 (cloc s')
  | OBr (S _) s' => cloc s' 3 = park
  | ONext _ => False
  | ORet _ => False
  | _ => True
  end.

Definition G (post : outcome -> Prop) (t : trace) (ob : outcome) : Prop :=
  (forall q y, In (q, y) t -> Q q y) /\ post ob.

Lemma G_app : forall post a b ob, (forall q y, In (q, y) a -> Q q y) -> G post b ob -> G post (a ++ b) ob.
Proof.
  intros post a b ob Ha [Hb Hp]. split; [| exact Hp]. intros q y Hy. apply in_app_or in Hy.
  destruct Hy as [Hy | Hy]; [exact (Ha q y Hy) | exact (Hb q y Hy)].
Qed.

Lemma G_cons : forall post q0 y0 b ob, Q q0 y0 -> G post b ob -> G post ((q0, y0) :: b) ob.
Proof.
  intros post q0 y0 b ob H0 [Hb Hp]. split; [| exact Hp]. intros q y [Hy | Hy].
  - injection Hy as <- <-. exact H0.
  - exact (Hb q y Hy).
Qed.

Lemma with_stk_mk : forall loc st mem glo ev st',
  with_stk (mkC loc st mem glo ev) st' = mkC loc st' mem glo ev.
Proof. reflexivity. Qed.

Lemma u32_park : u32 park = park.
Proof. unfold u32. apply Z.mod_small. unfold M32 in *. lia. Qed.

(* Events of a segment are at its bytes, and no call is among them. *)
Ltac seg_Q Hin :=
  let q := fresh "q" in let y := fresh "y" in let Hy := fresh "Hy" in
  intros q y Hy; specialize (Hin q y Hy); cbv in Hin;
  repeat (destruct Hin as [<- | Hin]; [apply Q_other; discriminate |]); destruct Hin.

Lemma chunk_min : forall len, 0 < u32 len -> u32 (chunk len) = Z.min (u32 len) 65536.
Proof.
  intros len Hl. unfold chunk. change (u32 65536) with 65536.
  pose proof (Z.mod_pos_bound len M32 ltac:(unfold M32; lia)) as Hb. fold (u32 len) in Hb.
  destruct (u32 len <? 65536) eqn:E.
  - apply Z.ltb_lt in E. change (u32 1 =? 0) with false. cbv iota. rewrite Z.min_l by lia. reflexivity.
  - apply Z.ltb_ge in E. change (u32 0 =? 0) with true. cbv iota. change (u32 65536) with 65536.
    rewrite Z.min_r by lia. reflexivity.
Qed.

Lemma body_ok : forall f loc mem glo ev t ob,
  run uo bo O f loop_body (mkC loc [] mem glo ev) = (t, ob) ->
  inv3 loc -> host_ok t -> G bpost t ob.
Proof.
  intros f loc mem glo ev t ob E (H3 & Hrem & Hptr) Hhost. unfold loop_body in E.
  (* local.get 1; i32.eqz *)
  destruct (run_seg uo bo O seg1 _ f _ t ob E) as [[Hin Ho] | (s1 & f1 & ta & tb & Hp & _ & Hr & -> & Hin)].
  { split; [seg_Q Hin | destruct Ho as [-> | ->]; exact I]. }
  rewrite seg1_steps in Hp. injection Hp as <-.
  apply G_app; [seg_Q Hin |]. clear Hin. apply host_ok_app_r in Hhost.
  (* br_if 1: nothing left *)
  destruct f1 as [|f1]; [cbn [run] in Hr; injection Hr as <- <-; split; [intros q y [] | exact I] |].
  cbn [run node_run cstk] in Hr.
  destruct (u32 (loc 1) =? 0) eqn:Ez.
  { change (u32 1 =? 0) with false in Hr. cbv iota in Hr. injection Hr as <- <-.
    apply G_cons; [apply Q_other; discriminate |]. split; [intros q y [] | exact H3]. }
  change (u32 0 =? 0) with true in Hr. cbv iota in Hr. cbn [with_stk cloc cstk cmem cglo cev] in Hr.
  destruct (run uo bo O f1 _ _) as [t2 o2] eqn:E2 in Hr. injection Hr as <- <-.
  rewrite with_stk_mk in E2.
  apply G_cons; [apply Q_other; discriminate |]. apply host_ok_cons in Hhost.
  apply Z.eqb_neq in Ez.
  (* the iovec, and the operands of the write *)
  destruct (run_seg uo bo O seg2 _ f1 _ t2 o2 E2) as [[Hin Ho] | (s2 & f2 & tc & td & Hp & _ & Hr & -> & Hin)].
  { split; [seg_Q Hin | destruct Ho as [-> | ->]; exact I]. }
  rewrite seg2_steps in Hp. injection Hp as <-.
  apply G_app; [seg_Q Hin |]. clear Hin. apply host_ok_app_r in Hhost.
  rewrite H3, u32_park, Z.add_0_r in Hr.
  (* the call *)
  destruct f2 as [|f2]; [cbn [run] in Hr; injection Hr as <- <-; split; [intros q y [] | exact I] |].
  cbn [run node_run cstk length Nat.leb cloc cmem cglo cev skipn app] in Hr.
  destruct (run uo bo O f2 _ _) as [t3 o3] eqn:E3 in Hr. injection Hr as <- <-.
  set (mem2 := mstore (mstore mem 4 park (loc 0)) 4 (park + 4) (chunk (loc 1))) in *.
  assert (Hq : mload mem2 40 park = p0 + (l0 - u32 (loc 1))).
  { unfold mem2. rewrite mload_mstore_other by lia. rewrite mload_mstore_same, Hptr.
    unfold u32 at 1. apply Z.mod_small. unfold M32 in *. lia. }
  assert (Hm : mload mem2 40 (park + 4) = Z.min (u32 (loc 1)) 65536).
  { unfold mem2. rewrite mload_mstore_same. apply chunk_min. lia. }
  pose proof (Hhost _ (or_introl eq_refl)) as Hh. cbn [cev cmem] in Hh. rewrite Hm in Hh.
  apply G_cons.
  { split; [intros _ | intro Hx; discriminate Hx]. split; [reflexivity |].
    exists (u32 (loc 1)). cbn [cmem]. split; [lia |]. split; [exact Hq | exact Hm]. }
  clear Hhost.
  (* br_if 1: the host answered an error *)
  cbn [results map seq app] in E3.
  destruct f2 as [|f2]; [cbn [run] in E3; injection E3 as <- <-; split; [intros q y [] | exact I] |].
  cbn [run node_run cstk] in E3.
  destruct (u32 (oval O ev 0%nat) =? 0) eqn:Eerr.
  2: { cbv iota in E3. injection E3 as <- <-. apply G_cons; [apply Q_other; discriminate |].
       split; [intros q y [] | exact H3]. }
  cbv iota in E3.
  destruct (run uo bo O f2 _ _) as [t4 o4] eqn:E4 in E3. injection E3 as <- <-.
  rewrite with_stk_mk in E4.
  apply G_cons; [apply Q_other; discriminate |].
  apply Z.eqb_eq in Eerr. specialize (Hh Eerr).
  (* the count the host left *)
  destruct (run_seg uo bo O seg3 _ f2 _ t4 o4 E4) as [[Hin Ho] | (s3 & f3 & te & tf & Hp & _ & Hr & -> & Hin)].
  { split; [seg_Q Hin | destruct Ho as [-> | ->]; exact I]. }
  rewrite seg3_steps in Hp. injection Hp as <-.
  apply G_app; [seg_Q Hin |]. clear Hin.
  rewrite H3, u32_park in Hr.
  set (n := mload (omem O ev) 40 (park + 16)) in *.
  pose proof (mload32_range (omem O ev) (park + 16)) as Hn. fold n in Hn.
  (* br_if 1: the host wrote nothing *)
  destruct f3 as [|f3]; [cbn [run] in Hr; injection Hr as <- <-; split; [intros q y [] | exact I] |].
  cbn [run node_run cstk] in Hr.
  destruct (u32 n =? 0) eqn:En.
  { change (u32 1 =? 0) with false in Hr. cbv iota in Hr. injection Hr as <- <-.
    apply G_cons; [apply Q_other; discriminate |]. split; [intros q y [] | exact H3]. }
  change (u32 0 =? 0) with true in Hr. cbv iota in Hr. cbn [with_stk cloc cstk cmem cglo cev] in Hr.
  destruct (run uo bo O f3 _ _) as [t5 o5] eqn:E5 in Hr. injection Hr as <- <-.
  rewrite with_stk_mk in E5.
  apply G_cons; [apply Q_other; discriminate |].
  apply Z.eqb_neq in En.
  (* the address and what is left, moved on by the count *)
  destruct (run_seg uo bo O seg4 _ f3 _ t5 o5 E5) as [[Hin Ho] | (s4 & f4 & tg & th & Hp & _ & Hr & -> & Hin)].
  { split; [seg_Q Hin | destruct Ho as [-> | ->]; exact I]. }
  rewrite seg4_steps in Hp. injection Hp as <-.
  apply G_app; [seg_Q Hin |]. clear Hin.
  (* br 0 *)
  destruct f4 as [|f4]; [cbn [run] in Hr; injection Hr as <- <-; split; [intros q y [] | exact I] |].
  cbn [run node_run] in Hr. injection Hr as <- <-.
  apply G_cons; [apply Q_other; discriminate |]. split; [intros q y [] |].
  cbn [bpost cloc]. unfold inv3, upd_loc.
  change (1 =? 3) with false. change (0 =? 3) with false. change (2 =? 3) with false.
  change (1 =? 1) with true. change (0 =? 1) with false. change (2 =? 1) with false.
  change (1 =? 0) with false. change (0 =? 0) with true. change (2 =? 0) with false.
  change (0 =? 2) with false. change (2 =? 2) with true. cbv iota.
  assert (Un : u32 n = n) by (unfold u32; apply Z.mod_small; lia).
  rewrite Un in En |- *.
  assert (Hle : n <= u32 (loc 1)) by lia.
  split; [exact H3 |].
  assert (Enew : u32 ((u32 (loc 1) - n) mod M32) = u32 (loc 1) - n).
  { unfold u32 at 1. rewrite Z.mod_mod by (unfold M32; lia). apply Z.mod_small. unfold M32 in *.
    pose proof (Z.mod_pos_bound (loc 1) 4294967296 ltac:(lia)) as Hb. unfold u32, M32 in *. lia. }
  rewrite Enew. split; [lia |].
  unfold u32 at 1. rewrite Z.mod_mod by (unfold M32; lia).
  rewrite Hptr. unfold u32. rewrite Z.add_mod_idemp_l by (unfold M32; lia).
  f_equal. lia.
Qed.

(* A list of one instruction ends as the instruction does (or, having come
   through it, with the fuel spent). *)
Lemma run_one : forall f n s tr o,
  run uo bo O (S f) [n] s = (tr, o) ->
  exists o1, node_run uo bo O (run uo bo O f) n s = (tr, o1)
             /\ (o = o1 \/ exists s', o1 = ONext s' /\ (o = ONext s' \/ o = OFuel)).
Proof.
  intros f n s tr o E. cbn [run] in E.
  destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1].
  destruct o1 as [s1 | l s1 | s1 | |]; try (injection E as <- <-; eexists; split; [reflexivity | left; reflexivity]).
  destruct f as [|f]; cbn [run] in E; injection E as <- <-; rewrite app_nil_r;
    (eexists; split; [reflexivity |]; right; exists s1; split; [reflexivity |]);
    [right; reflexivity | left; reflexivity].
Qed.

(* How the loop may end: with the area's address kept. *)
Definition lpost (o : outcome) : Prop := forall s', outst o s' -> cloc s' 3 = park.

Lemma loop_ok : forall f loc mem glo ev tr o,
  run uo bo O f [NLoop 8 false loop_body] (mkC loc [] mem glo ev) = (tr, o) ->
  inv3 loc -> host_ok tr -> G lpost tr o.
Proof.
  induction f as [|f IH]; intros loc mem glo ev tr o E Hinv Hhost.
  - cbn [run] in E. injection E as <- <-. split; [intros q y [] | intros s' []].
  - destruct (run_one f _ _ tr o E) as (o1 & Hn & Ho). clear E.
    cbn [node_run cstk] in Hn. rewrite with_stk_mk in Hn.
    destruct (run uo bo O f loop_body _) as [t ob] eqn:Eb in Hn.
    destruct ob as [s1 | [|l] s1 | s1 | |].
    + (* the body does not fall through *)
      cbn [leave] in Hn. injection Hn as <- <-.
      destruct (body_ok f loc mem glo ev t _ Eb Hinv (fun y Hy => Hhost y (or_intror Hy))) as [_ []].
    + (* a branch to the loop: its body again *)
      destruct s1 as [loc1 stk1 mem1 glo1 ev1]. rewrite with_stk_mk in Hn.
      destruct (run uo bo O f [NLoop 8 false loop_body] _) as [t' o'] eqn:E' in Hn. injection Hn as <- <-.
      destruct (body_ok f loc mem glo ev t _ Eb Hinv
                  (fun y Hy => Hhost y (or_intror (in_or_app _ _ _ (or_introl Hy))))) as [Qt Hi].
      cbn [bpost cloc] in Hi.
      destruct (IH loc1 mem1 glo1 ev1 t' o' E' Hi
                  (fun y Hy => Hhost y (or_intror (in_or_app _ _ _ (or_intror Hy))))) as [Qt' Hl].
      apply G_cons; [apply Q_other; discriminate |]. apply G_app; [exact Qt |]. split; [exact Qt' |].
      destruct Ho as [-> | (s' & -> & [-> | ->])]; [exact Hl | exact Hl | intros s2 []].
    + (* a branch out *)
      cbn [leave] in Hn. injection Hn as <- <-.
      destruct (body_ok f loc mem glo ev t _ Eb Hinv (fun y Hy => Hhost y (or_intror Hy))) as [Qt Hi].
      cbn [bpost] in Hi.
      apply G_cons; [apply Q_other; discriminate |]. split; [exact Qt |].
      destruct Ho as [-> | (s' & Ex & _)]; [| discriminate Ex].
      intros s2 Hs2. cbn [outst] in Hs2. subst s2. exact Hi.
    + cbn [leave] in Hn. injection Hn as <- <-.
      destruct (body_ok f loc mem glo ev t _ Eb Hinv (fun y Hy => Hhost y (or_intror Hy))) as [_ []].
    + cbn [leave] in Hn. injection Hn as <- <-.
      destruct (body_ok f loc mem glo ev t _ Eb Hinv (fun y Hy => Hhost y (or_intror Hy))) as [Qt _].
      apply G_cons; [apply Q_other; discriminate |]. split; [exact Qt |].
      destruct Ho as [-> | (s' & Ex & _)]; [intros s2 [] | discriminate Ex].
    + cbn [leave] in Hn. injection Hn as <- <-.
      destruct (body_ok f loc mem glo ev t _ Eb Hinv (fun y Hy => Hhost y (or_intror Hy))) as [Qt _].
      apply G_cons; [apply Q_other; discriminate |]. split; [exact Qt |].
      destruct Ho as [-> | (s' & Ex & _)]; [intros s2 [] | discriminate Ex].
Qed.

Lemma seg0_steps : forall loc mem glo ev,
  psteps uo bo seg0 (mkC loc [] mem glo ev) = Some (mkC (upd_loc loc 3 park) [] mem glo ev).
Proof. reflexivity. Qed.

(* Leaving the block that holds the loop: on its (empty) stack, whichever way
   the loop was left. *)
Lemma leave_next : forall ol sA,
  leave false [] ol = ONext sA -> exists s1, outst ol s1 /\ sA = with_stk s1 [].
Proof.
  intros ol sA H. destruct ol as [s1 | [|l] s1 | s1 | |]; cbn [leave] in H; try discriminate H;
    unfold leave_at in H; cbn [arity Nat.leb firstn app] in H; injection H as <-;
    exists s1; split; reflexivity.
Qed.

(* In EVERY run of the routine -- any fuel, any answers of the host that never
   count more than they were handed -- what stands at a call of the loop is a
   slice of the string the routine was called with, starting where the bytes
   not yet written start; and what stands at the last call is the newline. *)
Theorem print_hands : forall f s tr o,
  run uo bo O f print_tree s = (tr, o) ->
  cstk s = [] -> u32 (cloc s 0) = p0 -> u32 (cloc s 1) = l0 ->
  host_ok tr ->
  forall q y, In (q, y) tr -> Q q y.
Proof.
  intros f [loc stk mem glo ev] tr o E Hs H0 H1 Hhost. cbn [cstk cloc] in Hs, H0, H1. subst stk.
  enough (HG : G (fun _ => True) tr o) by exact (proj1 HG).
  unfold print_tree in E.
  destruct (run_seg uo bo O seg0 _ f _ tr o E) as [[Hin Ho] | (s0 & f0 & ta & tb & Hp & _ & Hr & -> & Hin)].
  { split; [seg_Q Hin | exact I]. }
  rewrite seg0_steps in Hp. injection Hp as <-.
  apply G_app; [seg_Q Hin |]. clear Hin. apply host_ok_app_r in Hhost.
  destruct f0 as [|f0]; [cbn [run] in Hr; injection Hr as <- <-; split; [intros q y [] | exact I] |].
  cbn [run node_run cstk] in Hr. rewrite with_stk_mk in Hr.
  destruct (run uo bo O f0 [NLoop 8 false loop_body] _) as [tl ol] eqn:El in Hr.
  assert (Hinv : inv3 (upd_loc loc 3 park)).
  { unfold inv3, upd_loc. change (3 =? 3) with true. change (3 =? 1) with false. change (3 =? 0) with false.
    cbv iota. rewrite H0, H1. split; [reflexivity |]. split; [lia |].
    replace (p0 + (l0 - l0)) with p0 by lia. rewrite <- H0. unfold u32. rewrite Z.mod_mod by (unfold M32; lia).
    reflexivity. }
  destruct (leave false [] ol) as [sA | lb sA | sA | |] eqn:Elv.
  2-5: injection Hr as <- <-;
       (destruct (loop_ok f0 _ mem glo ev tl ol El Hinv (fun y Hy => Hhost y (or_intror Hy))) as [Ql _]);
       apply G_cons; [apply Q_other; discriminate |]; split; [exact Ql | exact I].
  destruct (run uo bo O f0 _ sA) as [t2 o2] eqn:E2 in Hr. injection Hr as <- <-.
  destruct (loop_ok f0 _ mem glo ev tl ol El Hinv
              (fun y Hy => Hhost y (or_intror (in_or_app _ _ _ (or_introl Hy))))) as [Ql Hl].
  apply G_cons; [apply Q_other; discriminate |]. apply G_app; [exact Ql |].
  destruct (leave_next ol sA Elv) as (s1 & Hs1 & ->). specialize (Hl s1 Hs1).
  destruct s1 as [loc1 stk1 mem1 glo1 ev1]. cbn [cloc] in Hl. rewrite with_stk_mk in E2.
  (* the newline *)
  destruct (run_seg uo bo O seg5 _ f0 _ t2 o2 E2) as [[Hin Ho] | (s5 & f5 & tc & td & Hp & _ & Hr & -> & Hin)].
  { split; [seg_Q Hin | exact I]. }
  rewrite seg5_steps in Hp. injection Hp as <-.
  apply G_app; [seg_Q Hin |]. clear Hin.
  rewrite Hl, u32_park, Z.add_0_r in Hr.
  destruct f5 as [|f5]; [cbn [run] in Hr; injection Hr as <- <-; split; [intros q y [] | exact I] |].
  cbn [run node_run cstk length Nat.leb cloc cmem cglo cev skipn app] in Hr.
  destruct (run uo bo O f5 _ _) as [t6 o6] eqn:E6 in Hr. injection Hr as <- <-.
  apply G_cons.
  { split; [intro Hx; discriminate Hx | intros _]. split; [reflexivity |]. cbn [cmem].
    split; [| split].
    - rewrite mload_mstore_other by lia. rewrite mload_mstore_same.
      unfold u32. apply Z.mod_small. unfold M32 in *. lia.
    - rewrite mload_mstore_same. reflexivity.
    - rewrite mbyte_mstore_other by lia. rewrite mbyte_mstore_other by lia. rewrite mbyte_mstore1. reflexivity. }
  (* drop *)
  change [NPlain 118 QDrop] with (plains_of [(118%nat, QDrop)] ++ []) in E6.
  destruct (run_seg uo bo O [(118%nat, QDrop)] _ f5 _ t6 o6 E6) as [[Hin Ho] | (s6 & f6 & te & tf & _ & _ & Hr & -> & Hin)].
  { split; [seg_Q Hin | exact I]. }
  apply G_app; [seg_Q Hin |].
  destruct f6 as [|f6]; cbn [run] in Hr; injection Hr as <- <-; split; try exact I; intros q y [].
Qed.

End Print.

Print Assumptions print_hands.

(* ══ OF A MODULE'S OWN FUNCTION ════════════════════════════════════════ *)

(* Function `f` of the module IS the routine, for the descriptor `fd` and the
   area at `park`: the tree the kernel reads from the module's own bytes for
   that index (GuardFunction.v's `module_tree`) is `print_tree fd park`, and
   the area lies in the address space. *)
Definition module_prints (wasm : list Z) (f fd park : Z) : Prop :=
  module_tree wasm f = Some (print_tree fd park) /\ 0 <= park /\ park + 28 <= M32.

(* Of such a function: in every run of its tree from a state with an empty
   stack, whose first two locals name a string that lies in the address space,
   under any answers of the host that never count more than they were handed:
   at every call in the loop the iovec names a slice of that string, starting
   where the bytes not yet written start, of at most 65536 bytes; and at the
   last call it names the newline. *)
Theorem module_print_hands : forall wasm f fd park,
  module_prints wasm f fd park ->
  forall tree, module_tree wasm f = Some tree ->
  forall uo bo O fuel s tr o,
    run uo bo O fuel tree s = (tr, o) ->
    cstk s = [] ->
    u32 (cloc s 0) + u32 (cloc s 1) <= M32 ->
    host_ok O park tr ->
    forall q y, In (q, y) tr -> Q fd park (u32 (cloc s 0)) (u32 (cloc s 1)) q y.
Proof.
  intros wasm f fd park [Ht Hp] tree Ht' uo bo O fuel s tr o E Hs Hstr Hhost.
  rewrite Ht in Ht'. injection Ht' as <-.
  pose proof (Z.mod_pos_bound (cloc s 0) M32 ltac:(unfold M32; lia)) as B0.
  pose proof (Z.mod_pos_bound (cloc s 1) M32 ltac:(unfold M32; lia)) as B1.
  fold (u32 (cloc s 0)) in B0. fold (u32 (cloc s 1)) in B1.
  apply (print_hands uo bo O fd park Hp (u32 (cloc s 0)) (u32 (cloc s 1)) ltac:(lia) fuel s tr o E Hs eq_refl eq_refl Hhost).
Qed.

Print Assumptions module_print_hands.

(* ══ WHICH FUNCTIONS OF A MODULE ARE THE ROUTINE: ONE COMPUTATION ══════ *)

Definition plain_eqb (a b : plain) : bool :=
  match a, b with
  | QNop, QNop => true
  | QGet x, QGet y => x =? y
  | QSet x, QSet y => x =? y
  | QTee x, QTee y => x =? y
  | QGGet x, QGGet y => x =? y
  | QGSet x, QGSet y => x =? y
  | QConst x, QConst y => x =? y
  | QFConst x, QFConst y => x =? y
  | QUn x, QUn y => x =? y
  | QBin x, QBin y => x =? y
  | QLoad o1 f1, QLoad o2 f2 => (o1 =? o2) && (f1 =? f2)
  | QStore o1 f1, QStore o2 f2 => (o1 =? o2) && (f1 =? f2)
  | QDrop, QDrop => true
  | QSelect, QSelect => true
  | QCopy, QCopy => true
  | QFill, QFill => true
  | _, _ => false
  end.

Lemma plain_eqb_eq : forall a b, plain_eqb a b = true -> a = b.
Proof.
  intros a b H. destruct a, b; cbn [plain_eqb] in H; try discriminate H; try reflexivity;
    try (apply Z.eqb_eq in H; subst; reflexivity);
    (apply andb_prop in H; destruct H as [H1 H2]; apply Z.eqb_eq in H1; apply Z.eqb_eq in H2; subst; reflexivity).
Qed.

Fixpoint nats_eqb (l1 l2 : list nat) : bool :=
  match l1, l2 with
  | [], [] => true
  | x :: r1, y :: r2 => Nat.eqb x y && nats_eqb r1 r2
  | _, _ => false
  end.

Lemma nats_eqb_eq : forall l1 l2, nats_eqb l1 l2 = true -> l1 = l2.
Proof.
  induction l1 as [|x r IH]; intros [|y r2] H; cbn [nats_eqb] in H; try discriminate H; [reflexivity |].
  apply andb_prop in H. destruct H as [H1 H2]. apply Nat.eqb_eq in H1. subst y. rewrite (IH r2 H2). reflexivity.
Qed.

(* Two trees the same, instruction by instruction and byte by byte. (By the
   tree's own structure: a comparison that went by a number of steps had the
   kernel unfold that number when it compared two statements about it.) *)
Fixpoint node_eqb (a b : node) {struct a} : bool :=
  let leq := (fix leq (l1 l2 : list node) {struct l1} : bool :=
                match l1, l2 with
                | [], [] => true
                | x :: r1, y :: r2 => node_eqb x y && leq r1 r2
                | _, _ => false
                end) in
  match a, b with
  | NPlain p i, NPlain q j => Nat.eqb p q && plain_eqb i j
  | NBlock p r body, NBlock q r' body' => Nat.eqb p q && Bool.eqb r r' && leq body body'
  | NLoop p r body, NLoop q r' body' => Nat.eqb p q && Bool.eqb r r' && leq body body'
  | NIf p r h t e, NIf q r' h' t' e' =>
      Nat.eqb p q && Bool.eqb r r' && Bool.eqb h h' && leq t t' && leq e e'
  | NBr p l, NBr q l' => Nat.eqb p q && Nat.eqb l l'
  | NBrIf p l, NBrIf q l' => Nat.eqb p q && Nat.eqb l l'
  | NBrTable p ls d, NBrTable q ls' d' => Nat.eqb p q && nats_eqb ls ls' && Nat.eqb d d'
  | NReturn p, NReturn q => Nat.eqb p q
  | NUnreachable p, NUnreachable q => Nat.eqb p q
  | NCall p x np nr, NCall q x' np' nr' => Nat.eqb p q && (x =? x') && Nat.eqb np np' && Nat.eqb nr nr'
  | NOther p np nr wm, NOther q np' nr' wm' =>
      Nat.eqb p q && Nat.eqb np np' && Nat.eqb nr nr' && Bool.eqb wm wm'
  | _, _ => false
  end.

Fixpoint nsize (a : node) : nat :=
  let ls := (fix ls (l : list node) : nat :=
               match l with
               | [] => O
               | x :: r => (nsize x + ls r)%nat
               end) in
  match a with
  | NBlock _ _ body => S (ls body)
  | NLoop _ _ body => S (ls body)
  | NIf _ _ _ t e => S (ls t + ls e)
  | _ => 1%nat
  end.

Lemma node_eqb_sized : forall n a b, (nsize a <= n)%nat -> node_eqb a b = true -> a = b.
Proof.
  induction n as [|n IH]; intros a b Hn H.
  - destruct a; cbn [nsize] in Hn; lia.
  - assert (IHl : forall l1 l2,
              ((fix ls (l : list node) : nat :=
                  match l with
                  | [] => O
                  | x :: r => (nsize x + ls r)%nat
                  end) l1 <= n)%nat ->
              (fix leq (l1 l2 : list node) {struct l1} : bool :=
                 match l1, l2 with
                 | [], [] => true
                 | x :: r1, y :: r2 => node_eqb x y && leq r1 r2
                 | _, _ => false
                 end) l1 l2 = true -> l1 = l2).
    { induction l1 as [|x r IHr]; intros [|y r2] Hs Hl; try discriminate Hl; [reflexivity |].
      apply andb_prop in Hl. destruct Hl as [H1 H2].
      rewrite (IH x y ltac:(lia) H1), (IHr r2 ltac:(lia) H2). reflexivity. }
    destruct a, b; cbn [node_eqb] in H; try discriminate H; cbn [nsize] in Hn;
      repeat match type of H with
             | (_ && _) = true => let H' := fresh "H" in apply andb_prop in H; destruct H as [H H']
             end;
      repeat match goal with
             | E : Nat.eqb _ _ = true |- _ => apply Nat.eqb_eq in E; subst
             | E : Bool.eqb _ _ = true |- _ => apply Bool.eqb_prop in E; subst
             | E : (_ =? _) = true |- _ => apply Z.eqb_eq in E; subst
             | E : plain_eqb _ _ = true |- _ => apply plain_eqb_eq in E; subst
             | E : nats_eqb _ _ = true |- _ => apply nats_eqb_eq in E; subst
             | E : _ = true |- _ => apply IHl in E; [subst | lia]
             end; reflexivity.
Qed.

Lemma node_eqb_eq : forall a b, node_eqb a b = true -> a = b.
Proof. intros a b H. exact (node_eqb_sized (nsize a) a b (le_n _) H). Qed.

Definition tree_eqb (t1 t2 : list node) : bool := node_eqb (NBlock 0 false t1) (NBlock 0 false t2).

Lemma tree_eqb_eq : forall t1 t2, tree_eqb t1 t2 = true -> t1 = t2.
Proof.
  intros t1 t2 H.
  assert (E : NBlock 0 false t1 = NBlock 0 false t2)
    by exact (node_eqb_eq (NBlock 0 false t1) (NBlock 0 false t2) H).
  injection E as E. exact E.
Qed.

(* A candidate: a function, the descriptor, the area's address. *)
Definition cand : Type := (Z * Z * Z)%type.

Definition prints_one (MT : list (Z * list node)) (c : cand) : bool :=
  let '(f, fd, park) := c in
  match tab MT f with
  | Some t => tree_eqb t (print_tree fd park) && (0 <=? park) && (park + 28 <=? M32)
  | None => false
  end.

(* The module's trees are made once, and each candidate is looked up in them. *)
Definition prints_all (wasm : list Z) (cs : list cand) : list (cand * bool) :=
  let MT := module_trees wasm in map (fun c => (c, prints_one MT c)) cs.

Theorem prints_all_sound : forall wasm cs f fd park,
  In ((f, fd, park), true) (prints_all wasm cs) -> module_prints wasm f fd park.
Proof.
  intros wasm cs f fd park H. unfold prints_all in H. cbv zeta in H.
  apply in_map_iff in H. destruct H as (c & E & _). injection E as -> E. unfold prints_one in E.
  destruct (tab (module_trees wasm) f) as [t|] eqn:Et; [| discriminate E].
  apply andb_prop in E. destruct E as [E E2]. apply andb_prop in E. destruct E as [E0 E1].
  apply tree_eqb_eq in E0. subst t. apply Z.leb_le in E1. apply Z.leb_le in E2.
  split; [| split; assumption].
  exact (module_trees_sound wasm f _ (tab_in (module_trees wasm) f _ Et)).
Qed.

Print Assumptions prints_all_sound.

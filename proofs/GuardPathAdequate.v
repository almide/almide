(* Almide trust spine — what a judged access means against a run of the
   function as WebAssembly runs it.

   GuardPath.v's theorems are about its own machine (`qrun`) run over a
   path's instructions. GuardWasmRef.v runs a function body as a tree, the
   way the specification does. This file ties the two for a path read off
   the TREE:

     `walk`       from the list of the tree headed by the path's first
                  instruction to the access at byte `p`: the instructions
                  GuardPath.v's machine is to run (the same ones `pdec`
                  reads off the bytes; that the two readings agree for a
                  given path is a computation, asked per path);
     `walk_sim`   every event at `p` of a run of that list is the end of a
                  run of GuardPath.v's machine over those instructions, in
                  surroundings made from the run itself: the memory under a
                  number is the memory the run had then, an allocation's
                  result is what that call left;
     `adequate`   so a path's statement, once proved, is about every run of
                  the function: each time control stands at the access, the
                  range lies in the block named.

   This first version reads paths made of: instructions that are not
   control, `br_if` (passed), a call of the allocator, a call of another
   function when the rule passes calls, a block entered, an `if` entered by
   either arm, and an arm that ends in `unreachable` (passed). A block that
   closes before the access, a loop, and an `if` whose arms only compute are
   not read yet (`walk` answers `WBad`, and nothing is claimed of that
   path).

   Not here: that the tree is the function's (`parse_body` of its bytes),
   which the statement about a path says by computing it; the heap model
   (GuardPath.v lists it); and what GuardWasmRef.v lists as not modelled. *)

From Stdlib Require Import ZArith List Lia Bool PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardPathHist GuardWasmRef.
Import ListNotations.
Open Scope Z_scope.

(* ══ THE PATH, READ OFF THE TREE ═══════════════════════════════════════ *)

(* An instruction that is not control, on the way. *)
Definition pins (i : plain) (acc : list pin) : list pin :=
  match i with
  | QNop => acc
  | QGet x => PGet x :: acc
  | QSet x => PSet x :: acc
  | QTee x => PTee x :: acc
  | QGGet g => PGlobal g :: acc
  | QGSet _ => PGSet :: acc
  | QConst z => PConst z :: acc
  | QUn op => PUn (uop_of op) :: acc
  | QBin op => PBin (bop_of op) :: acc
  | QLoad op off => PLoad op off :: acc
  | QStore _ _ => PStore :: acc
  | QDrop => PDrop :: acc
  | QSelect => PSelect :: acc
  | QCopy => PBulk :: acc
  | QFill => PBulk :: acc
  end.

(* The access a path ends in. *)
Definition last_of (i : plain) : option fin :=
  match i with
  | QLoad op off => match width op with Some w => Some (FLoad off w) | None => None end
  | QStore op off => match width op with Some w => Some (FStore off w) | None => None end
  | QCopy => Some FCopy
  | QFill => Some FFill
  | _ => None
  end.

(* An arm that cannot fall through: instructions that are not control and
   calls, then `unreachable`. *)
Fixpoint abort_arm (ns : list node) : bool :=
  match ns with
  | [] => false
  | n :: r =>
      match n with
      | NUnreachable _ => match r with [] => true | _ :: _ => false end
      | NPlain _ _ => abort_arm r
      | NCall _ _ _ _ => abort_arm r
      | _ => false
      end
  end.

Definition has (p : nat) (ns : list node) : bool := existsb (Nat.eqb p) (poss ns).

Lemma has_in : forall p ns, has p ns = true -> In p (poss ns).
Proof.
  intros p ns H. unfold has in H. apply existsb_exists in H.
  destruct H as (q & Hq & E). apply Nat.eqb_eq in E. subst q. exact Hq.
Qed.

Lemma has_not : forall p ns, has p ns = false -> ~ In p (poss ns).
Proof.
  intros p ns H Hin. unfold has in H.
  assert (E : existsb (Nat.eqb p) (poss ns) = true).
  { apply existsb_exists. exists p. split; [exact Hin | apply Nat.eqb_refl]. }
  rewrite E in H. discriminate H.
Qed.

Inductive wres : Type :=
  | WFound (ws : list pin) (f : fin)   (* the access is here: the path's instructions, and it *)
  | WCont (acc : list pin)             (* the list is passed, the access not in it *)
  | WBad.

Section Walk.

(* `calls`: the rule passes calls of functions other than the allocator
   (GuardPath.v's `pdecs`). `alloc`: the allocator's index. `p`: the byte of
   the access. *)
Variable calls : bool.
Variable alloc : Z.
Variable p : nat.

Fixpoint walk (fuel : nat) (ns : list node) (acc : list pin) : wres :=
  match fuel with
  | O => WBad
  | S f =>
      match ns with
      | [] => WCont acc
      | n :: r =>
          match n with
          | NPlain pos i =>
              if Nat.eqb pos p then
                match last_of i with
                | Some fi => WFound (rev acc) fi
                | None => WBad
                end
              else walk f r (pins i acc)
          | NBrIf pos _ => if Nat.eqb pos p then WBad else walk f r (PZero :: acc)
          | NCall pos x np nr =>
              if Nat.eqb pos p then (if x =? alloc then WBad else WFound (rev acc) (FCall x))
              else if x =? alloc then
                (if Nat.eqb np 1 && Nat.eqb nr 1 then walk f r (PAlloc :: acc) else WBad)
              else if calls && (nr <=? 1)%nat then
                walk f r (PHavoc [] true true (Nat.eqb nr 1) :: drops np acc)
              else WBad
          | NBlock pos _ body =>
              if Nat.eqb pos p then WBad
              else if has p body then
                match walk f body acc with
                | WFound ws fi => WFound ws fi
                | _ => WBad
                end
              else WBad
          | NIf pos res he thn els =>
              if Nat.eqb pos p then WBad
              else if has p thn then
                match walk f thn (PNonzero :: acc) with
                | WFound ws fi => WFound ws fi
                | _ => WBad
                end
              else if has p els then
                match walk f els (PZero :: acc) with
                | WFound ws fi => WFound ws fi
                | _ => WBad
                end
              else
                match els with
                | [] => if negb res && negb he && abort_arm thn then walk f r (PZero :: acc) else WBad
                | _ :: _ => WBad
                end
          | _ => WBad
          end
      end
  end.

End Walk.

Lemma pins_app : forall i acc, pins i acc = pins i [] ++ acc.
Proof. intros i acc. destruct i; reflexivity. Qed.

(* ══ SURROUNDINGS, ONE EVENT MORE ══════════════════════════════════════ *)

Definition set_mem (H : hist) (k : nat) (m : Z -> Z -> Z) : hist :=
  mkH (hG H) (fun j => if Nat.eqb j k then m else hmem H j) (hret H) (hhav H) (hjv H).

Definition set_glo (H : hist) (k : nat) (g : Z -> Z) : hist :=
  mkH (fun j => if Nat.eqb j k then g else hG H j) (hmem H) (hret H) (hhav H) (hjv H).

Definition set_ret (H : hist) (k : nat) (r : Z) : hist :=
  mkH (hG H) (hmem H) (fun j => if Nat.eqb j k then r else hret H j) (hhav H) (hjv H).

Definition set_jv (H : hist) (k : nat) (r : Z) : hist :=
  mkH (hG H) (hmem H) (hret H) (hhav H) (fun j => if Nat.eqb j k then r else hjv H j).

Lemma neqb_lt : forall j k, (j < k)%nat -> Nat.eqb j k = false.
Proof. intros j k H. apply Nat.eqb_neq. lia. Qed.

(* A value given under a number beyond `v` leaves the surroundings as they
   were up to `v`. *)
Lemma agree_set_mem : forall v H k m, (v < k)%nat -> agree v H (set_mem H k m).
Proof.
  intros v H k m Hk. split; intros j Hj; cbn [set_mem hG hmem hret hhav hjv].
  - rewrite (neqb_lt j k ltac:(lia)). split; reflexivity.
  - repeat split; reflexivity.
Qed.

Lemma agree_set_glo : forall v H k g, (v < k)%nat -> agree v H (set_glo H k g).
Proof.
  intros v H k g Hk. split; intros j Hj; cbn [set_glo hG hmem hret hhav hjv].
  - rewrite (neqb_lt j k ltac:(lia)). split; reflexivity.
  - repeat split; reflexivity.
Qed.

Lemma agree_set_ret : forall v H k r, (v <= k)%nat -> agree v H (set_ret H k r).
Proof.
  intros v H k r Hk. split; intros j Hj; cbn [set_ret hG hmem hret hhav hjv].
  - split; reflexivity.
  - rewrite (neqb_lt j k ltac:(lia)). repeat split; reflexivity.
Qed.

Lemma agree_set_jv : forall v H k r, (v <= k)%nat -> agree v H (set_jv H k r).
Proof.
  intros v H k r Hk. split; intros j Hj; cbn [set_jv hG hmem hret hhav hjv].
  - split; reflexivity.
  - rewrite (neqb_lt j k ltac:(lia)). repeat split; reflexivity.
Qed.

(* ══ THE TWO MACHINES, SIDE BY SIDE ════════════════════════════════════ *)

Section Sim.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* The states the run came to an instruction in (the events of its trace). *)
Variable T : cst -> Prop.

(* Every memory the surroundings hold is one the run had: the one it has now
   (`s`), or the one an instruction was come to in. *)
Definition snaps (H : hist) (s : cst) : Prop :=
  forall k, hmem H k = mload (cmem s) \/ exists y, T y /\ hmem H k = mload (cmem y).

(* Every allocation the path machine recorded was a call the run made: it
   was handed the size recorded, and the address recorded is what that call
   left. *)
Definition alloc1 (H : hist) (v : nat) (e : nat * Z) : Prop :=
  (fst e < v)%nat
  /\ exists y, T y /\ hd_error (cstk y) = Some (snd e) /\ hret H (fst e) = oval O (cev y) 0%nat.

Definition allocs (H : hist) (log : list (nat * Z)) (v : nat) : Prop :=
  Forall (alloc1 H v) log.

(* GuardPath.v's machine at `c` stands for the run's state `s`: the same
   locals; its stack is the stack of the block now running, then (`below`)
   those of the blocks the path entered and the stack it started on; the
   memory and the globals under the numbers it now reads are the run's; and
   what the surroundings hold came from the run. *)
Definition rel (H : hist) (s : cst) (c : pconf) (below : list Z) : Prop :=
  let '(loc, stk, v, mv, gv, log) := c in
  (forall x, loc x = cloc s x)
  /\ stk = cstk s ++ below
  /\ hmem H mv = mload (cmem s)
  /\ hG H gv = cglo s
  /\ (mv <= v)%nat /\ (gv <= v)%nat
  /\ snaps H s
  /\ allocs H log v.

(* A memory given under a new number: the one the run has now. *)
Lemma snaps_set_mem : forall H s s' k m,
  snaps H s -> T s -> m = mload (cmem s') -> snaps (set_mem H k m) s'.
Proof.
  intros H s s' k m HI HT Em j. cbn [set_mem hmem].
  destruct (Nat.eqb j k); [left; exact Em |].
  right. destruct (HI j) as [E | (y & Ty & E)].
  - exists s. split; [exact HT | exact E].
  - exists y. split; [exact Ty | exact E].
Qed.

(* `rel` at a machine state written out: its eight parts, none unfolded. *)
Ltac rel_split :=
  cbn [rel]; refine (conj _ (conj _ (conj _ (conj _ (conj _ (conj _ (conj _ _))))))).

(* The run has the memory it had: nothing to add. *)
Lemma snaps_keep : forall H s s', snaps H s -> cmem s' = cmem s -> snaps H s'.
Proof. intros H s s' HI E j. rewrite E. exact (HI j). Qed.

(* More events, the same allocations. *)
Lemma allocs_keep : forall H H' log v v',
  allocs H log v -> (v <= v')%nat ->
  (forall k, (k < v)%nat -> hret H' k = hret H k) ->
  allocs H' log v'.
Proof.
  intros H H' log v v' HA Hle Hr. unfold allocs in *.
  induction HA as [|[k sz] l (Hk & y & Ty & Hy & E) _ IH]; constructor; [| exact IH].
  cbn [fst snd] in *.
  split; [cbn [fst]; lia |]. exists y. split; [exact Ty |]. split; [exact Hy |].
  cbn [fst]. rewrite (Hr k Hk). exact E.
Qed.

Lemma allocs_cons : forall H log v k sz,
  alloc1 H v (k, sz) -> allocs H log v -> allocs H ((k, sz) :: log) v.
Proof. intros H log v k sz H1 H2. constructor; assumption. Qed.

(* `np` values dropped. *)
Lemma drops_rev : forall np acc, rev (drops np acc) = rev acc ++ repeat PDrop np.
Proof.
  induction np as [|k IH]; intros acc; cbn [drops repeat].
  - rewrite app_nil_r. reflexivity.
  - rewrite IH. cbn [rev]. rewrite <- app_assoc. reflexivity.
Qed.

Lemma drops_run : forall H np loc stk v mv gv log,
  (np <= length stk)%nat ->
  hrun uo bo H (repeat PDrop np) (loc, stk, v, mv, gv, log) = Some (loc, skipn np stk, v, mv, gv, log).
Proof.
  intros H np. induction np as [|k IH]; intros loc stk v mv gv log Hle; cbn [repeat skipn].
  - reflexivity.
  - destruct stk as [|a r]; [cbn [length] in Hle; lia |].
    unfold hrun in *. cbn [qrun qstep]. apply IH. cbn [length] in Hle. lia.
Qed.

(* One instruction that is not control: the path machine makes the same
   step, in surroundings that are the old ones up to its event. *)
Lemma plain_sim : forall i s s' H c below,
  pstep1 uo bo i s = Some s' ->
  T s ->
  rel H s c below ->
  exists H' c',
    agree (cver c) H H'
    /\ hrun uo bo H' (rev (pins i [])) c = Some c'
    /\ rel H' s' c' below.
Proof.
  intros i s s' H [[[[[loc stk] v] mv] gv] log] below Hp HT (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA).
  subst stk.
  destruct i; cbn [pstep1 with_stk] in Hp; cbn [pins rev app].
  - (* nop *)
    injection Hp as <-. exists H, (loc, cstk s ++ below, v, mv, gv, log).
    split; [apply agree_refl |]. split; [reflexivity |]. repeat split; assumption.
  - (* local.get *)
    injection Hp as <-. exists H, (loc, loc x :: cstk s ++ below, v, mv, gv, log).
    split; [apply agree_refl |]. split; [reflexivity |].
    cbn [rel cloc cstk cmem cglo app]. repeat split; try assumption. rewrite Hl. reflexivity.
  - (* local.set *)
    destruct (cstk s) as [|a r] eqn:Es; [discriminate Hp |]. injection Hp as <-.
    exists H, (upd_loc loc x a, r ++ below, v, mv, gv, log).
    split; [apply agree_refl |]. split; [reflexivity |].
    cbn [rel cloc cstk cmem cglo]. repeat split; try assumption.
    intro y. unfold upd_loc. destruct (x =? y); [reflexivity | apply Hl].
  - (* local.tee *)
    destruct (cstk s) as [|a r] eqn:Es; [discriminate Hp |]. injection Hp as <-.
    exists H, (upd_loc loc x a, a :: r ++ below, v, mv, gv, log).
    split; [apply agree_refl |]. split; [reflexivity |].
    cbn [rel cloc cstk cmem cglo app]. repeat split; try assumption.
    intro y. unfold upd_loc. destruct (x =? y); [reflexivity | apply Hl].
  - (* global.get *)
    injection Hp as <-. exists H, (loc, hG H gv g :: cstk s ++ below, v, mv, gv, log).
    split; [apply agree_refl |]. split; [reflexivity |].
    cbn [rel cloc cstk cmem cglo app]. repeat split; try assumption. rewrite Hg. reflexivity.
  - (* global.set: the globals get a new number *)
    destruct (cstk s) as [|a r] eqn:Es; [discriminate Hp |]. injection Hp as <-.
    exists (set_glo H (S v) (upd_loc (cglo s) g a)), (loc, r ++ below, S v, mv, S v, log).
    split; [apply agree_set_glo; cbn [cver]; lia |]. split; [reflexivity |].
    rel_split; [exact Hl | reflexivity | exact Hm | | lia | lia | exact HI |].
    + cbn [set_glo hG cglo]. rewrite Nat.eqb_refl. reflexivity.
    + apply (allocs_keep H _ log v (S v) HA); [lia | intros; reflexivity].
  - (* const *)
    injection Hp as <-. exists H, (loc, z :: cstk s ++ below, v, mv, gv, log).
    split; [apply agree_refl |]. split; [reflexivity |].
    cbn [rel cloc cstk cmem cglo app]. repeat split; assumption.
  - (* unary *)
    destruct (cstk s) as [|a r] eqn:Es; [discriminate Hp |]. injection Hp as <-.
    exists H, (loc, usem uo (uop_of op) a :: r ++ below, v, mv, gv, log).
    split; [apply agree_refl |]. split; [reflexivity |].
    cbn [rel cloc cstk cmem cglo app]. repeat split; assumption.
  - (* binary *)
    destruct (cstk s) as [|b [|a r]] eqn:Es; [discriminate Hp | discriminate Hp |]. injection Hp as <-.
    exists H, (loc, bsem bo (bop_of op) a b :: r ++ below, v, mv, gv, log).
    split; [apply agree_refl |]. split; [reflexivity |].
    cbn [rel cloc cstk cmem cglo app]. repeat split; assumption.
  - (* load *)
    destruct (cstk s) as [|a r] eqn:Es; [discriminate Hp |]. injection Hp as <-.
    exists H, (loc, hmem H mv op (u32 a + off) :: r ++ below, v, mv, gv, log).
    split; [apply agree_refl |]. split; [reflexivity |].
    cbn [rel cloc cstk cmem cglo app]. repeat split; try assumption. rewrite Hm. reflexivity.
  - (* store: memory gets a new number *)
    destruct (cstk s) as [|w [|a r]] eqn:Es; [discriminate Hp | discriminate Hp |]. injection Hp as <-.
    exists (set_mem H (S v) (mload (mstore (cmem s) (match width op with Some w0 => w0 | None => 0 end) (u32 a + off) w))),
           (loc, r ++ below, S v, S v, gv, log).
    split; [apply agree_set_mem; cbn [cver]; lia |]. split; [reflexivity |].
    rel_split; [exact Hl | reflexivity | | exact Hg | lia | lia | |].
    + cbn [set_mem hmem]. rewrite Nat.eqb_refl. reflexivity.
    + apply (snaps_set_mem H s _ (S v) _ HI HT). reflexivity.
    + apply (allocs_keep H _ log v (S v) HA); [lia | intros; reflexivity].
  - (* drop *)
    destruct (cstk s) as [|a r] eqn:Es; [discriminate Hp |]. injection Hp as <-.
    exists H, (loc, r ++ below, v, mv, gv, log).
    split; [apply agree_refl |]. split; [reflexivity |].
    cbn [rel cloc cstk cmem cglo]. repeat split; assumption.
  - (* select *)
    destruct (cstk s) as [|c [|b [|a r]]] eqn:Es; [discriminate Hp | discriminate Hp | discriminate Hp |].
    injection Hp as <-.
    exists H, (loc, (if u32 c =? 0 then b else a) :: r ++ below, v, mv, gv, log).
    split; [apply agree_refl |]. split; [reflexivity |].
    cbn [rel cloc cstk cmem cglo app]. repeat split; assumption.
  - (* memory.copy *)
    destruct (cstk s) as [|n [|sr [|d r]]] eqn:Es; [discriminate Hp | discriminate Hp | discriminate Hp |].
    injection Hp as <-.
    exists (set_mem H (S v) (mload (mcopy (cmem s) (u32 d) (u32 sr) (u32 n)))), (loc, r ++ below, S v, S v, gv, log).
    split; [apply agree_set_mem; cbn [cver]; lia |]. split; [reflexivity |].
    rel_split; [exact Hl | reflexivity | | exact Hg | lia | lia | |].
    + cbn [set_mem hmem]. rewrite Nat.eqb_refl. reflexivity.
    + apply (snaps_set_mem H s _ (S v) _ HI HT). reflexivity.
    + apply (allocs_keep H _ log v (S v) HA); [lia | intros; reflexivity].
  - (* memory.fill *)
    destruct (cstk s) as [|n [|w [|d r]]] eqn:Es; [discriminate Hp | discriminate Hp | discriminate Hp |].
    injection Hp as <-.
    exists (set_mem H (S v) (mload (mfill (cmem s) (u32 d) w (u32 n)))), (loc, r ++ below, S v, S v, gv, log).
    split; [apply agree_set_mem; cbn [cver]; lia |]. split; [reflexivity |].
    rel_split; [exact Hl | reflexivity | | exact Hg | lia | lia | |].
    + cbn [set_mem hmem]. rewrite Nat.eqb_refl. reflexivity.
    + apply (snaps_set_mem H s _ (S v) _ HI HT). reflexivity.
    + apply (allocs_keep H _ log v (S v) HA); [lia | intros; reflexivity].
Qed.

(* More instructions at the end of a run, in surroundings that are the old
   ones up to where the run stood. *)
Lemma extend : forall H H' acc new c0 c c',
  hrun uo bo H (rev acc) c0 = Some c ->
  cwf c0 ->
  agree (cver c) H H' ->
  hrun uo bo H' new c = Some c' ->
  hrun uo bo H' (rev acc ++ new) c0 = Some c'.
Proof.
  intros H H' acc new c0 c c' Hc Hw Ha Hn.
  rewrite hrun_app. rewrite (hrun_agree uo bo H H' (rev acc) c0 c Hc Hw Ha). exact Hn.
Qed.

(* An arm that ends in `unreachable` does not come to its end. *)
Lemma abort_no_next : forall ns,
  abort_arm ns = true ->
  forall f s tr o, run uo bo O f ns s = (tr, o) -> o = OTrap \/ o = OFuel.
Proof.
  induction ns as [|n r IH]; intros Ha f s tr o Hr; [discriminate Ha |].
  destruct f as [|f]; cbn [run] in Hr; [injection Hr as _ <-; right; reflexivity |].
  cbn [abort_arm] in Ha.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm]; try discriminate Ha;
    cbn [node_run] in Hr.
  - destruct (pstep1 uo bo i s) as [s1|].
    + destruct (run uo bo O f r s1) as [t2 o2] eqn:E2. injection Hr as _ <-.
      exact (IH Ha f s1 t2 o2 E2).
    + injection Hr as _ <-. left. reflexivity.
  - injection Hr as _ <-. left. reflexivity.
  - destruct (np <=? length (cstk s))%nat.
    + destruct (run uo bo O f r _) as [t2 o2] eqn:E2. injection Hr as _ <-.
      exact (IH Ha f _ t2 o2 E2).
    + injection Hr as _ <-. left. reflexivity.
Qed.

Variable calls : bool.
Variable alloc : Z.
Variable p : nat.

(* What `walk`'s answer for a list says of a run of that list. `c0`: where
   the path machine started; `below`: what lies under the running block's
   stack on the path machine's stack. *)
Definition goal_for (c0 : pconf) (below : list Z) (w : wres) (tr : trace) (o : outcome) : Prop :=
  match w with
  | WFound ws fi =>
      forall x, In (p, x) tr ->
        exists H' c' below', hrun uo bo H' ws c0 = Some c' /\ rel H' x c' below'
  | WCont acc' =>
      forall s', o = ONext s' ->
        exists H' c', hrun uo bo H' (rev acc') c0 = Some c' /\ rel H' s' c' below
  | WBad => True
  end.

Lemma single_no : forall pos (s x : cst), Nat.eqb pos p = false -> ~ In (p, x) [(pos, s)].
Proof.
  intros pos s x Ep [E | []]. injection E as E' _. rewrite E', Nat.eqb_refl in Ep. discriminate Ep.
Qed.

(* An instruction passed: none of its events is at the access, and what
   comes after it is what `walk` went on to. *)
Lemma seq_case : forall c0 below w (t1 : trace) o1 f r tr o,
  match o1 with
  | ONext s' => let '(t2, o2) := run uo bo O f r s' in (t1 ++ t2, o2)
  | _ => (t1, o1)
  end = (tr, o) ->
  (forall x, ~ In (p, x) t1) ->
  (forall s1 t2 o2, o1 = ONext s1 -> run uo bo O f r s1 = (t2, o2) ->
     (forall e, In e t2 -> In e tr) -> goal_for c0 below w t2 o2) ->
  goal_for c0 below w tr o.
Proof.
  intros c0 below w t1 o1 f r tr o Hr Hno Hk.
  destruct o1 as [s1 | l s1 | s1 | |].
  - destruct (run uo bo O f r s1) as [t2 o2] eqn:E2. injection Hr as <- <-.
    specialize (Hk s1 t2 o2 eq_refl E2 (fun e He => in_or_app t1 t2 e (or_intror He))).
    destruct w as [ws fi | acc' |]; cbn [goal_for] in *; [| exact Hk | exact I].
    intros x Hx. apply in_app_or in Hx.
    destruct Hx as [Hx | Hx]; [exfalso; exact (Hno x Hx) | exact (Hk x Hx)].
  - injection Hr as <- <-.
    destruct w; cbn [goal_for];
      [intros x Hx; exfalso; exact (Hno x Hx) | intros s' E; discriminate E | exact I].
  - injection Hr as <- <-.
    destruct w; cbn [goal_for];
      [intros x Hx; exfalso; exact (Hno x Hx) | intros s' E; discriminate E | exact I].
  - injection Hr as <- <-.
    destruct w; cbn [goal_for];
      [intros x Hx; exfalso; exact (Hno x Hx) | intros s' E; discriminate E | exact I].
  - injection Hr as <- <-.
    destruct w; cbn [goal_for];
      [intros x Hx; exfalso; exact (Hno x Hx) | intros s' E; discriminate E | exact I].
Qed.

(* The first instruction's events are events of the list's run. *)
Lemma first_incl : forall (t1 : trace) o1 f r tr o,
  match o1 with
  | ONext s' => let '(t2, o2) := run uo bo O f r s' in (t1 ++ t2, o2)
  | _ => (t1, o1)
  end = (tr, o) ->
  forall e, In e t1 -> In e tr.
Proof.
  intros t1 o1 f r tr o Hr e He.
  destruct o1 as [s1 | l s1 | s1 | |]; try (injection Hr as <- _; exact He).
  destruct (run uo bo O f r s1) as [t2 o2]. injection Hr as <- _.
  apply in_or_app. left. exact He.
Qed.

(* The access is at or below the first instruction: its events are that
   instruction's. *)
Lemma only_first : forall n r f (t1 : trace) o1 tr o x,
  match o1 with
  | ONext s' => let '(t2, o2) := run uo bo O f r s' in (t1 ++ t2, o2)
  | _ => (t1, o1)
  end = (tr, o) ->
  NoDup (poss (n :: r)) ->
  In p (poss1 n) ->
  In (p, x) tr -> In (p, x) t1.
Proof.
  intros n r f t1 o1 tr o x Hr Hnd Hp Hx.
  unfold poss in Hnd. cbn [flat_map] in Hnd.
  destruct o1 as [s1 | l s1 | s1 | |]; try (injection Hr as <- _; exact Hx).
  destruct (run uo bo O f r s1) as [t2 o2] eqn:E2. injection Hr as <- _.
  apply in_app_or in Hx. destruct Hx as [Hx | Hx]; [exact Hx |].
  exfalso. exact (nodup_app_disj _ _ _ p Hnd Hp (trace_poss uo bo O f r s1 t2 o2 E2 p x Hx)).
Qed.

Lemma nodup_first : forall n r, NoDup (poss (n :: r)) -> NoDup (poss1 n).
Proof.
  intros n r H. unfold poss in H. cbn [flat_map] in H. exact (NoDup_app_remove_r _ _ H).
Qed.

Lemma nodup_rest : forall n r, NoDup (poss (n :: r)) -> NoDup (poss r).
Proof.
  intros n r H. unfold poss in H. cbn [flat_map] in H. exact (NoDup_app_remove_l _ _ H).
Qed.

(* Every event at the access of a run of the list is the end of a run of the
   path machine over `walk`'s instructions. *)
Lemma walk_sim : forall f wf ns acc s tr o,
  run uo bo O f ns s = (tr, o) ->
  NoDup (poss ns) ->
  (forall q y, In (q, y) tr -> T y) ->
  forall H c0 c below,
    hrun uo bo H (rev acc) c0 = Some c ->
    cwf c0 ->
    rel H s c below ->
    goal_for c0 below (walk calls alloc p wf ns acc) tr o.
Proof.
  induction f as [|f IH]; intros wf ns acc s tr o Hr Hnd HT H c0 c below Hc Hw0 Hrel.
  - cbn [run] in Hr. injection Hr as <- <-.
    destruct (walk calls alloc p wf ns acc); cbn [goal_for];
      [intros x [] | intros s' E; discriminate E | exact I].
  - destruct wf as [|wf]; [exact I |].
    destruct ns as [|n r].
    + cbn [run] in Hr. injection Hr as <- <-. cbn [walk goal_for].
      intros s' E. injection E as <-. exists H, c. split; assumption.
    + cbn [run] in Hr.
      destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      pose proof (nodup_rest _ _ Hnd) as Hndr.
      pose proof (nodup_first _ _ Hnd) as Hnd1.
      assert (HTs : T s).
      { destruct (node_trace_head uo bo O _ _ _ _ _ E1) as (t' & Et).
        apply (HT (npos n) s). apply (first_incl t1 o1 f r tr o Hr). rewrite Et. left. reflexivity. }
      destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                    | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
        cbn [walk]; try exact I.
      * (* an instruction that is not control *)
        cbn [node_run] in E1. injection E1 as <- <-.
        destruct (Nat.eqb pos p) eqn:Ep.
        -- apply Nat.eqb_eq in Ep. subst pos.
           destruct (last_of i) as [fi|]; [| exact I].
           cbn [goal_for]. intros x Hx.
           assert (Hx1 : In (p, x) [(p, s)]).
           { apply (only_first (NPlain p i) r f _ _ tr o x Hr Hnd); [left; reflexivity | exact Hx]. }
           destruct Hx1 as [E | []]. injection E as <-. exists H, c, below. split; assumption.
        -- apply (seq_case c0 below _ _ _ f r tr o Hr); [intro x; apply single_no; exact Ep |].
           intros s1 t2 o2 Eo E2 Hin2.
           destruct (pstep1 uo bo i s) as [s1'|] eqn:Ei; [| discriminate Eo]. injection Eo as ->.
           destruct (plain_sim i s s1 H c below Ei HTs Hrel) as (H1 & c1 & Ha & Hs1 & Hr1).
           apply (IH wf r (pins i acc) s1 t2 o2 E2 Hndr (fun q y Hq => HT q y (Hin2 _ Hq)) H1 c0 c1 below); [| exact Hw0 | exact Hr1].
           rewrite pins_app, rev_app_distr. exact (extend H H1 acc _ c0 c c1 Hc Hw0 Ha Hs1).
      * (* a block: entered *)
        cbn [node_run] in E1.
        destruct (Nat.eqb pos p) eqn:Ep; [exact I |].
        destruct (has p body) eqn:Eh; [| exact I].
        destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb. injection E1 as <- <-.
        cbn [poss1] in Hnd1. inversion Hnd1 as [|q l' Hq Hnb]; subst.
        pose proof (IH wf body acc (with_stk s []) t ob Eb Hnb
                      (fun q y Hq => HT q y (first_incl _ _ f r tr o Hr _ (or_intror Hq)))
                      H c0 c (cstk s ++ below) Hc Hw0) as Hbody.
        destruct (walk calls alloc p wf body acc) as [ws fi | acc' |]; try exact I.
        cbn [goal_for] in *. intros x Hx.
        assert (Hx1 : In (p, x) ((pos, s) :: t)).
        { apply (only_first (NBlock pos res body) r f _ _ tr o x Hr Hnd);
            [cbn [poss1]; right; exact (has_in p body Eh) | exact Hx]. }
        destruct Hx1 as [E | Hx1];
          [injection E as E' _; rewrite E', Nat.eqb_refl in Ep; discriminate Ep |].
        apply Hbody; [| exact Hx1].
        destruct c as [[[[[loc stk] v] mv] gv] log]. destruct Hrel as (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA).
        rel_split; [exact Hl | first [exact Hs | reflexivity] | exact Hm | exact Hg | exact Wm | exact Wg | exact HI | exact HA].
      * (* an `if` *)
        cbn [node_run] in E1.
        destruct (Nat.eqb pos p) eqn:Ep; [exact I |].
        cbn [poss1] in Hnd1. inversion Hnd1 as [|q l' Hq Hnb]; subst.
        pose proof (NoDup_app_remove_r _ _ Hnb) as Hnt.
        pose proof (NoDup_app_remove_l _ _ Hnb) as Hne.
        destruct (has p thn) eqn:Eht.
        -- (* entered by its first arm: the condition was not zero *)
           destruct (walk calls alloc p wf thn (PNonzero :: acc)) as [ws fi | acc' |] eqn:Ew; try exact I.
           cbn [goal_for]. intros x Hx.
           assert (Hpn : In p (poss1 (NIf pos res he thn els))).
           { cbn [poss1]. right. apply in_or_app. left. exact (has_in p thn Eht). }
           destruct (cstk s) as [|cv st] eqn:Es.
           ++ injection E1 as <- <-.
              pose proof (only_first _ r f [(pos, s)] OTrap tr o x Hr Hnd Hpn Hx) as Hx1.
              exfalso. exact (single_no pos s x Ep Hx1).
           ++ destruct (run uo bo O f (if u32 cv =? 0 then els else thn) (with_stk s [])) as [t ob] eqn:Eb.
              injection E1 as <- <-.
              pose proof (only_first _ r f _ _ tr o x Hr Hnd Hpn Hx) as Hx1.
              destruct Hx1 as [E | Hx1];
                [injection E as E' _; rewrite E', Nat.eqb_refl in Ep; discriminate Ep |].
              destruct (u32 cv =? 0) eqn:Ez.
              ** exfalso.
                 exact (nodup_app_disj _ _ _ p Hnb (has_in p thn Eht)
                          (trace_poss uo bo O f els _ t ob Eb p x Hx1)).
              ** destruct c as [[[[[loc stk] v] mv] gv] log].
                 destruct Hrel as (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA).
                 rewrite Es in Hs. cbn [app] in Hs. subst stk.
                 pose proof (IH wf thn (PNonzero :: acc) (with_stk s []) t ob Eb Hnt
                               (fun q y Hq => HT q y (first_incl _ _ f r tr o Hr _ (or_intror Hq))) H c0
                               (loc, st ++ below, v, mv, gv, log) (st ++ below)) as Hb.
                 rewrite Ew in Hb. cbn [goal_for] in Hb. apply Hb; [| exact Hw0 | | exact Hx1].
                 --- cbn [rev]. apply (extend H H acc [PNonzero] c0 _ _ Hc Hw0 (agree_refl _ _)).
                     unfold hrun. cbn [qrun qstep]. rewrite Ez. reflexivity.
                 --- rel_split; [exact Hl | first [exact Hs | reflexivity] | exact Hm | exact Hg | exact Wm | exact Wg | exact HI | exact HA].
        -- destruct (has p els) eqn:Ehe.
           ++ (* entered by its second arm: the condition was zero *)
              destruct (walk calls alloc p wf els (PZero :: acc)) as [ws fi | acc' |] eqn:Ew; try exact I.
              cbn [goal_for]. intros x Hx.
              assert (Hpn : In p (poss1 (NIf pos res he thn els))).
              { cbn [poss1]. right. apply in_or_app. right. exact (has_in p els Ehe). }
              destruct (cstk s) as [|cv st] eqn:Es.
              ** injection E1 as <- <-.
                 pose proof (only_first _ r f [(pos, s)] OTrap tr o x Hr Hnd Hpn Hx) as Hx1.
                 exfalso. exact (single_no pos s x Ep Hx1).
              ** destruct (run uo bo O f (if u32 cv =? 0 then els else thn) (with_stk s [])) as [t ob] eqn:Eb.
                 injection E1 as <- <-.
                 pose proof (only_first _ r f _ _ tr o x Hr Hnd Hpn Hx) as Hx1.
                 destruct Hx1 as [E | Hx1];
                   [injection E as E' _; rewrite E', Nat.eqb_refl in Ep; discriminate Ep |].
                 destruct (u32 cv =? 0) eqn:Ez.
                 --- destruct c as [[[[[loc stk] v] mv] gv] log].
                     destruct Hrel as (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA).
                     rewrite Es in Hs. cbn [app] in Hs. subst stk.
                     pose proof (IH wf els (PZero :: acc) (with_stk s []) t ob Eb Hne
                                   (fun q y Hq => HT q y (first_incl _ _ f r tr o Hr _ (or_intror Hq))) H c0
                                   (loc, st ++ below, v, mv, gv, log) (st ++ below)) as Hb.
                     rewrite Ew in Hb. cbn [goal_for] in Hb. apply Hb; [| exact Hw0 | | exact Hx1].
                     +++ cbn [rev]. apply (extend H H acc [PZero] c0 _ _ Hc Hw0 (agree_refl _ _)).
                         unfold hrun. cbn [qrun qstep]. rewrite Ez. reflexivity.
                     +++ rel_split; [exact Hl | first [exact Hs | reflexivity] | exact Hm | exact Hg | exact Wm | exact Wg | exact HI | exact HA].
                 --- exfalso.
                     exact (nodup_app_disj _ _ _ p Hnb
                              (trace_poss uo bo O f thn _ t ob Eb p x Hx1) (has_in p els Ehe)).
           ++ (* an arm that ends in `unreachable`, passed: the condition was zero *)
              destruct els as [|e els']; [| exact I].
              destruct (negb res && negb he && abort_arm thn) eqn:Eab; [| exact I].
              apply andb_prop in Eab. destruct Eab as [_ Hab].
              destruct (cstk s) as [|cv st] eqn:Es.
              ** injection E1 as <- <-.
                 apply (seq_case c0 below _ [(pos, s)] OTrap f r tr o Hr); [intro x; apply single_no; exact Ep |].
                 intros s1 t2 o2 Eo. discriminate Eo.
              ** destruct (run uo bo O f (if u32 cv =? 0 then [] else thn) (with_stk s [])) as [t ob] eqn:Eb.
                 injection E1 as <- <-.
                 apply (seq_case c0 below _ _ _ f r tr o Hr).
                 --- intros x [E | Hx].
                     +++ injection E as E' _. rewrite E', Nat.eqb_refl in Ep. discriminate Ep.
                     +++ pose proof (trace_poss uo bo O f _ _ t ob Eb p x Hx) as Hpt.
                         destruct (u32 cv =? 0); [destruct Hpt | exact (has_not p thn Eht Hpt)].
                 --- intros s1 t2 o2 Eo E2 Hin2.
                     destruct (u32 cv =? 0) eqn:Ez.
                     +++ destruct f as [|f0]; cbn [run] in Eb; injection Eb as <- <-;
                           cbn [leave] in Eo; [discriminate Eo |].
                         injection Eo as <-.
                         destruct c as [[[[[loc stk] v] mv] gv] log].
                         destruct Hrel as (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA).
                         rewrite Es in Hs. cbn [app] in Hs. subst stk.
                         apply (IH wf r (PZero :: acc) _ t2 o2 E2 Hndr (fun q y Hq => HT q y (Hin2 _ Hq)) H c0
                                  (loc, st ++ below, v, mv, gv, log) below); [| exact Hw0 |].
                         *** cbn [rev]. apply (extend H H acc [PZero] c0 _ _ Hc Hw0 (agree_refl _ _)).
                             unfold hrun. cbn [qrun qstep]. rewrite Ez. reflexivity.
                         *** rewrite firstn_nil.
                             rel_split; [exact Hl | first [exact Hs | reflexivity] | exact Hm | exact Hg | exact Wm | exact Wg | exact HI | exact HA].
                     +++ destruct (abort_no_next thn Hab f _ t ob Eb) as [-> | ->];
                           cbn [leave] in Eo; discriminate Eo.
      * (* `br_if`, passed: the condition was zero *)
        cbn [node_run] in E1.
        destruct (Nat.eqb pos p) eqn:Ep; [exact I |].
        destruct (cstk s) as [|cv st] eqn:Es.
        -- injection E1 as <- <-.
           apply (seq_case c0 below _ [(pos, s)] OTrap f r tr o Hr); [intro x; apply single_no; exact Ep |].
           intros s1 t2 o2 Eo. discriminate Eo.
        -- injection E1 as <- <-.
           apply (seq_case c0 below _ _ _ f r tr o Hr); [intro x; apply single_no; exact Ep |].
           intros s1 t2 o2 Eo E2 Hin2.
           destruct (u32 cv =? 0) eqn:Ez; [| discriminate Eo]. injection Eo as <-.
           destruct c as [[[[[loc stk] v] mv] gv] log]. destruct Hrel as (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA).
           rewrite Es in Hs. cbn [app] in Hs. subst stk.
           apply (IH wf r (PZero :: acc) (with_stk s st) t2 o2 E2 Hndr (fun q y Hq => HT q y (Hin2 _ Hq)) H c0
                    (loc, st ++ below, v, mv, gv, log) below); [| exact Hw0 |].
           ++ cbn [rev]. apply (extend H H acc [PZero] c0 _ _ Hc Hw0 (agree_refl _ _)).
              unfold hrun. cbn [qrun qstep]. rewrite Ez. reflexivity.
           ++ rel_split; [exact Hl | reflexivity | exact Hm | exact Hg | exact Wm | exact Wg | exact HI | exact HA].
      * (* a call *)
        cbn [node_run] in E1. injection E1 as <- <-.
        destruct (Nat.eqb pos p) eqn:Ep.
        -- apply Nat.eqb_eq in Ep. subst pos.
           destruct (fx =? alloc); [exact I |].
           cbn [goal_for]. intros x Hx.
           assert (Hx1 : In (p, x) [(p, s)]).
           { apply (only_first (NCall p fx np nr) r f _ _ tr o x Hr Hnd); [left; reflexivity | exact Hx]. }
           destruct Hx1 as [E | []]. injection E as <-. exists H, c, below. split; assumption.
        -- destruct (fx =? alloc) eqn:Ex.
           ++ (* the allocator *)
              destruct (Nat.eqb np 1 && Nat.eqb nr 1) eqn:En; [| exact I].
              apply andb_prop in En. destruct En as [En1 En2].
              apply Nat.eqb_eq in En1. apply Nat.eqb_eq in En2. subst np nr.
              apply (seq_case c0 below _ _ _ f r tr o Hr); [intro x; apply single_no; exact Ep |].
              intros s1 t2 o2 Eo E2 Hin2.
              destruct (1 <=? length (cstk s))%nat eqn:El; [| discriminate Eo]. injection Eo as <-.
              destruct (cstk s) as [|a st] eqn:Es; [discriminate El |].
              destruct c as [[[[[loc stk] v] mv] gv] log]. destruct Hrel as (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA).
              rewrite Es in Hs. cbn [app] in Hs. subst stk.
              set (H1 := set_mem (set_glo (set_ret H v (oval O (cev s) 0%nat)) (S v) (oglo O (cev s)))
                                 (S v) (mload (omem O (cev s)))).
              apply (IH wf r (PAlloc :: acc) _ t2 o2 E2 Hndr (fun q y Hq => HT q y (Hin2 _ Hq)) H1 c0
                       (loc, oval O (cev s) 0%nat :: st ++ below, S v, S v, S v, (v, a) :: log) below);
                [| exact Hw0 |].
              ** cbn [rev]. apply (extend H H1 acc [PAlloc] c0 _ _ Hc Hw0).
                 --- unfold H1. cbn [cver].
                     eapply agree_trans; [eapply agree_trans; [apply agree_set_ret | apply agree_set_glo] | apply agree_set_mem]; lia.
                 --- unfold hrun. cbn [qrun qstep]. unfold H1. cbn [set_mem set_glo set_ret hret].
                     rewrite Nat.eqb_refl. reflexivity.
              ** unfold H1. rel_split.
                 --- exact Hl.
                 --- reflexivity.
                 --- cbn [set_mem hmem]. rewrite Nat.eqb_refl. reflexivity.
                 --- cbn [set_mem set_glo hG]. rewrite Nat.eqb_refl. reflexivity.
                 --- lia.
                 --- lia.
                 --- apply (snaps_set_mem (set_glo (set_ret H v (oval O (cev s) 0%nat)) (S v) (oglo O (cev s)))
                              s _ (S v) _ HI HTs).
                     reflexivity.
                 --- apply allocs_cons.
                     +++ unfold alloc1. cbn [fst snd]. split; [lia |]. exists s.
                         split; [exact HTs |]. split; [rewrite Es; reflexivity |].
                         cbn [set_mem set_glo set_ret hret]. rewrite Nat.eqb_refl. reflexivity.
                     +++ apply (allocs_keep H _ log v (S v) HA); [lia |].
                         intros k Hk. cbn [set_mem set_glo set_ret hret].
                         rewrite (neqb_lt k v Hk). reflexivity.
           ++ (* another function, when the rule passes calls *)
              destruct (calls && (nr <=? 1)%nat) eqn:En; [| exact I].
              apply andb_prop in En. destruct En as [_ En]. apply Nat.leb_le in En.
              apply (seq_case c0 below _ _ _ f r tr o Hr); [intro x; apply single_no; exact Ep |].
              intros s1 t2 o2 Eo E2 Hin2.
              destruct (np <=? length (cstk s))%nat eqn:El; [| discriminate Eo]. injection Eo as <-.
              apply Nat.leb_le in El.
              destruct c as [[[[[loc stk] v] mv] gv] log]. destruct Hrel as (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA).
              subst stk.
              set (H1 := set_mem (set_glo (set_jv H v (oval O (cev s) 0%nat)) (S v) (oglo O (cev s)))
                                 (S v) (mload (omem O (cev s)))).
              apply (IH wf r (PHavoc [] true true (Nat.eqb nr 1) :: drops np acc) _ t2 o2 E2 Hndr (fun q y Hq => HT q y (Hin2 _ Hq)) H1 c0
                       (fun y => if inb y [] then hhav H1 v y else loc y,
                        (if Nat.eqb nr 1 then hjv H1 v :: skipn np (cstk s) ++ below
                         else skipn np (cstk s) ++ below),
                        S v, S v, S v, log) below); [| exact Hw0 |].
              ** cbn [rev]. rewrite drops_rev, <- app_assoc.
                 apply (extend H H1 acc (repeat PDrop np ++ [PHavoc [] true true (Nat.eqb nr 1)]) c0 _ _ Hc Hw0).
                 --- unfold H1. cbn [cver].
                     eapply agree_trans; [eapply agree_trans; [apply agree_set_jv | apply agree_set_glo] | apply agree_set_mem]; lia.
                 --- rewrite hrun_app. rewrite drops_run by (rewrite length_app; lia).
                     rewrite skipn_app. replace (np - length (cstk s))%nat with 0%nat by lia.
                     cbn [skipn]. unfold hrun. cbn [qrun qstep]. reflexivity.
              ** unfold H1. rel_split.
                 --- intro y. exact (Hl y).
                 --- cbn [cstk set_mem set_glo set_jv hjv]. rewrite Nat.eqb_refl.
                     destruct nr as [|[|nr]]; [reflexivity | reflexivity | lia].
                 --- cbn [set_mem hmem]. rewrite Nat.eqb_refl. reflexivity.
                 --- cbn [set_mem set_glo hG]. rewrite Nat.eqb_refl. reflexivity.
                 --- lia.
                 --- lia.
                 --- apply (snaps_set_mem (set_glo (set_jv H v (oval O (cev s) 0%nat)) (S v) (oglo O (cev s)))
                              s _ (S v) _ HI HTs).
                     reflexivity.
                 --- apply (allocs_keep H _ log v (S v) HA); [lia | intros; reflexivity].
Qed.

End Sim.

(* ══ A JUDGED ACCESS, AGAINST EVERY RUN ═════════════════════════════════ *)

(* No two instructions of the list `find` gives start at one byte. *)
Lemma find_nodup : forall fuel a ns suf,
  find fuel a ns = Some suf -> NoDup (poss ns) -> NoDup (poss suf).
Proof.
  induction fuel as [|f IH]; intros a ns suf H Hn; cbn [find] in H; [discriminate H |].
  destruct ns as [|n r]; [discriminate H |].
  destruct (Nat.eqb (npos n) a); [injection H as <-; exact Hn |].
  pose proof (nodup_first _ _ Hn) as Hn1. pose proof (nodup_rest _ _ Hn) as Hnr.
  destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
    cbv beta iota in H; try exact (IH a r suf H Hnr).
  - cbn [poss1] in Hn1. inversion Hn1 as [|q l' Hq Hnb]; subst.
    destruct (find f a body) as [s0|] eqn:Eb.
    + injection H as <-. exact (IH a body s0 Eb Hnb).
    + exact (IH a r suf H Hnr).
  - cbn [poss1] in Hn1. inversion Hn1 as [|q l' Hq Hnb]; subst.
    destruct (find f a body) as [s0|] eqn:Eb.
    + injection H as <-. exact (IH a body s0 Eb Hnb).
    + exact (IH a r suf H Hnr).
  - cbn [poss1] in Hn1. inversion Hn1 as [|q l' Hq Hnb]; subst.
    destruct (find f a thn) as [s0|] eqn:Et.
    + injection H as <-. exact (IH a thn s0 Et (NoDup_app_remove_r _ _ Hnb)).
    + destruct (find f a els) as [s1|] eqn:Ee.
      * injection H as <-. exact (IH a els s1 Ee (NoDup_app_remove_l _ _ Hnb)).
      * exact (IH a r suf H Hnr).
Qed.

(* How many operands the access takes off the stack. *)
Definition needs (f : fin) : nat :=
  match f with
  | FCopy => 3
  | FFill => 3
  | FLoad _ _ => 1
  | FStore _ _ => 2
  | FCall _ => 0
  end.

(* The range is read off the access's own operands: what lies under them
   does not enter it. *)
Lemma crange_app : forall f dst stk below,
  (needs f <= length stk)%nat -> crange f dst (stk ++ below) = crange f dst stk.
Proof.
  intros f dst stk below H. destruct f; cbn [needs] in H.
  - destruct stk as [|a [|b [|c r]]]; cbn [length] in H; try lia. reflexivity.
  - destruct stk as [|a [|b [|c r]]]; cbn [length] in H; try lia. reflexivity.
  - destruct stk as [|a r]; cbn [length] in H; try lia. reflexivity.
  - destruct stk as [|a [|b r]]; cbn [length] in H; try lia. reflexivity.
  - reflexivity.
Qed.

Section Adequate.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* What a statement says of the run, in the run's own terms. `x`: the state
   the access is come to in. `lo`, `n`: the range it reads or writes.

   `WLen h _`: the range lies in the payload of the block local `h` points
   at, by the length that block's header holds in a memory the run had at
   an instruction (`y`).

   `WFresh _`: the range lies in a block of `sz` bytes at the address a call
   left, where `sz` is what was on top of the stack when the run came to
   that call (`y`; the call is the one the run made as its `cev y`-th).

   The proof takes `y` from the way to the access; the statement says only
   that it is a state of the run. *)
Definition says (w : why) (tr : trace) (x : cst) (lo n : Z) : Prop :=
  match w with
  | WLen h _ =>
      exists q y, In (q, y) tr
        /\ inside (mload (cmem y) 40 (u32 (cloc x h) + 4)) (cloc x h) lo n
  | WFresh _ =>
      exists q y sz, In (q, y) tr
        /\ hd_error (cstk y) = Some sz
        /\ inside (u32 sz) (oval O (cev y) 0%nat) lo n
  end.

(* A path read off the tree, and its statement proved: in EVERY run of the
   function's tree, each time control stands at the access with its operands
   on the stack, the range it reads or writes is where the statement says.

   `ns`: the function's tree (no two instructions at one byte). `suf`: the
   list headed by the path's first instruction, at byte `a`. `p`: the byte
   of the access. The run is any run: any state to start in, any fuel, any
   answers of the calls it makes (`O`). *)
Theorem adequate : forall calls alloc p fuel ns s tr o ff a suf wf ws fi dst w pl,
  run uo bo O fuel ns s = (tr, o) ->
  NoDup (poss ns) ->
  find ff a ns = Some suf ->
  has p suf = true ->
  walk calls alloc p wf suf [] = WFound ws fi ->
  pplan ws fi dst w = Some pl ->
  (forall L0 G mem ret hav jv uo' bo',
     (forall v a', 0 <= mem v 40 a' < M32) -> vc_body L0 G mem ret hav jv uo' bo' pl) ->
  forall x, In (p, x) tr ->
  (needs fi <= length (cstk x))%nat ->
  exists lo n, crange fi dst (cstk x) = Some (lo, n) /\ says w tr x lo n.
Proof.
  intros calls alloc p fuel ns s tr o ff a suf wf ws fi dst w pl Hr Hnd Hf Hh Hw Hp Hv x Hx Hlen.
  destruct (arrives uo bo O fuel ns s tr o Hr Hnd ff a suf Hf p x Hx (has_in p suf Hh))
    as (fuel' & sa & tr' & o' & Hr' & Hx' & Hhd & Hinc).
  pose (T := fun y : cst => exists q, In (q, y) tr').
  pose (H0 := mkH (fun _ => cglo sa) (fun _ => mload (cmem sa)) (fun _ => 0) (fun _ _ => 0) (fun _ => 0)).
  assert (Hrel0 : rel O T H0 sa (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, []) []).
  { cbn [rel]. refine (conj _ (conj _ (conj _ (conj _ (conj _ (conj _ (conj _ _))))))).
    - intro y. reflexivity.
    - rewrite app_nil_r. reflexivity.
    - reflexivity.
    - reflexivity.
    - lia.
    - lia.
    - intro k. left. reflexivity.
    - constructor. }
  pose proof (walk_sim uo bo O T calls alloc p fuel' wf suf [] sa tr' o' Hr'
                (find_nodup ff a ns suf Hf Hnd)
                (fun q y Hq => ex_intro _ q Hq)
                H0 (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, []) (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, []) []
                eq_refl (conj (le_n 0%nat) (le_n 0%nat)) Hrel0) as Hsim.
  rewrite Hw in Hsim. cbn [goal_for] in Hsim.
  destruct (Hsim x Hx') as (H' & c' & below' & Hrun & Hrel).
  destruct c' as [[[[[loc stk] v] mv] gv] log].
  destruct Hrel as (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA).
  assert (Hrange : forall k a', 0 <= hmem H' k 40 a' < M32).
  { intros k a'. destruct (HI k) as [E | (y & _ & E)]; rewrite E; apply mload32_range. }
  destruct (plan_sound (cloc sa) (hG H') (hmem H') (hret H') (hhav H') (hjv H') uo bo
              ws fi dst w pl (cstk sa) loc stk v mv gv log Hp
              (Hv (cloc sa) (hG H') (hmem H') (hret H') (hhav H') (hjv H') uo bo Hrange)
              Hrun) as (lo & n & Hc & Hcl).
  exists lo, n. split.
  - rewrite Hs in Hc. rewrite (crange_app fi dst (cstk x) below' Hlen) in Hc. exact Hc.
  - destruct w as [h vh | k]; cbn [claim] in Hcl; cbn [says].
    + rewrite (Hl h) in Hcl.
      destruct (HI vh) as [E | (y & (q & Hq) & E)]; rewrite E in Hcl.
      * exists p, x. split; [exact Hx | exact Hcl].
      * exists q, y. split; [exact (Hinc _ Hq) | exact Hcl].
    + destruct Hcl as (sz & Hin & Hins).
      unfold allocs in HA. rewrite Forall_forall in HA.
      destruct (HA (k, sz) Hin) as (Hk & y & (q & Hq) & Hy & E).
      cbn [fst snd] in Hy, E. rewrite E in Hins.
      exists q, y, sz. split; [exact (Hinc _ Hq) |]. split; [exact Hy | exact Hins].
Qed.

(* GuardPath.v's reading of a path's bytes, as an answer of `walk`'s kind. *)
Definition wres_of (d : option (list pin * fin)) : wres :=
  match d with
  | Some (ws, f) => WFound ws f
  | None => WBad
  end.

(* The same for a statement GuardPath.v's rule proved of a path's BYTES
   (`path_vc`), once the two readings of that path are the same: the one off
   the bytes of the window (`pdec`), and the one off the function's tree
   (`walk`). That they are the same is a computation, asked per path. *)
Theorem adequate_path : forall alloc p fuel ns s tr o ff a suf wf bs rest dst w,
  run uo bo O fuel ns s = (tr, o) ->
  NoDup (poss ns) ->
  find ff a ns = Some suf ->
  has p suf = true ->
  path_vc alloc bs rest dst w ->
  walk false alloc p wf suf [] = wres_of (pdec alloc (S (length bs + length rest)) bs rest []) ->
  exists ws fi,
    pdec alloc (S (length bs + length rest)) bs rest [] = Some (ws, fi)
    /\ forall x, In (p, x) tr ->
       (needs fi <= length (cstk x))%nat ->
       exists lo n, crange fi dst (cstk x) = Some (lo, n) /\ says w tr x lo n.
Proof.
  intros alloc p fuel ns s tr o ff a suf wf bs rest dst w Hr Hnd Hf Hh Hvc Hw.
  unfold path_vc in Hvc.
  destruct (pdec alloc (S (length bs + length rest)) bs rest []) as [[ws fi]|] eqn:Ed; [| contradiction].
  destruct (pplan ws fi dst w) as [pl|] eqn:Ep; [| contradiction].
  cbn [wres_of] in Hw.
  exists ws, fi. split; [reflexivity |]. intros x Hx Hlen.
  exact (adequate false alloc p fuel ns s tr o ff a suf wf ws fi dst w pl Hr Hnd Hf Hh Hw Ep Hvc x Hx Hlen).
Qed.

End Adequate.

Print Assumptions adequate.
Print Assumptions adequate_path.

(* ══ ASKED PER FUNCTION, PER PATH ═══════════════════════════════════════ *)

(* The bytes of a tree's instructions in the order they stand: each after
   the one before. A computation, asked once per function. *)
Fixpoint incb (l : list nat) : bool :=
  match l with
  | a :: r => match r with
              | b :: _ => Nat.ltb a b && incb r
              | [] => true
              end
  | [] => true
  end.

Lemma incb_lt : forall l a, incb (a :: l) = true -> forall q, In q l -> (a < q)%nat.
Proof.
  induction l as [|b r IH]; intros a H q Hq; [destruct Hq |].
  cbn [incb] in H. apply andb_prop in H. destruct H as [H1 H2]. apply Nat.ltb_lt in H1.
  destruct Hq as [<- | Hq]; [exact H1 |].
  pose proof (IH b H2 q Hq). lia.
Qed.

Lemma incb_nodup : forall l, incb l = true -> NoDup l.
Proof.
  induction l as [|a l IH]; intro H; [constructor |].
  constructor.
  - intro Hin. pose proof (incb_lt l a H a Hin). lia.
  - apply IH. destruct l as [|b r]; [reflexivity |].
    cbn [incb] in H. apply andb_prop in H. exact (proj2 H).
Qed.

(* ── one function, one path, every run ──

   GuardPath.v's `copy_into_fresh_block_written` is a statement about 27
   bytes: `local.get 0 ; i32.load 4 ; local.tee 1 ; call 7 ; local.set 2 ;
   local.get 2 ; i32.const 12 ; i32.add ; local.get 0 ; i32.const 12 ;
   i32.add ; local.get 1 ; memory.copy`. Here those bytes are a function's
   whole body (closed by its `end`), function 7 takes one number and leaves
   one, and the statement is about that function: however it is run, when
   control stands at the `memory.copy` (byte 23), the bytes written lie in a
   block of the size the allocator was handed, at the address it left. *)
Definition ex_window : list Z :=
  [ 32; 0; 40; 2; 4; 34; 1; 16; 7; 33; 2;
    32; 2; 65; 12; 106; 32; 0; 65; 12; 106; 32; 1;
    252; 10; 0; 0 ].

Definition ex_sig (x : Z) : option (nat * nat) :=
  if x =? 7 then Some (1%nat, 1%nat) else None.

Definition ex_tree : list node :=
  match parse_body ex_sig (fun _ => None) (ex_window ++ [11]) with
  | Some ns => ns
  | None => []
  end.

Example the_tree_is_read : length ex_tree = 13%nat.
Proof. vm_compute. reflexivity. Qed.

Example a_copy_into_a_fresh_block_in_every_run :
  forall uo bo O fuel s tr o,
    run uo bo O fuel ex_tree s = (tr, o) ->
    forall x, In (23%nat, x) tr ->
    (3 <= length (cstk x))%nat ->
    exists lo n, crange FCopy true (cstk x) = Some (lo, n) /\ says O (WFresh 0) tr x lo n.
Proof.
  intros uo bo O fuel s tr o Hr x Hx Hlen.
  assert (Hnd : NoDup (poss ex_tree)) by (apply incb_nodup; vm_compute; reflexivity).
  assert (Hf : find 1 0 ex_tree = Some ex_tree) by (vm_compute; reflexivity).
  assert (Hh : has 23 ex_tree = true) by (vm_compute; reflexivity).
  assert (Hw : walk false 7 23 40 ex_tree []
               = wres_of (pdec 7 (S (length ex_window + length (@nil Z))) ex_window [] []))
    by (vm_compute; reflexivity).
  destruct (adequate_path uo bo O 7 23 fuel ex_tree s tr o 1 0 ex_tree 40 ex_window [] true (WFresh 0)
              Hr Hnd Hf Hh copy_into_fresh_block_written Hw) as (ws & fi & Ed & Hfi).
  vm_compute in Ed. injection Ed as _ Efi. subst fi.
  exact (Hfi x Hx Hlen).
Qed.

(* Controls. The path's instructions as the tree gives them are not the
   bytes' when the tree is another function's: one instruction more before
   the copy (`i32.const 1 ; i32.add`: one byte more copied than asked for),
   and the two readings differ, so nothing is claimed of that function. *)
Definition ex_other : list node :=
  match parse_body ex_sig (fun _ => None)
          ([ 32; 0; 40; 2; 4; 34; 1; 16; 7; 33; 2;
             32; 2; 65; 12; 106; 32; 0; 65; 12; 106; 32; 1; 65; 1; 106;
             252; 10; 0; 0; 11 ]) with
  | Some ns => ns
  | None => []
  end.

Example another_function_is_not_read_as_this_path :
  walk false 7 26 40 ex_other []
  <> wres_of (pdec 7 (S (length ex_window + length (@nil Z))) ex_window [] []).
Proof. vm_compute. intro H. discriminate H. Qed.

(* And a function whose access sits in a loop is not read at all. *)
Definition ex_loop : list node :=
  match parse_body ex_sig (fun _ => None)
          [ 3; 64; 32; 0; 40; 2; 4; 26; 11; 11 ] with
  | Some ns => ns
  | None => []
  end.

Example an_access_in_a_loop_is_not_read :
  length ex_loop = 1%nat /\ walk false 7 4 40 ex_loop [] = WBad.
Proof. vm_compute. split; reflexivity. Qed.

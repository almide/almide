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

   `walk` reads paths made of: instructions that are not control, `br_if`
   (passed), a call of the allocator, a call of another function when the
   rule passes calls, a block entered, an `if` entered by either arm, an arm
   that ends in `unreachable` (passed), and a block, a loop or an `if`
   without a value that closes before the access (passed: what it may have
   written is forgotten, and GuardWasmFrame.v proves it wrote nothing else),
   and a loop entered (what its whole body may write is forgotten at its
   head: every turn starts in the state the loop was entered in but for
   that), and an `if` that leaves a value, passed (the value is the one the
   condition picks when both arms only compute, an unknown one otherwise).
   For any other shape `walk` answers `WBad`, and nothing is claimed of that
   path.

   Not here: that the tree is the function's (`parse_body` of its bytes),
   which the statement about a path says by computing it; the heap model
   (GuardPath.v lists it); and what GuardWasmRef.v lists as not modelled. *)

From Stdlib Require Import ZArith List Lia Bool PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef GuardWasmFrame.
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
  | QFConst z => PConst z :: acc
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

(* An arm that only computes, as GuardPath.v's `parm` reads one off the
   bytes: its instructions (onto `acc`), how many values it leaves, and the
   locals it assigned. `bad`: locals it may not read unless it assigned them
   itself first. A float constant is not among the instructions `parm`
   reads, so it is not among these either. *)
Fixpoint parm_tree (ns : list node) (acc : list pin) (depth : Z) (xs bad : list Z)
  : option (list pin * Z * list Z) :=
  match ns with
  | [] => Some (acc, depth, xs)
  | NPlain _ i :: r =>
      match i with
      | QGet x =>
          if inb x bad && negb (inb x xs) then None
          else parm_tree r (PGet x :: acc) (depth + 1) xs bad
      | QSet x => if 1 <=? depth then parm_tree r (PSet x :: acc) (depth - 1) (x :: xs) bad else None
      | QTee x => if 1 <=? depth then parm_tree r (PTee x :: acc) depth (x :: xs) bad else None
      | QGGet g => parm_tree r (PGlobal g :: acc) (depth + 1) xs bad
      | QConst z => parm_tree r (PConst z :: acc) (depth + 1) xs bad
      | QUn op => if 1 <=? depth then parm_tree r (PUn (uop_of op) :: acc) depth xs bad else None
      | QBin op => if 2 <=? depth then parm_tree r (PBin (bop_of op) :: acc) (depth - 1) xs bad else None
      | QLoad op off => if 1 <=? depth then parm_tree r (PLoad op off :: acc) depth xs bad else None
      | _ => None
      end
  | _ => None
  end.

(* Both arms of an `if` that leaves a value only compute (`pure_arms`). *)
Definition pure_tree (thn els : list node) (acc : list pin) : option (list pin * list Z) :=
  match parm_tree thn acc 0 [] [] with
  | Some (acc1, d1, xs1) =>
      if d1 =? 1 then
        match parm_tree els acc1 0 [] xs1 with
        | Some (acc2, d2, xs2) => if d2 =? 1 then Some (acc2, xs1 ++ xs2) else None
        | None => None
        end
      else None
  | None => None
  end.

(* What the path machine runs after both arms: the pick, then the locals
   either arm assigned are forgotten (when there are any). *)
Definition pick_tail (txs : list Z) (acc2 : list pin) : list pin :=
  match txs with
  | [] => PPick :: acc2
  | _ :: _ => PHavoc txs false false false :: PPick :: acc2
  end.

Definition pick_forget (txs : list Z) : list pin :=
  match txs with
  | [] => []
  | _ :: _ => [PHavoc txs false false false]
  end.

Lemma pick_tail_rev : forall txs acc2,
  rev (pick_tail txs acc2) = rev acc2 ++ [PPick] ++ pick_forget txs.
Proof.
  intros txs acc2. destruct txs; cbn [pick_tail pick_forget rev app].
  - reflexivity.
  - rewrite <- app_assoc. reflexivity.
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
          | NBlock pos res body =>
              if Nat.eqb pos p then WBad
              else if has p body then
                match walk f body acc with
                | WFound ws fi => WFound ws fi
                | _ => WBad
                end
              else
                (* passed: what it may have written is forgotten *)
                match wsum f body ([], false, false) with
                | Some (xs, m, g) => walk f r (PHavoc xs m g res :: acc)
                | None => WBad
                end
          | NLoop pos res body =>
              if Nat.eqb pos p then WBad
              else if has p body then
                (* entered: whichever turn of the loop this is, what the
                   whole body may write is forgotten at its head *)
                match wsum f body ([], false, false) with
                | Some (xs, m, g) =>
                    match walk f body (PHavoc xs m g false :: acc) with
                    | WFound ws fi => WFound ws fi
                    | _ => WBad
                    end
                | None => WBad
                end
              else
                match wsum f body ([], false, false) with
                | Some (xs, m, g) => walk f r (PHavoc xs m g res :: acc)
                | None => WBad
                end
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
                | [] =>
                    if negb res && negb he && abort_arm thn then walk f r (PZero :: acc)
                    else if negb res then
                      (* passed, one arm: the condition is taken, then as a block *)
                      match wsum f thn ([], false, false) with
                      | Some (xs, m, g) => walk f r (PHavoc xs m g false :: PDrop :: acc)
                      | None => WBad
                      end
                    else WBad
                | _ :: _ =>
                    if negb res then
                      match wsum f thn ([], false, false) with
                      | Some a1 =>
                          match wsum f els a1 with
                          | Some (xs, m, g) => walk f r (PHavoc xs m g false :: PDrop :: acc)
                          | None => WBad
                          end
                      | None => WBad
                      end
                    else
                      (* it leaves a value: the one the condition picks when
                         both arms only compute, an unknown one otherwise *)
                      match pure_tree thn els acc with
                      | Some (acc2, txs) => walk f r (pick_tail txs acc2)
                      | None =>
                          match wsum f thn ([], false, false) with
                          | Some a1 =>
                              match wsum f els a1 with
                              | Some (xs, m, g) => walk f r (PHavoc xs m g true :: PDrop :: acc)
                              | None => WBad
                              end
                          | None => WBad
                          end
                      end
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

Definition set_hav (H : hist) (k : nat) (h : Z -> Z) : hist :=
  mkH (hG H) (hmem H) (hret H) (fun j => if Nat.eqb j k then h else hhav H j) (hjv H).

Lemma agree_set_hav : forall v H k h, (v <= k)%nat -> agree v H (set_hav H k h).
Proof.
  intros v H k h Hk. split; intros j Hj; cbn [set_hav hG hmem hret hhav hjv].
  - split; reflexivity.
  - rewrite (neqb_lt j k ltac:(lia)). repeat split; reflexivity.
Qed.

(* The surroundings after a block the path passed, at event `v`: every local
   as the run then has it, the value the block left, and, where the block
   may have written them, the memory and the globals the run then has under
   a new number. *)
Definition after_block (H : hist) (v : nat) (m g : bool) (s1 : cst) (j : Z) : hist :=
  let H1 := set_jv (set_hav H v (cloc s1)) v j in
  let H2 := if g then set_glo H1 (S v) (cglo s1) else H1 in
  if m then set_mem H2 (S v) (mload (cmem s1)) else H2.

Ltac after_done :=
  intros; unfold after_block;
  repeat match goal with |- context [if ?b then _ else _] => is_var b; destruct b end;
  cbn [set_mem set_glo set_jv set_hav hhav hjv hmem hG hret];
  rewrite ?Nat.eqb_refl; reflexivity.

Lemma agree_after : forall H v m g s1 j, agree v H (after_block H v m g s1 j).
Proof.
  intros H v m g s1 j. unfold after_block.
  assert (A1 : agree v H (set_jv (set_hav H v (cloc s1)) v j)).
  { eapply agree_trans; [apply agree_set_hav | apply agree_set_jv]; lia. }
  assert (A2 : agree v H (set_glo (set_jv (set_hav H v (cloc s1)) v j) (S v) (cglo s1))).
  { apply (agree_trans v H _ _ A1). apply agree_set_glo. lia. }
  destruct g, m; cbv beta iota zeta.
  - apply (agree_trans v H _ _ A2). apply agree_set_mem. lia.
  - exact A2.
  - apply (agree_trans v H _ _ A1). apply agree_set_mem. lia.
  - exact A1.
Qed.

Lemma after_hav : forall H v m g s1 j, hhav (after_block H v m g s1 j) v = cloc s1.
Proof. after_done. Qed.

Lemma after_jv : forall H v m g s1 j, hjv (after_block H v m g s1 j) v = j.
Proof. after_done. Qed.

Lemma after_ret : forall H v m g s1 j k, hret (after_block H v m g s1 j) k = hret H k.
Proof. after_done. Qed.

Lemma after_mem_new : forall H v g s1 j, hmem (after_block H v true g s1 j) (S v) = mload (cmem s1).
Proof. after_done. Qed.

Lemma after_mem_old : forall H v g s1 j k, hmem (after_block H v false g s1 j) k = hmem H k.
Proof. after_done. Qed.

Lemma after_glo_new : forall H v m s1 j, hG (after_block H v m true s1 j) (S v) = cglo s1.
Proof. after_done. Qed.

Lemma after_glo_old : forall H v m s1 j k, hG (after_block H v m false s1 j) k = hG H k.
Proof. after_done. Qed.

(* ══ THE TWO MACHINES, SIDE BY SIDE ════════════════════════════════════ *)

(* The bytes at which a tree calls function `alloc`. *)
Fixpoint aposs1 (alloc : Z) (n : node) : list nat :=
  match n with
  | NCall pos x _ _ => if x =? alloc then [pos] else []
  | NBlock _ _ body => flat_map (aposs1 alloc) body
  | NLoop _ _ body => flat_map (aposs1 alloc) body
  | NIf _ _ _ thn els => flat_map (aposs1 alloc) thn ++ flat_map (aposs1 alloc) els
  | _ => []
  end.

Definition aposs (alloc : Z) (ns : list node) : list nat := flat_map (aposs1 alloc) ns.

Lemma aposs_rest : forall alloc n r q, In q (aposs alloc r) -> In q (aposs alloc (n :: r)).
Proof. intros alloc n r q H. unfold aposs in *. cbn [flat_map]. apply in_or_app. right. exact H. Qed.

Lemma aposs_block : forall alloc pos res body r q,
  In q (aposs alloc body) -> In q (aposs alloc (NBlock pos res body :: r)).
Proof. intros alloc pos res body r q H. unfold aposs in *. cbn [flat_map]. apply in_or_app. left. exact H. Qed.

Lemma aposs_loop : forall alloc pos res body r q,
  In q (aposs alloc body) -> In q (aposs alloc (NLoop pos res body :: r)).
Proof. intros alloc pos res body r q H. unfold aposs in *. cbn [flat_map]. apply in_or_app. left. exact H. Qed.

Lemma aposs_then : forall alloc pos res he thn els r q,
  In q (aposs alloc thn) -> In q (aposs alloc (NIf pos res he thn els :: r)).
Proof.
  intros alloc pos res he thn els r q H. unfold aposs in *. cbn [flat_map]. apply in_or_app. left.
  change (In q (flat_map (aposs1 alloc) thn ++ flat_map (aposs1 alloc) els)).
  apply in_or_app. left. exact H.
Qed.

Lemma aposs_else : forall alloc pos res he thn els r q,
  In q (aposs alloc els) -> In q (aposs alloc (NIf pos res he thn els :: r)).
Proof.
  intros alloc pos res he thn els r q H. unfold aposs in *. cbn [flat_map]. apply in_or_app. left.
  change (In q (flat_map (aposs1 alloc) thn ++ flat_map (aposs1 alloc) els)).
  apply in_or_app. right. exact H.
Qed.

Lemma aposs_call : forall alloc pos fx np nr r,
  (fx =? alloc) = true -> In pos (aposs alloc (NCall pos fx np nr :: r)).
Proof.
  intros alloc pos fx np nr r E. unfold aposs. cbn [flat_map]. apply in_or_app. left.
  change (In pos (if fx =? alloc then [pos] else [])). rewrite E. left. reflexivity.
Qed.

(* The list `find` gives is part of the tree it was looked for in. *)
Lemma find_aposs : forall alloc fuel a ns suf,
  find fuel a ns = Some suf -> incl (aposs alloc suf) (aposs alloc ns).
Proof.
  intro alloc. induction fuel as [|f IH]; intros a ns suf H; cbn [find] in H; [discriminate H |].
  destruct ns as [|n r]; [discriminate H |].
  destruct (Nat.eqb (npos n) a).
  - injection H as <-. apply incl_refl.
  - unfold aposs. cbn [flat_map]. intros x Hx. apply in_or_app.
    destruct n as [pos i | pos res body | pos res body | pos res he thn els | pos l | pos l
                  | pos ls d | pos | pos | pos fx np nr | pos np nr wm];
      try (right; exact (IH a r suf H x Hx)).
    + destruct (find f a body) as [s0|] eqn:Eb.
      * injection H as ->. left. exact (IH a body suf Eb x Hx).
      * right. exact (IH a r suf H x Hx).
    + destruct (find f a body) as [s0|] eqn:Eb.
      * injection H as ->. left. exact (IH a body suf Eb x Hx).
      * right. exact (IH a r suf H x Hx).
    + destruct (find f a thn) as [s0|] eqn:Et.
      * injection H as ->. left.
        change (In x (flat_map (aposs1 alloc) thn ++ flat_map (aposs1 alloc) els)).
        apply in_or_app. left. exact (IH a thn suf Et x Hx).
      * destruct (find f a els) as [s1|] eqn:Ee.
        -- injection H as ->. left.
           change (In x (flat_map (aposs1 alloc) thn ++ flat_map (aposs1 alloc) els)).
           apply in_or_app. right. exact (IH a els suf Ee x Hx).
        -- right. exact (IH a r suf H x Hx).
Qed.

Section Sim.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* The states the run came to an instruction in (the events of its trace). *)
Variable T : cst -> Prop.

(* The states the run came to a call of the allocator in. *)
Variable AC : cst -> Prop.

(* Every memory the surroundings hold is one the run had: the one it has now
   (`s`), or the one an instruction was come to in. *)
Definition snaps (H : hist) (s : cst) : Prop :=
  forall k, hmem H k = mload (cmem s) \/ exists y, T y /\ hmem H k = mload (cmem y).

(* Every allocation the path machine recorded was a call of the allocator the
   run made: it was handed the size recorded, and the address recorded is
   what that call left. And it was made BEFORE the state the machine now
   stands for: the run had made fewer calls when it came to it (`b`: the
   number of calls the run has made now). *)
Definition alloc1 (H : hist) (v b : nat) (e : nat * Z) : Prop :=
  (fst e < v)%nat
  /\ exists y, T y /\ AC y /\ hd_error (cstk y) = Some (snd e) /\ hret H (fst e) = oval O (cev y) 0%nat
               /\ (cev y < b)%nat.

Definition allocs (H : hist) (log : list (nat * Z)) (v b : nat) : Prop :=
  Forall (alloc1 H v b) log.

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
  /\ allocs H log v (cev s).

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
Lemma allocs_keep : forall H H' log v v' b,
  allocs H log v b -> (v <= v')%nat ->
  (forall k, (k < v)%nat -> hret H' k = hret H k) ->
  allocs H' log v' b.
Proof.
  intros H H' log v v' b HA Hle Hr. unfold allocs in *.
  induction HA as [|[k sz] l (Hk & y & Ty & Ay & Hy & E & Hb) _ IH]; constructor; [| exact IH].
  cbn [fst snd] in *.
  split; [cbn [fst]; lia |]. exists y. split; [exact Ty |]. split; [exact Ay |]. split; [exact Hy |].
  split; [| exact Hb].
  cbn [fst]. rewrite (Hr k Hk). exact E.
Qed.

Arguments allocs_keep H H' log v v' {b}.

(* The run has made more calls since: the allocations were before. *)
Lemma allocs_later : forall H log v b b',
  allocs H log v b -> (b <= b')%nat -> allocs H log v b'.
Proof.
  intros H log v b b' HA Hle. unfold allocs in *.
  induction HA as [|[k sz] l (Hk & y & Ty & Ay & Hy & E & Hb) _ IH]; constructor; [| exact IH].
  split; [exact Hk |]. exists y. split; [exact Ty |]. split; [exact Ay |]. split; [exact Hy |].
  split; [exact E | lia].
Qed.

Lemma allocs_cons : forall H log v b k sz,
  alloc1 H v b (k, sz) -> allocs H log v b -> allocs H ((k, sz) :: log) v b.
Proof. intros H log v b k sz H1 H2. constructor; assumption. Qed.

Arguments allocs_cons H log v {b} k sz.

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
  - (* a float constant *)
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

(* A block, a loop or an `if` the path passes. The run came out of it at `s1`
   with its values `vals` on the stack `outer` it was entered on, and wrote
   nothing but what `xs`, `m`, `g` list: the path machine's forgetting stands
   for it, in surroundings that hold what the run then has. *)
Lemma havoc_sim0 : forall xs m g (res : bool) s s1 vals outer H loc v mv gv log below,
  T s -> snaps H s ->
  (forall x, inb x xs = false -> loc x = cloc s1 x) ->
  (m = false -> hmem H mv = mload (cmem s1)) ->
  (g = false -> hG H gv = cglo s1) ->
  (m = false -> cmem s1 = cmem s) ->
  (mv <= v)%nat -> (gv <= v)%nat -> allocs H log v (cev s1) ->
  length vals = arity res -> cstk s1 = vals ++ outer ->
  exists H' c',
    agree v H H'
    /\ hrun uo bo H' [PHavoc xs m g res] (loc, outer ++ below, v, mv, gv, log) = Some c'
    /\ rel H' s1 c' below.
Proof.
  intros xs m g res s s1 vals outer H loc v mv gv log below HT HI Hl Hm Hg Fm Wm Wg HA Hlen Hstk.
  set (H' := after_block H v m g s1 (hd 0 vals)).
  exists H', (fun y => if inb y xs then hhav H' v y else loc y,
              (if res then hjv H' v :: outer ++ below else outer ++ below),
              S v, (if m then S v else mv), (if g then S v else gv), log).
  split; [apply agree_after |]. split; [reflexivity |].
  rel_split.
  - intro x. unfold H'. rewrite after_hav. destruct (inb x xs) eqn:E; [reflexivity |].
    exact (Hl x E).
  - unfold H'. rewrite after_jv, Hstk.
    destruct res; cbn [arity] in Hlen.
    + destruct vals as [|a [|b r]]; cbn [length] in Hlen; try discriminate Hlen. reflexivity.
    + destruct vals; [reflexivity | discriminate Hlen].
  - unfold H'. destruct m.
    + apply after_mem_new.
    + rewrite after_mem_old. exact (Hm eq_refl).
  - unfold H'. destruct g.
    + apply after_glo_new.
    + rewrite after_glo_old. exact (Hg eq_refl).
  - destruct m; lia.
  - destruct g; lia.
  - unfold H', after_block. destruct m.
    + destruct g; cbv beta iota zeta; exact (snaps_set_mem _ s s1 (S v) _ HI HT eq_refl).
    + destruct g; cbv beta iota zeta; exact (snaps_keep H s s1 HI (Fm eq_refl)).
  - apply (allocs_keep H _ log v (S v) HA); [lia |]. intros k Hk. unfold H'. apply after_ret.
Qed.

Lemma havoc_sim : forall xs m g (res : bool) s s1 vals outer H loc v mv gv log below,
  T s ->
  (forall x, loc x = cloc s x) ->
  hmem H mv = mload (cmem s) -> hG H gv = cglo s ->
  (mv <= v)%nat -> (gv <= v)%nat -> snaps H s -> allocs H log v (cev s1) ->
  framed (xs, m, g) s s1 ->
  length vals = arity res -> cstk s1 = vals ++ outer ->
  exists H' c',
    agree v H H'
    /\ hrun uo bo H' [PHavoc xs m g res] (loc, outer ++ below, v, mv, gv, log) = Some c'
    /\ rel H' s1 c' below.
Proof.
  intros xs m g res s s1 vals outer H loc v mv gv log below HT Hl Hm Hg Wm Wg HI HA
         (Fx & Fm & Fg) Hlen Hstk.
  apply (havoc_sim0 xs m g res s s1 vals outer H loc v mv gv log below HT HI); try assumption.
  - intros x E. rewrite (Hl x). symmetry. exact (Fx x E).
  - intro E. rewrite Hm, (Fm E). reflexivity.
  - intro E. rewrite Hg, (Fg E). reflexivity.
Qed.

(* ── an `if` whose arms only compute ──

   GuardPath.v reads such an `if` as: the first arm's instructions, then the
   second's, both on the path machine, and the value picked by the
   condition. The run took one arm. The arm it took, the machine mirrors
   (`arm_mirror`): the same values, the same locals. The other arm the
   machine runs alone, and it changes nothing but the locals it assigns
   (`arm_mirror` again, from the machine's own state); the second arm is
   not let read a local the first assigned, and after both every local
   either assigned is forgotten. *)
Fixpoint arm_exec (ns : list node) (s : cst) : option cst :=
  match ns with
  | [] => Some s
  | NPlain _ i :: r =>
      match pstep1 uo bo i s with
      | Some s' => arm_exec r s'
      | None => None
      end
  | _ => None
  end.

Lemma parm_xs_mono : forall ns acc d xs bad acc' d' xs',
  parm_tree ns acc d xs bad = Some (acc', d', xs') ->
  forall y, inb y xs = true -> inb y xs' = true.
Proof.
  induction ns as [|n r IH]; intros acc d xs bad acc' d' xs' P y Hy; cbn [parm_tree] in P.
  - injection P as _ _ <-. exact Hy.
  - destruct n as [pos i| | | | | | | | | |]; try discriminate P.
    destruct i; try discriminate P;
      repeat match type of P with
             | (if ?b then _ else _) = _ => destruct b; try discriminate P
             end;
      apply (IH _ _ _ _ _ _ _ P y); try exact Hy; cbn [inb]; rewrite Hy; apply orb_true_r.
Qed.

(* A run of such an arm is `arm_exec`, when it has the fuel. *)
Lemma run_arm : forall ns acc d xs bad R,
  parm_tree ns acc d xs bad = Some R ->
  forall fuel s t o, run uo bo O fuel ns s = (t, o) ->
  o = OFuel \/ match arm_exec ns s with Some s' => o = ONext s' | None => o = OTrap end.
Proof.
  induction ns as [|n r IH]; intros acc d xs bad R P fuel s t o Hr.
  - destruct fuel; cbn [run] in Hr; injection Hr as _ <-; [left | right]; reflexivity.
  - destruct fuel as [|f]; cbn [run] in Hr; [injection Hr as _ <-; left; reflexivity |].
    cbn [parm_tree] in P. destruct n as [pos i| | | | | | | | | |]; try discriminate P.
    cbn [node_run] in Hr. cbn [arm_exec].
    destruct (pstep1 uo bo i s) as [s'|] eqn:Ei; cbv beta iota in Hr.
    + destruct (run uo bo O f r s') as [t2 o2] eqn:E2. injection Hr as _ <-.
      destruct i; try discriminate P;
        repeat match type of P with
               | (if ?b then _ else _) = _ => destruct b; try discriminate P
               end;
        exact (IH _ _ _ _ _ P f s' t2 o2 E2).
    + injection Hr as _ <-. right. reflexivity.
Qed.

Lemma arm_mirror : forall ns acc depth xs bad acc' d' xs',
  parm_tree ns acc depth xs bad = Some (acc', d', xs') ->
  forall H s loc base v mv gv log,
    Z.of_nat (length (cstk s)) = depth ->
    (forall x, inb x bad && negb (inb x xs) = false -> loc x = cloc s x) ->
    hmem H mv = mload (cmem s) -> hG H gv = cglo s ->
    exists s' ws loc',
      arm_exec ns s = Some s'
      /\ rev acc' = rev acc ++ ws
      /\ hrun uo bo H ws (loc, cstk s ++ base, v, mv, gv, log) = Some (loc', cstk s' ++ base, v, mv, gv, log)
      /\ Z.of_nat (length (cstk s')) = d'
      /\ cmem s' = cmem s /\ cglo s' = cglo s
      /\ (forall x, inb x bad && negb (inb x xs') = false -> loc' x = cloc s' x)
      /\ (forall x, inb x xs' = false -> loc' x = loc x).
Proof.
  induction ns as [|n r IH]; intros acc depth xs bad acc' d' xs' P H s loc base v mv gv log Hd Hgood Hm Hg;
    cbn [parm_tree] in P.
  - injection P as <- <- <-. exists s, [], loc.
    split; [reflexivity |]. split; [rewrite app_nil_r; reflexivity |]. split; [reflexivity |].
    split; [exact Hd |]. split; [reflexivity |]. split; [reflexivity |]. split; [exact Hgood |].
    intros; reflexivity.
  - destruct n as [pos i| | | | | | | | | |]; try discriminate P.
    (* one instruction, then the rest by induction *)
    assert (Hstep : forall pin s1 loc1 d1 xs1,
              parm_tree r (pin :: acc) d1 xs1 bad = Some (acc', d', xs') ->
              pstep1 uo bo i s = Some s1 ->
              hrun uo bo H [pin] (loc, cstk s ++ base, v, mv, gv, log)
              = Some (loc1, cstk s1 ++ base, v, mv, gv, log) ->
              Z.of_nat (length (cstk s1)) = d1 ->
              (forall x, inb x bad && negb (inb x xs1) = false -> loc1 x = cloc s1 x) ->
              cmem s1 = cmem s -> cglo s1 = cglo s ->
              (forall x, inb x xs1 = false -> loc1 x = loc x) ->
              exists s' ws loc',
                arm_exec (NPlain pos i :: r) s = Some s'
                /\ rev acc' = rev acc ++ ws
                /\ hrun uo bo H ws (loc, cstk s ++ base, v, mv, gv, log)
                   = Some (loc', cstk s' ++ base, v, mv, gv, log)
                /\ Z.of_nat (length (cstk s')) = d'
                /\ cmem s' = cmem s /\ cglo s' = cglo s
                /\ (forall x, inb x bad && negb (inb x xs') = false -> loc' x = cloc s' x)
                /\ (forall x, inb x xs' = false -> loc' x = loc x)).
    { intros pin s1 loc1 d1 xs1 P1 Ei Hrun1 Hd1 Hgood1 Em Eg Hfr1.
      assert (Hm1 : hmem H mv = mload (cmem s1)) by (rewrite Em; exact Hm).
      assert (Hg1 : hG H gv = cglo s1) by (rewrite Eg; exact Hg).
      destruct (IH (pin :: acc) d1 xs1 bad acc' d' xs' P1 H s1 loc1 base v mv gv log Hd1 Hgood1 Hm1 Hg1)
        as (s' & ws & loc' & A & B & C & D & E & F & G & K).
      exists s', (pin :: ws), loc'.
      split; [cbn [arm_exec]; rewrite Ei; exact A |].
      split; [rewrite B; cbn [rev]; rewrite <- app_assoc; reflexivity |].
      split; [change (pin :: ws) with ([pin] ++ ws); rewrite hrun_app, Hrun1; exact C |].
      split; [exact D |]. split; [rewrite E; exact Em |]. split; [rewrite F; exact Eg |].
      split; [exact G |].
      intros x Hx. rewrite (K x Hx). apply Hfr1.
      destruct (inb x xs1) eqn:Ex; [| reflexivity].
      rewrite (parm_xs_mono _ _ _ _ _ _ _ _ P1 x Ex) in Hx. discriminate Hx. }
    destruct i; try discriminate P.
    + (* local.get *)
      destruct (inb x bad && negb (inb x xs)) eqn:Eb; [discriminate P |].
      apply (Hstep (PGet x) (with_stk s (cloc s x :: cstk s)) loc (depth + 1) xs P); try reflexivity.
      * unfold hrun. cbn [qrun qstep with_stk cstk app]. rewrite (Hgood x Eb). reflexivity.
      * cbn [with_stk cstk length]. lia.
      * exact Hgood.
    + (* local.set *)
      destruct (1 <=? depth) eqn:E1; [| discriminate P]. apply Z.leb_le in E1.
      destruct (cstk s) as [|a rs] eqn:Es; [cbn [length] in Hd; lia |].
      apply (Hstep (PSet x) (mkC (upd_loc (cloc s) x a) rs (cmem s) (cglo s) (cev s))
                   (upd_loc loc x a) (depth - 1) (x :: xs) P); try reflexivity.
      * cbn [pstep1]. rewrite Es. reflexivity.
      * cbn [cstk length] in *. lia.
      * intros y Hy. cbn [cloc]. unfold upd_loc. destruct (x =? y) eqn:Exy; [reflexivity |].
        apply Hgood. cbn [inb] in Hy. rewrite Exy in Hy. exact Hy.
      * intros y Hy. cbn [inb] in Hy. apply orb_false_iff in Hy. destruct Hy as [Hy _].
        unfold upd_loc. rewrite Hy. reflexivity.
    + (* local.tee *)
      destruct (1 <=? depth) eqn:E1; [| discriminate P]. apply Z.leb_le in E1.
      destruct (cstk s) as [|a rs] eqn:Es; [cbn [length] in Hd; lia |].
      apply (Hstep (PTee x) (mkC (upd_loc (cloc s) x a) (a :: rs) (cmem s) (cglo s) (cev s))
                   (upd_loc loc x a) depth (x :: xs) P); try reflexivity.
      * cbn [pstep1]. rewrite Es. reflexivity.
      * cbn [cstk]. exact Hd.
      * intros y Hy. cbn [cloc]. unfold upd_loc. destruct (x =? y) eqn:Exy; [reflexivity |].
        apply Hgood. cbn [inb] in Hy. rewrite Exy in Hy. exact Hy.
      * intros y Hy. cbn [inb] in Hy. apply orb_false_iff in Hy. destruct Hy as [Hy _].
        unfold upd_loc. rewrite Hy. reflexivity.
    + (* global.get *)
      apply (Hstep (PGlobal g) (with_stk s (cglo s g :: cstk s)) loc (depth + 1) xs P); try reflexivity.
      * unfold hrun. cbn [qrun qstep with_stk cstk app]. rewrite Hg. reflexivity.
      * cbn [with_stk cstk length]. lia.
      * exact Hgood.
    + (* a constant *)
      apply (Hstep (PConst z) (with_stk s (z :: cstk s)) loc (depth + 1) xs P); try reflexivity.
      * cbn [with_stk cstk length]. lia.
      * exact Hgood.
    + (* unary *)
      destruct (1 <=? depth) eqn:E1; [| discriminate P]. apply Z.leb_le in E1.
      destruct (cstk s) as [|a rs] eqn:Es; [cbn [length] in Hd; lia |].
      apply (Hstep (PUn (uop_of op)) (with_stk s (usem uo (uop_of op) a :: rs)) loc depth xs P);
        try reflexivity.
      * cbn [pstep1]. rewrite Es. reflexivity.
      * cbn [with_stk cstk length] in *. exact Hd.
      * exact Hgood.
    + (* binary *)
      destruct (2 <=? depth) eqn:E1; [| discriminate P]. apply Z.leb_le in E1.
      destruct (cstk s) as [|b [|a rs]] eqn:Es; [cbn [length] in Hd; lia | cbn [length] in Hd; lia |].
      apply (Hstep (PBin (bop_of op)) (with_stk s (bsem bo (bop_of op) a b :: rs)) loc (depth - 1) xs P);
        try reflexivity.
      * cbn [pstep1]. rewrite Es. reflexivity.
      * cbn [with_stk cstk length] in *. lia.
      * exact Hgood.
    + (* load *)
      destruct (1 <=? depth) eqn:E1; [| discriminate P]. apply Z.leb_le in E1.
      destruct (cstk s) as [|a rs] eqn:Es; [cbn [length] in Hd; lia |].
      apply (Hstep (PLoad op off) (with_stk s (mload (cmem s) op (u32 a + off) :: rs)) loc depth xs P);
        try reflexivity.
      * cbn [pstep1]. rewrite Es. reflexivity.
      * unfold hrun. cbn [qrun qstep with_stk cstk app]. rewrite Hm. reflexivity.
      * cbn [with_stk cstk length] in *. exact Hd.
      * exact Hgood.
Qed.

Lemma inb_app : forall x a b, inb x (a ++ b) = inb x a || inb x b.
Proof.
  intros x a b. induction a as [|y r IH]; cbn [app inb]; [reflexivity |].
  rewrite IH. apply orb_assoc.
Qed.

Lemma hrun_cat : forall H ws1 ws2 c c1 c2,
  hrun uo bo H ws1 c = Some c1 -> hrun uo bo H ws2 c1 = Some c2 ->
  hrun uo bo H (ws1 ++ ws2) c = Some c2.
Proof. intros H ws1 ws2 c c1 c2 E1 E2. rewrite hrun_app, E1. exact E2. Qed.

Lemma pick_sim : forall f pos he thn els s t1 s1 acc acc2 txs H c below,
  node_run uo bo O (run uo bo O f) (NIf pos true he thn els) s = (t1, ONext s1) ->
  pure_tree thn els acc = Some (acc2, txs) ->
  T s -> rel H s c below ->
  exists ws H' c',
    rev (pick_tail txs acc2) = rev acc ++ ws
    /\ agree (cver c) H H'
    /\ hrun uo bo H' ws c = Some c'
    /\ rel H' s1 c' below.
Proof.
  intros f pos he thn els s t1 s1 acc acc2 txs H c below E Hp HT Hrel.
  assert (Hcev : (cev s <= cev s1)%nat).
  { destruct (node_calls_rise uo bo O f _ s t1 _ E) as [_ Hc]. apply Hc. reflexivity. }
  unfold pure_tree in Hp.
  destruct (parm_tree thn acc 0 [] []) as [[[acc1 d1] xs1]|] eqn:P1; [| discriminate Hp].
  destruct (d1 =? 1) eqn:D1; [| discriminate Hp]. apply Z.eqb_eq in D1. subst d1.
  destruct (parm_tree els acc1 0 [] xs1) as [[[acc2' d2] xs2]|] eqn:P2; [| discriminate Hp].
  destruct (d2 =? 1) eqn:D2; [| discriminate Hp]. apply Z.eqb_eq in D2. subst d2.
  injection Hp as -> <-.
  cbn [node_run] in E.
  destruct (cstk s) as [|cv st] eqn:Es; [injection E as _ E; discriminate E |].
  destruct (run uo bo O f (if u32 cv =? 0 then els else thn) (with_stk s [])) as [t ob] eqn:Eb.
  injection E as _ E.
  destruct c as [[[[[loc stk] v] mv] gv] log].
  destruct Hrel as (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA).
  rewrite Es in Hs. cbn [app] in Hs. subst stk.
  (* the end: the value picked on the stack, the locals the run's but for
     those an arm assigned *)
  assert (Hfin : forall val loc2 sA ws12,
            cstk sA = [val] -> cmem sA = cmem s -> cglo sA = cglo s ->
            with_stk sA ([val] ++ st) = s1 ->
            (forall x, inb x (xs1 ++ xs2) = false -> loc2 x = cloc sA x) ->
            rev acc2 = rev acc ++ ws12 ->
            hrun uo bo H (ws12 ++ [PPick]) (loc, cv :: st ++ below, v, mv, gv, log)
            = Some (loc2, val :: st ++ below, v, mv, gv, log) ->
            exists ws H' c',
              rev (pick_tail (xs1 ++ xs2) acc2) = rev acc ++ ws
              /\ agree v H H'
              /\ hrun uo bo H' ws (loc, cv :: st ++ below, v, mv, gv, log) = Some c'
              /\ rel H' s1 c' below).
  { intros val loc2 sA ws12 Ek Em Eg <- Hloc Erev Hpre.
    assert (Hend : exists H' c',
              agree v H H'
              /\ hrun uo bo H' (pick_forget (xs1 ++ xs2)) (loc2, val :: st ++ below, v, mv, gv, log) = Some c'
              /\ rel H' (with_stk sA ([val] ++ st)) c' below).
    { destruct (xs1 ++ xs2) as [|x0 xr] eqn:Etx; cbn [pick_forget].
      - exists H, (loc2, val :: st ++ below, v, mv, gv, log).
        split; [apply agree_refl |]. split; [reflexivity |].
        rel_split.
        + intro x. exact (Hloc x eq_refl).
        + reflexivity.
        + cbn [with_stk cmem]. rewrite Em. exact Hm.
        + cbn [with_stk cglo]. rewrite Eg. exact Hg.
        + exact Wm.
        + exact Wg.
        + exact (snaps_keep H s _ HI Em).
        + exact (allocs_later H log v _ _ HA Hcev).
      - apply (havoc_sim0 (x0 :: xr) false false false s (with_stk sA ([val] ++ st)) [] (val :: st)
                 H loc2 v mv gv log below HT HI).
        + exact Hloc.
        + intros _. cbn [with_stk cmem]. rewrite Em. exact Hm.
        + intros _. cbn [with_stk cglo]. rewrite Eg. exact Hg.
        + intros _. exact Em.
        + exact Wm.
        + exact Wg.
        + exact (allocs_later H log v _ _ HA Hcev).
        + reflexivity.
        + reflexivity. }
    destruct Hend as (H' & c' & Ha & Hh & Hr').
    exists ((ws12 ++ [PPick]) ++ pick_forget (xs1 ++ xs2)), H', c'.
    split; [rewrite pick_tail_rev, Erev, <- !app_assoc; reflexivity |].
    split; [exact Ha |]. split; [| exact Hr'].
    apply (hrun_cat H' _ _ _ _ _ (hrun_agree uo bo H H' _ _ _ Hpre (conj Wm Wg) Ha) Hh). }
  destruct (u32 cv =? 0) eqn:Ez.
  - (* the second arm ran: the first on the machine alone, the second with the run *)
    destruct (arm_mirror thn acc 0 [] [] acc1 1 xs1 P1 H (mkC loc [] (cmem s) (cglo s) (cev s)) loc
                (cv :: st ++ below) v mv gv log eq_refl (fun x _ => eq_refl) Hm Hg)
      as (sG & ws1 & loc1 & _ & R1 & G1 & L1 & _ & _ & _ & K1).
    destruct (cstk sG) as [|a [|a' rG]] eqn:EsG; cbn [length] in L1; try lia.
    assert (Hgood2 : forall x, inb x xs1 && negb (inb x []) = false -> loc1 x = cloc (with_stk s []) x).
    { intros x Hx. cbn [inb negb] in Hx. rewrite andb_true_r in Hx.
      rewrite (K1 x Hx). exact (Hl x). }
    destruct (arm_mirror els acc1 0 [] xs1 acc2 1 xs2 P2 H (with_stk s []) loc1
                (a :: cv :: st ++ below) v mv gv log eq_refl Hgood2 Hm Hg)
      as (sA & ws2 & loc2 & X2 & R2 & G2 & L2 & Em2 & Eg2 & A2 & K2).
    destruct (cstk sA) as [|b [|b' rA]] eqn:EsA; cbn [length] in L2; try lia.
    destruct (run_arm els acc1 0 [] xs1 _ P2 f (with_stk s []) t ob Eb) as [-> | Ho];
      [cbn [leave] in E; discriminate E |].
    rewrite X2 in Ho. subst ob.
    cbn [leave] in E. unfold leave_at in E. rewrite EsA in E. cbn [arity length Nat.leb firstn] in E.
    injection E as E.
    apply (Hfin b loc2 sA (ws1 ++ ws2) EsA Em2 Eg2 E).
    + intros x Hx. rewrite inb_app in Hx. apply orb_false_iff in Hx. destruct Hx as [Hx1 Hx2].
      apply A2. rewrite Hx1. reflexivity.
    + rewrite R2, R1, <- app_assoc. reflexivity.
    + rewrite <- app_assoc.
      apply (hrun_cat H _ _ _ _ _ G1). apply (hrun_cat H _ _ _ _ _ G2).
      unfold hrun. cbn [qrun qstep app]. rewrite Ez. reflexivity.
  - (* the first arm ran: the machine mirrors it, then runs the second alone *)
    destruct (arm_mirror thn acc 0 [] [] acc1 1 xs1 P1 H (with_stk s []) loc
                (cv :: st ++ below) v mv gv log eq_refl (fun x _ => Hl x) Hm Hg)
      as (sA & ws1 & loc1 & X1 & R1 & G1 & L1 & Em1 & Eg1 & A1 & K1).
    destruct (cstk sA) as [|a [|a' rA]] eqn:EsA; cbn [length] in L1; try lia.
    destruct (arm_mirror els acc1 0 [] xs1 acc2 1 xs2 P2 H (mkC loc1 [] (cmem s) (cglo s) (cev s)) loc1
                (a :: cv :: st ++ below) v mv gv log eq_refl (fun x _ => eq_refl) Hm Hg)
      as (sG & ws2 & loc2 & _ & R2 & G2 & L2 & _ & _ & _ & K2).
    destruct (cstk sG) as [|b [|b' rG]] eqn:EsG; cbn [length] in L2; try lia.
    destruct (run_arm thn acc 0 [] [] _ P1 f (with_stk s []) t ob Eb) as [-> | Ho];
      [cbn [leave] in E; discriminate E |].
    rewrite X1 in Ho. subst ob.
    cbn [leave] in E. unfold leave_at in E. rewrite EsA in E. cbn [arity length Nat.leb firstn] in E.
    injection E as E.
    apply (Hfin a loc2 sA (ws1 ++ ws2) EsA Em1 Eg1 E).
    + intros x Hx. rewrite inb_app in Hx. apply orb_false_iff in Hx. destruct Hx as [Hx1 Hx2].
      rewrite (K2 x Hx2). exact (A1 x eq_refl).
    + rewrite R2, R1, <- app_assoc. reflexivity.
    + rewrite <- app_assoc.
      apply (hrun_cat H _ _ _ _ _ G1). apply (hrun_cat H _ _ _ _ _ G2).
      unfold hrun. cbn [qrun qstep app]. rewrite Ez. reflexivity.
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
Definition walk_ok (f : nat) : Prop :=
  forall wf ns acc s tr o,
  run uo bo O f ns s = (tr, o) ->
  NoDup (poss ns) ->
  (forall q y, In (q, y) tr -> T y) ->
  (forall q y, In (q, y) tr -> In q (aposs alloc ns) -> AC y) ->
  forall H c0 c below,
    hrun uo bo H (rev acc) c0 = Some c ->
    cwf c0 ->
    rel H s c below ->
    goal_for c0 below (walk calls alloc p wf ns acc) tr o.

(* By the fuel of the run, every smaller fuel at hand: a loop's next turn
   runs on less. *)
Lemma walk_sim_le : forall f f', (f' <= f)%nat -> walk_ok f'.
Proof.
  induction f as [|f IHs]; intros f' Hle.
  - assert (f' = 0%nat) by lia. subst f'.
    intros wf ns acc s tr o Hr Hnd HT HAC H c0 c below Hc Hw0 Hrel.
    cbn [run] in Hr. injection Hr as <- <-.
    destruct (walk calls alloc p wf ns acc); cbn [goal_for];
      [intros x [] | intros s' E; discriminate E | exact I].
  - destruct (Nat.eq_dec f' (S f)) as [-> | Hne]; [| apply IHs; lia].
    pose proof (IHs f (le_n f)) as IH.
    intros wf ns acc s tr o Hr Hnd HT HAC H c0 c below Hc Hw0 Hrel.
    destruct wf as [|wf]; [exact I |].
    destruct ns as [|n r].
    + cbn [run] in Hr. injection Hr as <- <-. cbn [walk goal_for].
      intros s' E. injection E as <-. exists H, c. split; assumption.
    + cbn [run] in Hr.
      destruct (node_run uo bo O (run uo bo O f) n s) as [t1 o1] eqn:E1.
      pose proof (nodup_rest _ _ Hnd) as Hndr.
      pose proof (nodup_first _ _ Hnd) as Hnd1.
      assert (Hs_in : In (npos n, s) tr).
      { destruct (node_trace_head uo bo O _ _ _ _ _ E1) as (t' & Et).
        apply (first_incl t1 o1 f r tr o Hr). rewrite Et. left. reflexivity. }
      assert (HTs : T s) by exact (HT (npos n) s Hs_in).
      (* An instruction the path passes as a whole (a block, a loop, an
         `if`): no event of it is at the access, and what it may have written
         is forgotten. `pre`: what the path machine does first (the `if`
         takes its condition). *)
      assert (Hpass : forall xs m g res' pre,
                ~ In p (poss1 n) ->
                wnode (wsum wf) n ([], false, false) = Some (xs, m, g) ->
                (forall s1, o1 = ONext s1 ->
                   exists vals outer, length vals = arity res' /\ cstk s1 = vals ++ outer
                     /\ forall H0 loc v mv gv log,
                          hrun uo bo H0 (rev pre) (loc, cstk s ++ below, v, mv, gv, log)
                          = Some (loc, outer ++ below, v, mv, gv, log)) ->
                goal_for c0 below (walk calls alloc p wf r (PHavoc xs m g res' :: pre ++ acc)) tr o).
      { intros xs m g res' pre Hnp W Hstk.
        apply (seq_case c0 below _ t1 o1 f r tr o Hr).
        - intros x Hx. exact (Hnp (node_trace_poss uo bo O f n s t1 o1 E1 p x Hx)).
        - intros s1 t2 o2 Eo E2 Hin2.
          destruct (Hstk s1 Eo) as (vals & outer & Hlen & Hst & Hpre).
          assert (Hfr : framed (xs, m, g) s s1).
          { apply (node_frame uo bo O f n s t1 o1 E1 wf _ _ W s1). rewrite Eo. reflexivity. }
          destruct c as [[[[[loc stk] v] mv] gv] log].
          destruct Hrel as (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA). subst stk.
          assert (Hc1 : (cev s <= cev s1)%nat).
          { destruct (node_calls_rise uo bo O f n s t1 o1 E1) as [_ Hc']. apply Hc'. rewrite Eo. reflexivity. }
          destruct (havoc_sim xs m g res' s s1 vals outer H loc v mv gv log below
                      HTs Hl Hm Hg Wm Wg HI (allocs_later H log v _ _ HA Hc1) Hfr Hlen Hst)
            as (H1 & c1 & Ha & Hs1 & Hr1).
          apply (IH wf r (PHavoc xs m g res' :: pre ++ acc) s1 t2 o2 E2 Hndr
                   (fun q y Hq => HT q y (Hin2 _ Hq))
                   (fun q y Hq Ha => HAC q y (Hin2 _ Hq) (aposs_rest alloc n r q Ha))
                   H1 c0 c1 below); [| exact Hw0 | exact Hr1].
          cbn [rev]. rewrite rev_app_distr, <- app_assoc.
          apply (extend H H1 acc (rev pre ++ [PHavoc xs m g res']) c0 _ c1 Hc Hw0 Ha).
          rewrite hrun_app. rewrite (Hpre H1 loc v mv gv log). exact Hs1. }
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
           apply (IH wf r (pins i acc) s1 t2 o2 E2 Hndr (fun q y Hq => HT q y (Hin2 _ Hq))
                    (fun q y Hq Ha => HAC q y (Hin2 _ Hq) (aposs_rest alloc _ r q Ha))
                    H1 c0 c1 below); [| exact Hw0 | exact Hr1].
           rewrite pins_app, rev_app_distr. exact (extend H H1 acc _ c0 c c1 Hc Hw0 Ha Hs1).
      * (* a block *)
        destruct (Nat.eqb pos p) eqn:Ep; [exact I |].
        destruct (has p body) eqn:Eh.
        2:{ (* passed *)
            destruct (wsum wf body ([], false, false)) as [[[xs m] g]|] eqn:Ew; [| exact I].
            apply (Hpass xs m g res []).
            - cbn [poss1]. intros [E | Hin];
                [rewrite E, Nat.eqb_refl in Ep; discriminate Ep | exact (has_not p body Eh Hin)].
            - exact Ew.
            - intros s1 Eo. subst o1.
              destruct (block_stack uo bo O _ pos res body s t1 s1 E1) as (vals & Hlen & Hst).
              exists vals, (cstk s). split; [exact Hlen |]. split; [exact Hst |].
              intros. reflexivity. }
        (* entered *)
        clear Hpass. cbn [node_run] in E1.
        destruct (run uo bo O f body (with_stk s [])) as [t ob] eqn:Eb. injection E1 as <- <-.
        cbn [poss1] in Hnd1. inversion Hnd1 as [|q l' Hq Hnb]; subst.
        pose proof (IH wf body acc (with_stk s []) t ob Eb Hnb
                      (fun q y Hq => HT q y (first_incl _ _ f r tr o Hr _ (or_intror Hq)))
                      (fun q y Hq Ha => HAC q y (first_incl _ _ f r tr o Hr _ (or_intror Hq))
                                            (aposs_block alloc pos res body r q Ha))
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
      * (* a loop *)
        destruct (Nat.eqb pos p) eqn:Ep; [exact I |].
        destruct (has p body) eqn:Eh.
        2:{ (* passed *)
            destruct (wsum wf body ([], false, false)) as [[[xs m] g]|] eqn:Ew; [| exact I].
            apply (Hpass xs m g res []).
            - cbn [poss1]. intros [E | Hin];
                [rewrite E, Nat.eqb_refl in Ep; discriminate Ep | exact (has_not p body Eh Hin)].
            - exact Ew.
            - intros s1 Eo. subst o1.
              destruct (loop_stack uo bo O f pos res body s t1 s1 E1) as (vals & Hlen & Hst).
              exists vals, (cstk s). split; [exact Hlen |]. split; [exact Hst |].
              intros. reflexivity. }
        (* entered *)
        clear Hpass.
        destruct (wsum wf body ([], false, false)) as [[[xs m] g]|] eqn:Ew; [| exact I].
        destruct (walk calls alloc p wf body (PHavoc xs m g false :: acc)) as [ws fi | acc' |] eqn:Ewk;
          try exact I.
        cbn [goal_for]. intros x Hx.
        assert (Hx1 : In (p, x) t1).
        { apply (only_first (NLoop pos res body) r f t1 o1 tr o x Hr Hnd);
            [cbn [poss1]; right; exact (has_in p body Eh) | exact Hx]. }
        cbn [poss1] in Hnd1. inversion Hnd1 as [|q l' Hq Hnb]; subst.
        (* Every turn of the loop: its body starts in a state that is the
           one the loop was entered in, but for what the body may write. *)
        assert (Hturn : forall k, (k <= f)%nat -> forall s' t' o',
                  node_run uo bo O (run uo bo O k) (NLoop pos res body) s' = (t', o') ->
                  framed (xs, m, g) s s' ->
                  (cev s <= cev s')%nat ->
                  (forall e, In e t' -> In e tr) ->
                  forall y, In (p, y) t' ->
                    exists H' c' below', hrun uo bo H' ws c0 = Some c' /\ rel H' y c' below').
        { induction k as [|k IHk]; intros Hk s' t' o' En Hfr Hcs Hsub y Hy; cbn [node_run] in En.
          - cbn [run] in En. injection En as <- _. destruct Hy as [E | []].
            injection E as E' _. rewrite E', Nat.eqb_refl in Ep. discriminate Ep.
          - destruct (run uo bo O (S k) body (with_stk s' [])) as [tb ob] eqn:Eb.
            assert (Htb : forall e, In e tb -> In e t').
            { intros e He. destruct ob as [sb | [|l] sb | sb | |];
                try (injection En as <- _; right; exact He).
              destruct (run uo bo O (S k) [NLoop pos res body] (with_stk sb (cstk s'))) as [t2 o2].
              injection En as <- _. right. apply in_or_app. left. exact He. }
            (* an event of this turn's body *)
            assert (Hb : forall z, In (p, z) tb ->
                      exists H' c' below', hrun uo bo H' ws c0 = Some c' /\ rel H' z c' below').
            { intros z Hz.
              destruct c as [[[[[loc stk] v] mv] gv] log].
              destruct Hrel as (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA). subst stk.
              destruct (havoc_sim xs m g false s (with_stk s' []) [] [] H loc v mv gv log (cstk s ++ below)
                          HTs Hl Hm Hg Wm Wg HI (allocs_later H log v _ _ HA Hcs)
                          (framed_r (xs, m, g) s (with_stk s' []) s' eq_refl eq_refl eq_refl Hfr)
                          eq_refl eq_refl) as (H1 & c1 & Ha & Hs1 & Hr1).
              pose proof (IHs (S k) Hk wf body (PHavoc xs m g false :: acc) (with_stk s' []) tb ob Eb Hnb
                            (fun q0 y0 Hq0 => HT q0 y0 (Hsub _ (Htb _ Hq0)))
                            (fun q0 y0 Hq0 Ha0 => HAC q0 y0 (Hsub _ (Htb _ Hq0))
                                                    (aposs_loop alloc pos res body r q0 Ha0))
                            H1 c0 c1 (cstk s ++ below)) as Hgoal.
              rewrite Ewk in Hgoal. cbn [goal_for] in Hgoal.
              apply Hgoal; [| exact Hw0 | exact Hr1 | exact Hz].
              cbn [rev]. exact (extend H H1 acc [PHavoc xs m g false] c0 _ c1 Hc Hw0 Ha Hs1). }
            destruct ob as [sb | [|l] sb | sb | |];
              try (injection En as <- _; destruct Hy as [E | Hy];
                   [injection E as E' _; rewrite E', Nat.eqb_refl in Ep; discriminate Ep | exact (Hb y Hy)]).
            (* a branch to the loop: the next turn *)
            destruct (run uo bo O (S k) [NLoop pos res body] (with_stk sb (cstk s'))) as [t2 o2] eqn:Er.
            injection En as <- _. destruct Hy as [E | Hy];
              [injection E as E' _; rewrite E', Nat.eqb_refl in Ep; discriminate Ep |].
            apply in_app_or in Hy. destruct Hy as [Hy | Hy]; [exact (Hb y Hy) |].
            cbn [run] in Er.
            destruct (node_run uo bo O (run uo bo O k) (NLoop pos res body) (with_stk sb (cstk s')))
              as [t3 o3] eqn:E3.
            assert (Ht3 : forall e, In e t2 <-> In e t3).
            { intro e. destruct o3 as [s4 | l4 s4 | s4 | |];
                try (injection Er as <- _; split; intro He; exact He).
              destruct (run uo bo O k [] s4) as [t4 o4] eqn:E4.
              assert (t4 = []) by (destruct k; cbn [run] in E4; injection E4 as <- _; reflexivity).
              subst t4. injection Er as <- _. rewrite app_nil_r. split; intro He; exact He. }
            apply (IHk ltac:(lia) (with_stk sb (cstk s')) t3 o3 E3).
            + apply (framed_trans (xs, m, g) s s' _ Hfr).
              apply (framed_r (xs, m, g) s' (with_stk sb (cstk s')) sb eq_refl eq_refl eq_refl).
              apply (framed_l (xs, m, g) s' (with_stk s' []) sb eq_refl eq_refl eq_refl).
              exact (frame uo bo O (S k) body (with_stk s' []) tb (OBr 0 sb) Eb wf _ _ Ew sb eq_refl).
            + destruct (run_calls_rise uo bo O (S k) body (with_stk s' []) tb (OBr 0 sb) Eb) as (_ & _ & Hc3 & _).
              specialize (Hc3 sb eq_refl). cbn [with_stk cev] in Hc3 |- *. lia.
            + intros e He. apply Hsub. right. apply in_or_app. right. apply (proj2 (Ht3 e)). exact He.
            + apply (proj1 (Ht3 (p, y))). exact Hy. }
        exact (Hturn f (le_n f) s t1 o1 E1 (framed_refl _ s) (le_n _) (first_incl t1 o1 f r tr o Hr) x Hx1).
      * (* an `if` *)
        assert (Hifpass : forall xs m g,
                  has p thn = false -> has p els = false -> Nat.eqb pos p = false ->
                  wnode (wsum wf) (NIf pos res he thn els) ([], false, false) = Some (xs, m, g) ->
                  goal_for c0 below (walk calls alloc p wf r (PHavoc xs m g res :: PDrop :: acc)) tr o).
        { intros xs m g Eht Ehe Ep W.
          apply (Hpass xs m g res [PDrop]).
          - cbn [poss1]. intros [E | Hin]; [rewrite E, Nat.eqb_refl in Ep; discriminate Ep |].
            apply in_app_or in Hin.
            destruct Hin as [Hin | Hin]; [exact (has_not p thn Eht Hin) | exact (has_not p els Ehe Hin)].
          - exact W.
          - intros s1 Eo. subst o1.
            destruct (if_stack uo bo O _ pos res he thn els s t1 s1 E1) as (cv & st & vals & Es & Hlen & Hst).
            exists vals, st. split; [exact Hlen |]. split; [exact Hst |].
            intros H0 loc v mv gv log. rewrite Es. reflexivity. }
        clear Hpass.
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
                               (fun q y Hq => HT q y (first_incl _ _ f r tr o Hr _ (or_intror Hq)))
                               (fun q y Hq Ha => HAC q y (first_incl _ _ f r tr o Hr _ (or_intror Hq))
                                                     (aposs_then alloc pos res he thn els r q Ha)) H c0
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
                                   (fun q y Hq => HT q y (first_incl _ _ f r tr o Hr _ (or_intror Hq)))
                                   (fun q y Hq Ha => HAC q y (first_incl _ _ f r tr o Hr _ (or_intror Hq))
                                                         (aposs_else alloc pos res he thn els r q Ha)) H c0
                                   (loc, st ++ below, v, mv, gv, log) (st ++ below)) as Hb.
                     rewrite Ew in Hb. cbn [goal_for] in Hb. apply Hb; [| exact Hw0 | | exact Hx1].
                     +++ cbn [rev]. apply (extend H H acc [PZero] c0 _ _ Hc Hw0 (agree_refl _ _)).
                         unfold hrun. cbn [qrun qstep]. rewrite Ez. reflexivity.
                     +++ rel_split; [exact Hl | first [exact Hs | reflexivity] | exact Hm | exact Hg | exact Wm | exact Wg | exact HI | exact HA].
                 --- exfalso.
                     exact (nodup_app_disj _ _ _ p Hnb
                              (trace_poss uo bo O f thn _ t ob Eb p x Hx1) (has_in p els Ehe)).
           ++ (* passed *)
              destruct els as [|e els'].
              2:{ (* both arms *)
                  destruct (negb res) eqn:Eres.
                  - destruct (wsum wf thn ([], false, false)) as [a1|] eqn:Ew1; [| exact I].
                    destruct (wsum wf (e :: els') a1) as [[[xs m] g]|] eqn:Ew2; [| exact I].
                    destruct res; [discriminate Eres |].
                    apply (Hifpass xs m g eq_refl eq_refl eq_refl).
                    cbn [wnode]. rewrite Ew1. exact Ew2.
                  - destruct (pure_tree thn (e :: els') acc) as [[acc2 txs]|] eqn:Ept.
                    { (* both arms only compute: the value is picked *)
                      destruct res; [| discriminate Eres].
                      apply (seq_case c0 below _ t1 o1 f r tr o Hr).
                      - intros x Hx.
                        pose proof (node_trace_poss uo bo O f (NIf pos true he thn (e :: els')) s t1 o1 E1 p x Hx)
                          as Hin.
                        cbn [poss1] in Hin.
                        destruct Hin as [E | Hin]; [rewrite E, Nat.eqb_refl in Ep; discriminate Ep |].
                        apply in_app_or in Hin.
                        destruct Hin as [Hin | Hin];
                          [exact (has_not p thn Eht Hin) | exact (has_not p (e :: els') Ehe Hin)].
                      - intros s1 t2 o2 Eo E2 Hin2. subst o1.
                        destruct (pick_sim f pos he thn (e :: els') s t1 s1 acc acc2 txs H c below
                                    E1 Ept HTs Hrel) as (ws & H1 & c1 & Erev & Ha & Hs1 & Hr1).
                        apply (IH wf r (pick_tail txs acc2) s1 t2 o2 E2 Hndr
                                 (fun q y Hq => HT q y (Hin2 _ Hq))
                                 (fun q y Hq Ha => HAC q y (Hin2 _ Hq) (aposs_rest alloc _ r q Ha))
                                 H1 c0 c1 below);
                          [| exact Hw0 | exact Hr1].
                        rewrite Erev. exact (extend H H1 acc ws c0 c c1 Hc Hw0 Ha Hs1). }
                    destruct (wsum wf thn ([], false, false)) as [a1|] eqn:Ew1; [| exact I].
                    destruct (wsum wf (e :: els') a1) as [[[xs m] g]|] eqn:Ew2; [| exact I].
                    destruct res; [| discriminate Eres].
                    apply (Hifpass xs m g eq_refl eq_refl eq_refl).
                    cbn [wnode]. rewrite Ew1. exact Ew2. }
              destruct (negb res && negb he && abort_arm thn) eqn:Eab.
              2:{ (* one arm, not one that ends in `unreachable` *)
                  destruct (negb res) eqn:Eres; [| exact I].
                  destruct (wsum wf thn ([], false, false)) as [[[xs m] g]|] eqn:Ew; [| exact I].
                  destruct res; [discriminate Eres |].
                  apply (Hifpass xs m g eq_refl eq_refl eq_refl).
                  cbn [wnode]. rewrite Ew.
                  destruct wf as [|wf']; [cbn [wsum] in Ew; discriminate Ew | reflexivity]. }
              (* an arm that ends in `unreachable`: the condition was zero *)
              clear Hifpass.
              apply andb_prop in Eab. destruct Eab as [Eres Hab].
              apply andb_prop in Eres. destruct Eres as [Eres _].
              destruct res; [discriminate Eres | clear Eres].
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
                           cbn [leave leave_at arity with_stk cstk length Nat.leb firstn app] in Eo;
                           [discriminate Eo |].
                         injection Eo as <-.
                         destruct c as [[[[[loc stk] v] mv] gv] log].
                         destruct Hrel as (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA).
                         rewrite Es in Hs. cbn [app] in Hs. subst stk.
                         apply (IH wf r (PZero :: acc) _ t2 o2 E2 Hndr (fun q y Hq => HT q y (Hin2 _ Hq))
                                  (fun q y Hq Ha => HAC q y (Hin2 _ Hq) (aposs_rest alloc _ r q Ha)) H c0
                                  (loc, st ++ below, v, mv, gv, log) below); [| exact Hw0 |].
                         *** cbn [rev]. apply (extend H H acc [PZero] c0 _ _ Hc Hw0 (agree_refl _ _)).
                             unfold hrun. cbn [qrun qstep]. rewrite Ez. reflexivity.
                         *** rel_split; [exact Hl | first [exact Hs | reflexivity] | exact Hm | exact Hg | exact Wm | exact Wg | exact HI | exact HA].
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
           apply (IH wf r (PZero :: acc) (with_stk s st) t2 o2 E2 Hndr (fun q y Hq => HT q y (Hin2 _ Hq))
                    (fun q y Hq Ha => HAC q y (Hin2 _ Hq) (aposs_rest alloc _ r q Ha)) H c0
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
              apply (IH wf r (PAlloc :: acc) _ t2 o2 E2 Hndr (fun q y Hq => HT q y (Hin2 _ Hq))
                       (fun q y Hq Ha => HAC q y (Hin2 _ Hq) (aposs_rest alloc _ r q Ha)) H1 c0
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
                         split; [exact HTs |].
                         split; [exact (HAC pos s Hs_in (aposs_call alloc pos fx 1%nat 1%nat r Ex)) |].
                         split; [rewrite Es; reflexivity |].
                         split; [cbn [set_mem set_glo set_ret hret]; rewrite Nat.eqb_refl; reflexivity |].
                         (* the call is come to with `cev s` calls made, and leaves one more *)
                         cbn [cev]. lia.
                     +++ apply (allocs_keep H _ log v (S v)
                                  (allocs_later H log v _ (S (cev s)) HA (Nat.le_succ_diag_r _))); [lia |].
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
              apply (IH wf r (PHavoc [] true true (Nat.eqb nr 1) :: drops np acc) _ t2 o2 E2 Hndr (fun q y Hq => HT q y (Hin2 _ Hq))
                       (fun q y Hq Ha => HAC q y (Hin2 _ Hq) (aposs_rest alloc _ r q Ha)) H1 c0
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
                 --- apply (allocs_keep H _ log v (S v)
                              (allocs_later H log v _ (S (cev s)) HA (Nat.le_succ_diag_r _)));
                       [lia | intros; reflexivity].
Qed.

Lemma walk_sim : forall f, walk_ok f.
Proof. intro f. exact (walk_sim_le f f (le_n f)). Qed.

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

(* The number a path gives the memory its access finds: how many times the
   path's instructions may have written memory. *)
Definition now_mem (ws : list pin) : option nat :=
  match prun ws (mkP [] [] [] 0%nat 0%nat 0%nat []) with
  | Some s => Some (pmem s)
  | None => None
  end.

Section Adequate.

Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.
Variable O : orc.

(* What a statement says of the run, in the run's own terms. `x`: the state
   the access is come to in. `lo`, `n`: the range it reads or writes.

   `WLen h v`: the range lies in the payload of the block local `h` points
   at, by the length that block's header holds in a memory the run had at
   an instruction (`y`). When `v` is the number the path gives the memory
   the access itself finds (`now`: nothing on the path writes memory after
   it), that memory is the one the access finds: `y` is `x`.

   `WFresh _`: the range lies in a block of `sz` bytes at the address a call
   of the allocator left: the run came to an instruction of the function's
   tree `ns` that calls function `alloc` (at byte `q`, in state `y`), `sz`
   was on top of the stack then, and the call is the one the run made as its
   `cev y`-th. That call was made BEFORE the access: the run had made fewer
   calls when it came to it than when it came to the access (`cev y < cev x`;
   the number never goes down along a run, GuardWasmFrame.v's
   `run_calls_rise`).

   For `WLen` the proof takes `y` from the way to the access; unless `now`
   says more, the statement says only that it is a state of the run. *)
Definition says (alloc : Z) (ns : list node) (now : option nat) (w : why) (tr : trace) (x : cst) (lo n : Z)
  : Prop :=
  match w with
  | WLen h v =>
      exists q y, In (q, y) tr
        /\ (now = Some v -> y = x)
        /\ inside (mload (cmem y) 40 (u32 (cloc x h) + 4)) (cloc x h) lo n
  | WFresh _ =>
      exists q y sz, In (q, y) tr
        /\ In q (aposs alloc ns)
        /\ hd_error (cstk y) = Some sz
        /\ inside (u32 sz) (oval O (cev y) 0%nat) lo n
        /\ (cev y < cev x)%nat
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
  exists lo n, crange fi dst (cstk x) = Some (lo, n) /\ says alloc ns (now_mem ws) w tr x lo n.
Proof.
  intros calls alloc p fuel ns s tr o ff a suf wf ws fi dst w pl Hr Hnd Hf Hh Hw Hp Hv x Hx Hlen.
  destruct (arrives uo bo O fuel ns s tr o Hr Hnd ff a suf Hf p x Hx (has_in p suf Hh))
    as (fuel' & sa & tr' & o' & Hr' & Hx' & Hhd & Hinc).
  pose (T := fun y : cst => exists q, In (q, y) tr').
  pose (AC := fun y : cst => exists q, In (q, y) tr' /\ In q (aposs alloc suf)).
  pose (H0 := mkH (fun _ => cglo sa) (fun _ => mload (cmem sa)) (fun _ => 0) (fun _ _ => 0) (fun _ => 0)).
  assert (Hrel0 : rel O T AC H0 sa (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, []) []).
  { cbn [rel]. refine (conj _ (conj _ (conj _ (conj _ (conj _ (conj _ (conj _ _))))))).
    - intro y. reflexivity.
    - rewrite app_nil_r. reflexivity.
    - reflexivity.
    - reflexivity.
    - lia.
    - lia.
    - intro k. left. reflexivity.
    - constructor. }
  pose proof (walk_sim uo bo O T AC calls alloc p fuel' wf suf [] sa tr' o' Hr'
                (find_nodup ff a ns suf Hf Hnd)
                (fun q y Hq => ex_intro _ q Hq)
                (fun q y Hq Ha => ex_intro _ q (conj Hq Ha))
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
  (* the number the path gives the memory the access finds *)
  assert (Hnow : now_mem ws = Some mv).
  { unfold now_mem. pose proof Hp as Hp'. unfold pplan in Hp'.
    destruct (prun ws (mkP [] [] [] 0%nat 0%nat 0%nat [])) as [sp|] eqn:Es; [| discriminate Hp'].
    assert (S0 : sim (cloc sa) (hG H') (hmem H') (hret H') (hhav H') (hjv H') uo bo (cstk sa)
                     (mkP [] [] [] 0%nat 0%nat 0%nat []) (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, [])).
    { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
      repeat split; auto. }
    pose proof (prun_sound (cloc sa) (hG H') (hmem H') (hret H') (hhav H') (hjv H') uo bo
                  ws (cstk sa) _ _ sp _ S0 Es Hrun) as Hsim'.
    cbn [sim] in Hsim'. destruct Hsim' as (_ & _ & _ & _ & Epm & _ & _).
    rewrite Epm. reflexivity. }
  exists lo, n. split.
  - rewrite Hs in Hc. rewrite (crange_app fi dst (cstk x) below' Hlen) in Hc. exact Hc.
  - destruct w as [h vh | k]; cbn [claim] in Hcl; cbn [says].
    + rewrite (Hl h) in Hcl.
      destruct (Nat.eq_dec vh mv) as [-> | Hne].
      * rewrite Hm in Hcl. exists p, x.
        split; [exact Hx |]. split; [intros _; reflexivity | exact Hcl].
      * destruct (HI vh) as [E | (y & (q & Hq) & E)]; rewrite E in Hcl.
        -- exists p, x. split; [exact Hx |]. split; [intros _; reflexivity | exact Hcl].
        -- exists q, y. split; [exact (Hinc _ Hq) |]. split; [| exact Hcl].
           intro E'. rewrite Hnow in E'. injection E' as E'. exfalso. apply Hne. symmetry. exact E'.
    + destruct Hcl as (sz & Hin & Hins).
      unfold allocs in HA. rewrite Forall_forall in HA.
      destruct (HA (k, sz) Hin) as (Hk & y & _ & (q & Hq & Ha) & Hy & E & Hb).
      cbn [fst snd] in Hy, E. rewrite E in Hins.
      exists q, y, sz. split; [exact (Hinc _ Hq) |].
      split; [exact (find_aposs alloc ff a ns suf Hf q Ha) |]. split; [exact Hy |].
      split; [exact Hins | exact Hb].
Qed.

(* The same without the rule: what `adequate` is made of, for any rule that
   reads a path as GuardPath.v does and states something of the state its
   machine ends in (the header, the tag and the static-address rules do).

   Whenever a run of the function comes to the access at `p`, GuardPath.v's
   machine has a run of the path's instructions that ends in that very
   state: from the state the run was in at the path's first instruction
   (`sa`), in surroundings `H` made of what the run had. Its locals are the
   run's; its stack is the run's stack in the block the access is in, on top
   of `below`; the memory and the globals under the numbers it now reads are
   the run's; and every allocation it recorded is a call of the allocator
   the run made (at an instruction of the tree that calls function `alloc`),
   with the size that call was given and the address it left. *)
Theorem adequate_machine : forall calls alloc p fuel ns s tr o ff a suf wf ws fi,
  run uo bo O fuel ns s = (tr, o) ->
  NoDup (poss ns) ->
  find ff a ns = Some suf ->
  has p suf = true ->
  walk calls alloc p wf suf [] = WFound ws fi ->
  forall x, In (p, x) tr ->
  exists sa H loc stk v mv gv log below,
    qrun (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo ws
         (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, []) = Some (loc, stk, v, mv, gv, log)
    /\ (forall i, loc i = cloc x i)
    /\ stk = cstk x ++ below
    /\ hmem H mv = mload (cmem x)
    /\ hG H gv = cglo x
    /\ Forall (fun e : nat * Z =>
                 exists q y, In (q, y) tr /\ In q (aposs alloc ns) /\ hd_error (cstk y) = Some (snd e)
                             /\ hret H (fst e) = oval O (cev y) 0%nat
                             /\ (cev y < cev x)%nat) log.
Proof.
  intros calls alloc p fuel ns s tr o ff a suf wf ws fi Hr Hnd Hf Hh Hw x Hx.
  destruct (arrives uo bo O fuel ns s tr o Hr Hnd ff a suf Hf p x Hx (has_in p suf Hh))
    as (fuel' & sa & tr' & o' & Hr' & Hx' & Hhd & Hinc).
  pose (T := fun y : cst => exists q, In (q, y) tr').
  pose (AC := fun y : cst => exists q, In (q, y) tr' /\ In q (aposs alloc suf)).
  pose (H0 := mkH (fun _ => cglo sa) (fun _ => mload (cmem sa)) (fun _ => 0) (fun _ _ => 0) (fun _ => 0)).
  assert (Hrel0 : rel O T AC H0 sa (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, []) []).
  { cbn [rel]. refine (conj _ (conj _ (conj _ (conj _ (conj _ (conj _ (conj _ _))))))).
    - intro y. reflexivity.
    - rewrite app_nil_r. reflexivity.
    - reflexivity.
    - reflexivity.
    - lia.
    - lia.
    - intro k. left. reflexivity.
    - constructor. }
  pose proof (walk_sim uo bo O T AC calls alloc p fuel' wf suf [] sa tr' o' Hr'
                (find_nodup ff a ns suf Hf Hnd)
                (fun q y Hq => ex_intro _ q Hq)
                (fun q y Hq Ha => ex_intro _ q (conj Hq Ha))
                H0 (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, []) (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, []) []
                eq_refl (conj (le_n 0%nat) (le_n 0%nat)) Hrel0) as Hsim.
  rewrite Hw in Hsim. cbn [goal_for] in Hsim.
  destruct (Hsim x Hx') as (H' & c' & below' & Hrun & Hrel).
  destruct c' as [[[[[loc stk] v] mv] gv] log].
  destruct Hrel as (Hl & Hs & Hm & Hg & Wm & Wg & HI & HA).
  exists sa, H', loc, stk, v, mv, gv, log, below'.
  split; [exact Hrun |]. split; [exact Hl |]. split; [exact Hs |]. split; [exact Hm |]. split; [exact Hg |].
  unfold allocs in HA. rewrite Forall_forall in HA. apply Forall_forall. intros e He.
  destruct (HA e He) as (_ & y & _ & (q & Hq & Ha) & Hy & E & Hb).
  exists q, y. split; [exact (Hinc _ Hq) |].
  split; [exact (find_aposs alloc ff a ns suf Hf q Ha) |]. split; [exact Hy |].
  split; [exact E | exact Hb].
Qed.

(* GuardPath.v's reading of a path's bytes, as an answer of `walk`'s kind. *)
Definition wres_of (d : option (list pin * fin)) : wres :=
  match d with
  | Some (ws, f) => WFound ws f
  | None => WBad
  end.

(* `adequate_machine`, saying besides WHERE the machine started: the state
   `sa` its run starts from is a state the run of the function was in at the
   path's first instruction (byte `a`). For a rule whose statement is about
   what a local held THERE (GuardRelease.v's moved credit). *)
Theorem adequate_machine_at : forall calls alloc p fuel ns s tr o ff a suf wf ws fi,
  run uo bo O fuel ns s = (tr, o) ->
  NoDup (poss ns) ->
  find ff a ns = Some suf ->
  has p suf = true ->
  walk calls alloc p wf suf [] = WFound ws fi ->
  forall x, In (p, x) tr ->
  exists sa H loc stk v mv gv log below,
    In (a, sa) tr
    /\ qrun (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo ws
            (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, []) = Some (loc, stk, v, mv, gv, log)
    /\ (forall i, loc i = cloc x i)
    /\ stk = cstk x ++ below
    /\ (cev sa <= cev x)%nat.
Proof.
  intros calls alloc p fuel ns s tr o ff a suf wf ws fi Hr Hnd Hf Hh Hw x Hx.
  destruct (arrives uo bo O fuel ns s tr o Hr Hnd ff a suf Hf p x Hx (has_in p suf Hh))
    as (fuel' & sa & tr' & o' & Hr' & Hx' & Hhd & Hinc).
  pose (T := fun y : cst => exists q, In (q, y) tr').
  pose (AC := fun y : cst => exists q, In (q, y) tr' /\ In q (aposs alloc suf)).
  pose (H0 := mkH (fun _ => cglo sa) (fun _ => mload (cmem sa)) (fun _ => 0) (fun _ _ => 0) (fun _ => 0)).
  assert (Hrel0 : rel O T AC H0 sa (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, []) []).
  { cbn [rel]. refine (conj _ (conj _ (conj _ (conj _ (conj _ (conj _ (conj _ _))))))).
    - intro y. reflexivity.
    - rewrite app_nil_r. reflexivity.
    - reflexivity.
    - reflexivity.
    - lia.
    - lia.
    - intro k. left. reflexivity.
    - constructor. }
  pose proof (walk_sim uo bo O T AC calls alloc p fuel' wf suf [] sa tr' o' Hr'
                (find_nodup ff a ns suf Hf Hnd)
                (fun q y Hq => ex_intro _ q Hq)
                (fun q y Hq Ha => ex_intro _ q (conj Hq Ha))
                H0 (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, []) (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, []) []
                eq_refl (conj (le_n 0%nat) (le_n 0%nat)) Hrel0) as Hsim.
  rewrite Hw in Hsim. cbn [goal_for] in Hsim.
  destruct (Hsim x Hx') as (H' & c' & below' & Hrun & Hrel).
  destruct c' as [[[[[loc stk] v] mv] gv] log].
  destruct Hrel as (Hl & Hs & _).
  exists sa, H', loc, stk, v, mv, gv, log, below'.
  split.
  { apply Hinc. destruct tr' as [|e r]; [discriminate Hhd |]. injection Hhd as ->. left. reflexivity. }
  split; [exact Hrun |]. split; [exact Hl |]. split; [exact Hs |].
  (* `x` is an event of the run that started in `sa` *)
  destruct (run_calls_rise uo bo O fuel' suf sa tr' o' Hr') as (Hfrom & _).
  exact (Hfrom p x Hx').
Qed.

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
       exists lo n, crange fi dst (cstk x) = Some (lo, n) /\ says alloc ns (now_mem ws) w tr x lo n.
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
Print Assumptions adequate_machine.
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

(* The function's tree: its body's bytes, read with what the module's own
   sections say each call takes and leaves (GuardSigs.v reads them). *)
Definition tree_of (types imps funcs body : list Z) : option (list node) :=
  match type_section types, import_section imps, function_section funcs with
  | Some ts, Some ims, Some fs =>
      parse_body (sig_in ts (ims ++ fs))
                 (fun y => if y <? 0 then None else nth_error ts (Z.to_nat y)) body
  | _, _, _ => None
  end.

(* The tree by a name, so that a statement about a function speaks of its
   tree without writing it out: a position is a unary number, and a tree
   written out is as long as the sum of its positions. `tree_read` is the
   computation asked once per function; with it the name is the tree. *)
Definition tree_or_nil (types imps funcs body : list Z) : list node :=
  match tree_of types imps funcs body with
  | Some ns => ns
  | None => []
  end.

Definition tree_read (types imps funcs body : list Z) : bool :=
  match tree_of types imps funcs body with
  | Some _ => true
  | None => false
  end.

Lemma tree_read_some : forall types imps funcs body,
  tree_read types imps funcs body = true ->
  tree_of types imps funcs body = Some (tree_or_nil types imps funcs body).
Proof.
  intros types imps funcs body. unfold tree_read, tree_or_nil.
  destruct (tree_of types imps funcs body); [reflexivity | discriminate].
Qed.

(* Fuel enough to walk the whole tree: `find` and `walk` spend one unit per
   instruction they step to. *)
Definition fuel_of (tree : list node) : nat := S (length (poss tree)).

(* The path from byte `a` to the access at byte `p`, read off the tree. *)
Definition tree_reading (alloc : Z) (a p : nat) (tree : list node) : wres :=
  match find (fuel_of tree) a tree with
  | Some suf => if has p suf then walk false alloc p (fuel_of tree) suf [] else WBad
  | None => WBad
  end.

(* The two readings of one path are the same instructions and the same
   access: the one off the tree, and the one GuardPath.v's rule makes off the
   window's bytes. A computation. *)
Definition same_reading (alloc : Z) (a p : nat) (tree : list node) (bs rest : list Z) : Prop :=
  exists ws fi,
    tree_reading alloc a p tree = WFound ws fi
    /\ pdec alloc (S (length bs + length rest)) bs rest [] = Some (ws, fi).

(* What the three computations asked (once per function: `incb`; once per
   path: `same_reading`; once per statement: `path_vc`) say together. *)
Theorem adequate_same : forall alloc a p tree bs rest dst w,
  incb (poss tree) = true ->
  same_reading alloc a p tree bs rest ->
  path_vc alloc bs rest dst w ->
  exists ws fi,
    pdec alloc (S (length bs + length rest)) bs rest [] = Some (ws, fi)
    /\ forall uo bo O fuel s tr o,
         run uo bo O fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (needs fi <= length (cstk x))%nat ->
         exists lo n, crange fi dst (cstk x) = Some (lo, n) /\ says O alloc tree (now_mem ws) w tr x lo n.
Proof.
  intros alloc a p tree bs rest dst w Hinc (ws & fi & Ht & Ed) Hvc.
  unfold tree_reading in Ht.
  destruct (find (fuel_of tree) a tree) as [suf|] eqn:Ef; [| discriminate Ht].
  destruct (has p suf) eqn:Eh; [| discriminate Ht].
  unfold path_vc in Hvc. rewrite Ed in Hvc.
  destruct (pplan ws fi dst w) as [pl|] eqn:Ep; [| contradiction].
  exists ws, fi. split; [exact Ed |].
  intros uo bo O fuel s tr o Hr x Hx Hlen.
  exact (adequate uo bo O false alloc p fuel tree s tr o (fuel_of tree) a suf (fuel_of tree)
           ws fi dst w pl Hr (incb_nodup _ Hinc) Ef Eh Ht Ep Hvc x Hx Hlen).
Qed.

Print Assumptions adequate_same.

(* `adequate_machine` from the two computations alone (`incb`, once per
   function; `same_reading`, once per path): for a rule other than the path
   rule, whose own theorem is about every run of GuardPath.v's machine over
   the instructions `pdec` reads off the window. *)
Theorem adequate_same_machine : forall alloc a p tree bs rest,
  incb (poss tree) = true ->
  same_reading alloc a p tree bs rest ->
  exists ws fi,
    pdec alloc (S (length bs + length rest)) bs rest [] = Some (ws, fi)
    /\ forall uo bo O fuel s tr o,
         run uo bo O fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         exists sa H loc stk v mv gv log below,
           qrun (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo ws
                (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, []) = Some (loc, stk, v, mv, gv, log)
           /\ (forall i, loc i = cloc x i)
           /\ stk = cstk x ++ below
           /\ hmem H mv = mload (cmem x)
           /\ hG H gv = cglo x
           /\ Forall (fun e : nat * Z =>
                        exists q y, In (q, y) tr /\ In q (aposs alloc tree)
                                    /\ hd_error (cstk y) = Some (snd e)
                                    /\ hret H (fst e) = oval O (cev y) 0%nat
                                    /\ (cev y < cev x)%nat) log.
Proof.
  intros alloc a p tree bs rest Hinc (ws & fi & Ht & Ed).
  unfold tree_reading in Ht.
  destruct (find (fuel_of tree) a tree) as [suf|] eqn:Ef; [| discriminate Ht].
  destruct (has p suf) eqn:Eh; [| discriminate Ht].
  exists ws, fi. split; [exact Ed |].
  intros uo bo O fuel s tr o Hr x Hx.
  exact (adequate_machine uo bo O false alloc p fuel tree s tr o (fuel_of tree) a suf (fuel_of tree)
           ws fi Hr (incb_nodup _ Hinc) Ef Eh Ht x Hx).
Qed.

Print Assumptions adequate_same_machine.

(* The same number for a path's bytes: a statement `WLen h v` with this `v`
   is about the memory the access itself finds. *)
Definition now_of (alloc : Z) (bs rest : list Z) : option nat :=
  match pdec alloc (S (length bs + length rest)) bs rest [] with
  | Some (ws, _) => now_mem ws
  | None => None
  end.

Ltac same_auto :=
  lazymatch goal with
  | |- same_reading ?alloc ?a ?p ?tree ?bs ?rest =>
      let d := eval vm_compute in (pdec alloc (S (length bs + length rest)) bs rest []) in
      lazymatch d with
      | Some (?ws, ?fi) => exists ws, fi; split; vm_compute; reflexivity
      | None => fail "the bytes are not a path"
      end
  end.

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
    exists lo n, crange FCopy true (cstk x) = Some (lo, n) /\ says O 7 ex_tree None (WFresh 0) tr x lo n.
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

(* A function whose access sits in a loop (`loop ; local.get 0 ; i32.load 4 ;
   drop ; end`): read, with what the loop's body may write forgotten at its
   head (here nothing). *)
Definition ex_loop : list node :=
  match parse_body ex_sig (fun _ => None)
          [ 3; 64; 32; 0; 40; 2; 4; 26; 11; 11 ] with
  | Some ns => ns
  | None => []
  end.

Example an_access_in_a_loop_is_read_with_the_loop_forgotten :
  length ex_loop = 1%nat
  /\ walk false 7 4 40 ex_loop [] = WFound [PHavoc [] false false false; PGet 0] (FLoad 4 4).
Proof. vm_compute. split; reflexivity. Qed.

(* A path that passes an `if` that leaves a value (`local.get 0 ; if
   (result i32) ; local.get 1 ; else ; local.get 2 ; end ; drop ;
   local.get 0 ; i32.load 4`): both arms only compute, so both are run on
   the path machine and the condition picks; the same instructions
   GuardPath.v reads off the bytes. *)
Definition ex_pick_bytes : list Z :=
  [ 32; 0; 4; 127; 32; 1; 5; 32; 2; 11; 26; 32; 0; 40; 2; 4 ].

Definition ex_pick : list node :=
  match parse_body ex_sig (fun _ => None) (ex_pick_bytes ++ [ 26; 11 ]) with
  | Some ns => ns
  | None => []
  end.

Example a_path_past_an_if_with_a_value_picks :
  length ex_pick = 6%nat
  /\ walk false 7 13 40 ex_pick []
     = WFound [PGet 0; PGet 1; PGet 2; PPick; PDrop; PGet 0] (FLoad 4 4)
  /\ pdec 7 (S (length ex_pick_bytes + 0)) ex_pick_bytes [] []
     = Some ([PGet 0; PGet 1; PGet 2; PPick; PDrop; PGet 0], FLoad 4 4).
Proof. vm_compute. repeat split; reflexivity. Qed.

(* And a path with a branch that is always taken on its way (`local.get 0 ;
   drop ; br 0 ; local.get 0 ; i32.load 4`) is no path: `walk` does not read
   it, and neither does GuardPath.v. *)
Definition ex_br_bytes : list Z := [ 32; 0; 26; 12; 0; 32; 0; 40; 2; 4 ].

Definition ex_br : list node :=
  match parse_body ex_sig (fun _ => None) (ex_br_bytes ++ [ 26; 11 ]) with
  | Some ns => ns
  | None => []
  end.

Example a_path_past_a_branch_always_taken_is_not_read :
  length ex_br = 6%nat
  /\ walk false 7 7 40 ex_br [] = WBad
  /\ pdec 7 (S (length ex_br_bytes + 0)) ex_br_bytes [] [] = None.
Proof. vm_compute. repeat split; reflexivity. Qed.

(* ── the same through the module's sections ──

   A module of two types (`(i32) -> i32` and `(i32, i32, i32) -> ()`), no
   import, and eight functions of the first type; function 7 is the
   allocator. The body above is one of them. *)
Definition ex_types : list Z := [ 2; 96; 1; 127; 1; 127; 96; 3; 127; 127; 127; 0 ].
Definition ex_funcs : list Z := [ 8; 0; 0; 0; 0; 0; 0; 0; 0 ].

Definition ex_tree2 : list node :=
  match tree_of ex_types [] ex_funcs (ex_window ++ [11]) with
  | Some ns => ns
  | None => []
  end.

Example the_sections_give_the_same_tree : ex_tree2 = ex_tree.
Proof. vm_compute. reflexivity. Qed.

Example the_two_readings_are_the_same : same_reading 7 0 23 ex_tree2 ex_window [].
Proof. same_auto. Qed.

Example a_copy_into_a_fresh_block_by_the_three_computations :
  forall uo bo O fuel s tr o,
    run uo bo O fuel ex_tree2 s = (tr, o) ->
    forall x, In (23%nat, x) tr ->
    (3 <= length (cstk x))%nat ->
    exists lo n, crange FCopy true (cstk x) = Some (lo, n) /\ says O 7 ex_tree2 None (WFresh 0) tr x lo n.
Proof.
  intros uo bo O fuel s tr o Hr x Hx Hlen.
  assert (Hinc : incb (poss ex_tree2) = true) by (vm_compute; reflexivity).
  destruct (adequate_same 7 0 23 ex_tree2 ex_window [] true (WFresh 0) Hinc
              the_two_readings_are_the_same copy_into_fresh_block_written) as (ws & fi & Ed & Hfi).
  vm_compute in Ed. injection Ed as _ Efi. subst fi.
  exact (Hfi uo bo O fuel s tr o Hr x Hx Hlen).
Qed.

(* Controls: started one instruction late (byte 2, the `i32.load`), the tree
   gives a path, but not the window's; and a byte that starts no instruction
   gives none. *)
Example a_path_started_elsewhere_is_not_the_same :
  ~ same_reading 7 2 23 ex_tree2 ex_window [].
Proof.
  intros (ws & fi & Ht & Ed). vm_compute in Ht. vm_compute in Ed.
  injection Ed as E1 _. injection Ht as E2 _. rewrite <- E1 in E2. discriminate E2.
Qed.

Example a_byte_that_starts_no_instruction_gives_no_path :
  tree_reading 7 1 23 ex_tree2 = WBad.
Proof. vm_compute. reflexivity. Qed.

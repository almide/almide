(* Almide trust spine — the access a loop's exit test guards, read from the
   SHIPPED BYTES and judged in the kernel (the byte-level check's core, fourth
   brick).

   GuardWindow.v judges a list access whose bound test loads the count in the
   same straight-line run. A `for` loop does not ship that way: the count is
   read ONCE, before the loop, into a local, and every turn tests the counter
   against that local and leaves the loop when it is not below. Four byte
   strings are read, consecutive in one function body:

     pre    local.get b ; i32.load 4 ; [i32.const s ; i32.div_u ;] local.set n
            (the capture: the count of the block at `b`, in slots of `s`)
     mid    everything up to the exit test (the counter's start, `block`,
            `loop`, whatever the loop does before the test)
     ht     a straight-line run (GuardWindow's window language): the exit
            test `local.get i ; local.get n ; i32.ge_u ; br_if l`, then the
            access's operands, then the access
     rest   everything from the access to the `end` that closes the outermost
            block opened since `pre`

   The verdict is GuardWindow's own check, on the capture's instructions
   followed by those of `ht`. `loop_sound` is about the run that happens: the
   run of `ht` alone, from ANY locals in which `n` already holds what the
   capture would store there (any globals, any stack beneath, 32-bit
   wrap-around as the machine has it; the memory is the one the capture is
   read against). Its access touches only the payload of the block at `b`,
   as long as as many bytes as that memory's length word says lie in the
   address space.

   What the kernel also computes, without a theorem of its own:
   - `scan_keep` (GuardFresh.v) walks EVERY instruction of `mid ++ ht ++ rest`
     and refuses if one assigns `b` or `n`, or if the nesting leaves the block
     `pre` stands in or does not close what it opened. So on every turn of
     every loop in between, `b` and `n` hold what they held after the capture:
     the theorem's premise about `n`, for the memory the capture read.
   - one of four things about the block's length word, which the access must
     find as the capture read it: `scan_pure` finds no store, no call, no
     bulk-memory instruction and no `memory.grow` in `mid ++ ht ++ rest`
     (nothing writes memory at all); or the capture is preceded by
     `local.get b ; call INC` (`loop_hold`: the loop holds its own share of
     the block); or `loop_kept` finds that local `b` is read nowhere in `mid`
     and `rest`, that `ht` assigns no local and ends in a load, and that
     nothing `ht` leaves on the stack is computed from `b` (what `b` holds
     goes nowhere but into the access: the condition of the byte-level
     check's own Count rule, computed here); or `loop_read` follows what `b`
     holds through every instruction and finds that it reaches only loads,
     the source of a copy, comparisons, and a constant's store to the slot
     the access has just read.

   Not here, and so trusted: that the strings are consecutive instruction
   runs of one function (the cutter is almide-anchor-check), that `step1`
   reads each instruction's length as the binary format has it, the step
   from the scans to the premise about `n` (a local changes only by
   `local.set` / `local.tee` of its own function; control enters a block only
   through its first instruction); for a held block, that no routine writes
   the length word of a block with a second holder and that the share is not
   given up inside the loop (the ownership witness); for a kept or a read
   block, that
   code which was not handed what `b` holds reaches the block only through
   another reference (another local may hold the same address), that such a
   reference makes the block shared, and that no other store lands on its
   length word; and that a block's length word never exceeds its payload
   (the heap invariant GuardWindow.v also assumes). *)

From Stdlib Require Import ZArith List Lia Bool.
From AlmideTrust Require Import GuardWindow GuardFresh.
Import ListNotations.
Open Scope Z_scope.

(* ══ THE CAPTURE ══════════════════════════════════════════════════════ *)

(* `local.set n`, and nothing after it. *)
Definition set_tail (bs : list Z) : option Z :=
  match bs with
  | op :: r =>
      if op =? 33 then
        match uleb 5 r with
        | Some (n, []) => Some n
        | _ => None
        end
      else None
  | [] => None
  end.

(* `pre` read as `local.get b ; i32.load (align) 4`, then either `local.set n`
   or `i32.const s ; i32.div_u | i32.shr_u ; local.set n`: the base, the
   count's local, and the constant with its opcode when there is one. Which
   stride the count is in is GuardWindow's to judge. *)
Definition loop_pre (pre : list Z) : option (Z * Z * option (Z * Z)) :=
  match pre with
  | g :: r =>
      if g =? 32 then
        match uleb 5 r with
        | Some (b, ld :: r1) =>
            if ld =? 40 then
              match uleb 5 r1 with
              | Some (al, r2) =>
                  if al <? 64 then
                    match uleb 5 r2 with
                    | Some (off, c :: r4) =>
                        if off =? 4 then
                          if c =? 65 then
                            match sleb 5 r4 with
                            | Some (s, dv :: r5) =>
                                if (dv =? 110) || (dv =? 118) then
                                  match set_tail r5 with
                                  | Some n => Some (b, n, Some (s mod M32, dv))
                                  | None => None
                                  end
                                else None
                            | _ => None
                            end
                          else
                            match set_tail (c :: r4) with
                            | Some n => Some (b, n, None)
                            | None => None
                            end
                        else None
                    | _ => None
                    end
                  else None
              | None => None
              end
            else None
        | _ => None
        end
      else None
  | [] => None
  end.

(* The capture's instructions, as GuardWindow's decoder writes them. *)
Definition cap_of (b n : Z) (sd : option (Z * Z)) : list ins :=
  match sd with
  | Some (s, dv) => [ILocalGet b; ILoad 40 4; IConst s; IBin dv; ILocalSet n]
  | None => [ILocalGet b; ILoad 40 4; ILocalSet n]
  end.

(* ══ RUNS ═════════════════════════════════════════════════════════════ *)

Section Runs.

Variable G : Z -> Z.
Variable memf : Z -> Z -> Z.
Variable uo : Z -> Z -> Z.
Variable bo : Z -> Z -> Z -> Z.

Lemma crun_app : forall a b c,
  crun G memf uo bo (a ++ b) c =
  match crun G memf uo bo a c with
  | Some c' => crun G memf uo bo b c'
  | None => None
  end.
Proof.
  induction a as [|i a IH]; intros b c.
  - reflexivity.
  - cbn [app crun]. destruct (cstep G memf uo bo i c) as [c1|]; [apply IH | reflexivity].
Qed.

(* One step from two local maps that agree pointwise: both fail, or both
   leave the same stack and maps that agree pointwise. *)
Lemma cstep_ext : forall i loc1 loc2 stk,
  (forall x, loc1 x = loc2 x) ->
  match cstep G memf uo bo i (loc1, stk), cstep G memf uo bo i (loc2, stk) with
  | Some (l1, s1), Some (l2, s2) => s1 = s2 /\ forall x, l1 x = l2 x
  | None, None => True
  | _, _ => False
  end.
Proof.
  intros i loc1 loc2 stk H.
  assert (Hu : forall x v y, upd_loc loc1 x v y = upd_loc loc2 x v y).
  { intros x v y. unfold upd_loc. destruct (x =? y); [reflexivity | apply H]. }
  destruct i as [x|x|x|g|z|op|op|op off| |].
  - cbn [cstep]. rewrite (H x). split; [reflexivity | exact H].
  - destruct stk as [|v r]; cbn [cstep]; [exact I |].
    split; [reflexivity | intro y; apply Hu].
  - destruct stk as [|v r]; cbn [cstep]; [exact I |].
    split; [reflexivity | intro y; apply Hu].
  - cbn [cstep]. split; [reflexivity | exact H].
  - cbn [cstep]. split; [reflexivity | exact H].
  - destruct stk as [|a r]; cbn [cstep]; [exact I |].
    split; [reflexivity | exact H].
  - destruct stk as [|b [|a r]]; cbn [cstep]; [exact I | exact I |].
    split; [reflexivity | exact H].
  - destruct stk as [|a r]; cbn [cstep]; [exact I |].
    split; [reflexivity | exact H].
  - destruct stk as [|a r]; cbn [cstep]; [exact I |].
    split; [reflexivity | exact H].
  - destruct stk as [|c r]; cbn [cstep]; [exact I |].
    destruct (c mod M32 =? 0); cbn; [split; [reflexivity | exact H] | exact I].
Qed.

Lemma crun_ext : forall ws loc1 loc2 stk,
  (forall x, loc1 x = loc2 x) ->
  match crun G memf uo bo ws (loc1, stk), crun G memf uo bo ws (loc2, stk) with
  | Some (l1, s1), Some (l2, s2) => s1 = s2 /\ forall x, l1 x = l2 x
  | None, None => True
  | _, _ => False
  end.
Proof.
  induction ws as [|i r IH]; intros loc1 loc2 stk H.
  - cbn [crun]. split; [reflexivity | exact H].
  - cbn [crun]. pose proof (cstep_ext i loc1 loc2 stk H) as E.
    destruct (cstep G memf uo bo i (loc1, stk)) as [[l1 s1]|];
      destruct (cstep G memf uo bo i (loc2, stk)) as [[l2 s2]|].
    + simpl in E. destruct E as [Es El]. subst s2. apply IH. exact El.
    + exfalso. exact E.
    + exfalso. exact E.
    + exact I.
Qed.

(* The capture writes local `n` and nothing else, and leaves the stack. *)
Lemma cap_run : forall b n sd loc stk,
  exists v, crun G memf uo bo (cap_of b n sd) (loc, stk) = Some (upd_loc loc n v, stk).
Proof.
  intros b n sd loc stk.
  destruct sd as [[s dv]|]; cbn [cap_of crun cstep]; eexists; reflexivity.
Qed.

End Runs.

(* ══ THE SCANS ════════════════════════════════════════════════════════ *)

(* Every instruction of `bs` is read, and none writes memory or calls. *)
Fixpoint scan_pure (fuel : nat) (bs : list Z) : bool :=
  match fuel with
  | O => false
  | S f =>
      match bs with
      | [] => true
      | _ :: _ =>
          match step1 bs with
          | None => false
          | Some (w, r) =>
              match w with
              | WStore => false
              | WCall => false
              | _ => scan_pure f r
              end
          end
      end
  end.

(* `hold` read as `local.get b ; call inc`, and nothing after it. *)
Definition loop_hold (inc b : Z) (hold : list Z) : bool :=
  match hold with
  | g :: r =>
      if g =? 32 then
        match uleb 5 r with
        | Some (x, cl :: r1) =>
            (x =? b) && (cl =? 16)
            && match uleb 5 r1 with
               | Some (f, []) => f =? inc
               | _ => false
               end
        | _ => false
        end
      else false
  | [] => false
  end.

(* Every instruction of `bs` is read, and none is `local.get b`. *)
Fixpoint scan_noget (fuel : nat) (b : Z) (bs : list Z) : bool :=
  match fuel with
  | O => false
  | S f =>
      match bs with
      | [] => true
      | op :: r =>
          if (op =? 32) && match uleb 5 r with
                           | Some (x, _) => x =? b
                           | None => true
                           end
          then false
          else match step1 bs with
               | Some (_, r') => scan_noget f b r'
               | None => false
               end
      end
  end.

(* Whether an expression is computed from local `b`. *)
Fixpoint tm_has (b : Z) (t : tm) : bool :=
  match t with
  | TL x => x =? b
  | TG _ => false
  | TK _ => false
  | TM _ _ a => tm_has b a
  | TU _ a => tm_has b a
  | TB _ a c => tm_has b a || tm_has b c
  end.

Definition no_assign (i : ins) : bool :=
  match i with
  | ILocalSet _ => false
  | ILocalTee _ => false
  | _ => true
  end.

(* What local `b` holds goes nowhere but into the access: `mid` and `rest`
   never read local `b`; `ht` assigns no local, ends in a load, and leaves
   under that load's address nothing computed from `b`. Another local may
   hold the same address; this says nothing about it. *)
Definition loop_kept (b : Z) (mid ht rest : list Z) : bool :=
  scan_noget (S (length mid)) b mid
  && scan_noget (S (length rest)) b rest
  && match dec (S (length ht)) ht [] with
     | Some (ws, ALoad, _, _) =>
         forallb no_assign ws
         && match srun ws (mkS [] [] []) with
            | Some s =>
                match sstk s with
                | _ :: below => forallb (fun t => negb (tm_has b t)) below
                | [] => false
                end
            | None => false
            end
     | _ => false
     end.

(* ── what `b` holds stays in this function's own accesses ──

   `loop_kept` refuses a loop that reads local `b` a second time, whatever it
   does with it. `loop_read` follows the value instead. The scan keeps, for
   the operand stack above the lowest value computed from `b`, one flag per
   value: whether it is computed from `b`. Such a value may be the address of
   a load, the source of a `memory.copy`, or an operand of a comparison
   (whose answer is no address), and may be dropped. The scan refuses when it
   is assigned to a local, passed to a call, stored, used as the address of a
   store or as the target or the length of a copy, or on the stack at a
   branch, at a block's edge or at the end of a string. A value under the
   flagged part of the stack is not computed from `b`, so an operand taken
   from there reads as clean.

   One store through `b` is let past: a constant written to the very slot the
   guarded read has just read (`slot_store`), as a loop does that moves the
   elements out of a list nothing else holds. It lands in the payload, off
   the length word, because it addresses what the read addressed:
   `same_slot` below, from the scan's word that no local of the address run
   was assigned since the read and that no loop was opened and the read's
   block not left (`live`), so the store is reached only past the read of
   the same turn. *)

(* Operators whose answer is a truth value. *)
Definition is_cmp (op : Z) : bool :=
  ((70 <=? op) && (op <=? 79)) || ((81 <=? op) && (op <=? 102)).

Definition pop (t : list bool) : bool * list bool :=
  match t with [] => (false, []) | a :: r => (a, r) end.

(* No flag up: the scan is back to a stack with nothing computed from `b`. *)
Definition settle (t : list bool) : list bool :=
  if existsb (fun x => x) t then t else [].

(* The bytes after a load's or a store's alignment and offset. *)
Definition skip_memarg (r : list Z) : option (list Z) :=
  match memarg WOther r with Some (_, r') => Some r' | None => None end.

(* One instruction while a value computed from `b` is on the stack. *)
Definition flow1 (b : Z) (t : list bool) (bs : list Z) : option (list bool * list Z) :=
  match bs with
  | [] => None
  | op :: r =>
      if op =? 32 then
        match uleb 5 r with Some (x, r') => Some ((x =? b) :: t, r') | None => None end
      else if op =? 35 then
        match uleb 5 r with Some (_, r') => Some (false :: t, r') | None => None end
      else if op =? 65 then
        match sleb 5 r with Some (_, r') => Some (false :: t, r') | None => None end
      else if op =? 66 then
        match sleb 10 r with Some (_, r') => Some (false :: t, r') | None => None end
      else if op =? 26 then Some (snd (pop t), r)
      else if is_un op then
        let (a, t1) := pop t in
        Some ((if (op =? 69) || (op =? 80) then false else a) :: t1, r)
      else if is_bin op then
        let (y, t1) := pop t in
        let (x, t2) := pop t1 in
        Some ((if is_cmp op then false else x || y) :: t2, r)
      else if (40 <=? op) && (op <=? 53) then
        match skip_memarg r with Some r' => Some (false :: snd (pop t), r') | None => None end
      else if (54 <=? op) && (op <=? 62) then
        let (v, t1) := pop t in
        let (a, t2) := pop t1 in
        if v || a then None
        else match skip_memarg r with Some r' => Some (t2, r') | None => None end
      else if op =? 252 then
        match r with
        | c :: m1 :: m2 :: r' =>
            if (c =? 10) && (m1 =? 0) && (m2 =? 0) then
              let (n, t1) := pop t in
              let (_, t2) := pop t1 in
              let (d, t3) := pop t2 in
              if n || d then None else Some (t3, r')
            else None
        | _ => None
        end
      else None
  end.

(* An instruction whose answer depends on nothing but the locals it names. *)
Definition plain (i : ins) : bool :=
  match i with
  | ILocalGet _ => true
  | IConst _ => true
  | IBin _ => true
  | _ => false
  end.

(* The instructions after the last exit test: the access's address run. *)
Fixpoint after_exit (ws acc : list ins) : list ins :=
  match ws with
  | [] => rev acc
  | IAbortIf :: r => after_exit r []
  | i :: r => after_exit r (i :: acc)
  end.

(* The address run when it depends on locals and constants alone. *)
Definition slot_run (ws : list ins) : list ins :=
  let a := after_exit ws [] in if forallb plain a then a else [].

Definition reads_local (x : Z) (ws : list ins) : bool :=
  existsb (fun i => match i with ILocalGet y => y =? x | _ => false end) ws.

(* The bytes after `slot`, when `bs` starts with exactly those instructions. *)
Fixpoint match_run (slot : list ins) (bs : list Z) : option (list Z) :=
  match slot with
  | [] => Some bs
  | i :: s =>
      match bs with
      | [] => None
      | op :: r =>
          match i with
          | ILocalGet x =>
              if op =? 32 then
                match uleb 5 r with
                | Some (y, r') => if y =? x then match_run s r' else None
                | None => None
                end
              else None
          | IConst z =>
              if op =? 65 then
                match sleb 5 r with
                | Some (y, r') => if (y mod M32) =? z then match_run s r' else None
                | None => None
                end
              else None
          | IBin o => if (op =? o) && is_bin op then match_run s r else None
          | _ => None
          end
      end
  end.

(* `slot ; i32.const k ; store`, at the read's offset and of its width. *)
Definition slot_store (b : Z) (slot : list ins) (off w : Z) (bs : list Z) : option (list Z) :=
  match slot with
  | ILocalGet x :: _ =>
      if x =? b then
        match match_run slot bs with
        | Some (c :: r1) =>
            if c =? 65 then
              match sleb 5 r1 with
              | Some (_, st :: r2) =>
                  if (54 <=? st) && (st <=? 62) then
                    match width st, uleb 5 r2 with
                    | Some w', Some (al, r3) =>
                        if (al <? 64) && (w' =? w) then
                          match uleb 5 r3 with
                          | Some (off', r4) => if off' =? off then Some r4 else None
                          | None => None
                          end
                        else None
                    | _, _ => None
                    end
                  else None
              | _ => None
              end
            else None
        | _ => None
        end
      else None
  | _ => None
  end.

(* The whole scan. `t` is the flagged part of the stack, `live` whether the
   guarded read of this turn has run with the locals the address run names
   as they are now, `d` the nesting since that read. *)
Fixpoint flow (fuel : nat) (b : Z) (slot : list ins) (off w : Z)
  (live : bool) (d : Z) (t : list bool) (bs : list Z) : bool :=
  match fuel with
  | O => false
  | S f =>
      match bs with
      | [] => match t with [] => true | _ :: _ => false end
      | op :: r =>
          match t with
          | _ :: _ =>
              match flow1 b t bs with
              | Some (t', r') => flow f b slot off w live d (settle t') r'
              | None => false
              end
          | [] =>
              if op =? 32 then
                match uleb 5 r with
                | Some (x, r') =>
                    if x =? b then
                      match (if live then slot_store b slot off w bs else None) with
                      | Some r2 => flow f b slot off w live d [] r2
                      | None => flow f b slot off w live d [true] r'
                      end
                    else flow f b slot off w live d [] r'
                | None => false
                end
              else
                match step1 bs with
                | None => false
                | Some (wh, r') =>
                    match wh with
                    | WSet y => flow f b slot off w (live && negb (reads_local y slot)) d [] r'
                    | WOpen => flow f b slot off w (live && negb (op =? 3)) (d + 1) [] r'
                    | WEnd => flow f b slot off w (live && (0 <? d)) (d - 1) [] r'
                    | WElse => flow f b slot off w (live && (0 <? d)) d [] r'
                    | _ => flow f b slot off w live d [] r'
                    end
                end
          end
      end
  end.

Definition loop_read (b : Z) (mid ht rest : list Z) : bool :=
  match dec (S (length ht)) ht [] with
  | Some (ws, ALoad, off, w) =>
      let slot := slot_run ws in
      flow (S (length mid)) b slot off w false 0 [] mid
      && flow (S (length ht)) b slot off w false 0 [] ht
      && flow (S (length rest)) b slot off w true 0 [] rest
  | _ => false
  end.

(* Two runs of one plain instruction sequence, from locals that agree on
   every local it names, leave the same stack: the store `slot_store` lets
   past addresses what the guarded read addressed. *)
Lemma same_slot : forall G memf uo bo ws L L' stk,
  forallb plain ws = true ->
  (forall x, reads_local x ws = true -> L x = L' x) ->
  match crun G memf uo bo ws (L, stk), crun G memf uo bo ws (L', stk) with
  | Some (_, s1), Some (_, s2) => s1 = s2
  | None, None => True
  | _, _ => False
  end.
Proof.
  intros G memf uo bo ws L L'.
  induction ws as [|i r IH]; intros stk Hp Hl.
  - cbn [crun]. reflexivity.
  - cbn [forallb] in Hp. apply andb_prop in Hp. destruct Hp as [Hi Hr].
    assert (Hl' : forall x, reads_local x r = true -> L x = L' x).
    { intros x Hx. apply Hl. unfold reads_local in *. cbn [existsb]. rewrite Hx.
      apply orb_true_r. }
    destruct i; try discriminate Hi; cbn [crun cstep].
    + rewrite <- (Hl x); [apply IH; assumption |].
      unfold reads_local. cbn [existsb]. rewrite Z.eqb_refl. reflexivity.
    + apply IH; assumption.
    + destruct stk as [|v [|u s]]; [exact I | exact I | apply IH; assumption].
Qed.

(* ══ THE RULE ═════════════════════════════════════════════════════════ *)

(* The capture reads as one, the test and the access decode, the capture's
   instructions followed by theirs pass GuardWindow's check on the capture's
   own base, and no instruction from the capture to the end of the outermost
   block it opens assigns the base or the count. *)
Definition loop_core (pre mid ht rest : list Z) : bool :=
  match loop_pre pre with
  | Some (b, n, sd) =>
      match dec (S (length ht)) ht [] with
      | Some (ws, k, off, w) =>
          negb (b =? n)
          && match check (cap_of b n sd ++ ws) k off w with
             | Some t => tm_eqb t (TL b)
             | None => false
             end
          && scan_keep (S (length (mid ++ ht ++ rest))) b 0 (mid ++ ht ++ rest)
          && scan_keep (S (length (mid ++ ht ++ rest))) n 0 (mid ++ ht ++ rest)
      | None => false
      end
  | None => false
  end.

(* What stands behind "the access finds the length word as the capture read
   it": 0 the core refuses; otherwise 4, plus 1 when no instruction in
   between writes memory or calls, plus 2 when the loop holds the block,
   plus 8 when local `b` is read nowhere but for the access, or else 16 when
   it is read elsewhere and what it holds goes nowhere but into this
   function's own reads and the slot the access read. *)
Definition loop_class (inc : Z) (hold pre mid ht rest : list Z) : Z :=
  if loop_core pre mid ht rest then
    4 + (if scan_pure (S (length (mid ++ ht ++ rest))) (mid ++ ht ++ rest) then 1 else 0)
      + match loop_pre pre with
        | Some (b, _, _) =>
            (if loop_hold inc b hold then 2 else 0)
             + (if loop_kept b mid ht rest then 8 else if loop_read b mid ht rest then 16 else 0)
        | None => 0
        end
  else 0.

Definition loop_ok (inc : Z) (hold pre mid ht rest : list Z) : bool :=
  5 <=? loop_class inc hold pre mid ht rest.

(* What an accepted proposal means. `pre` reads as the capture of the count
   of the block at local `b` into local `n`, and the scans of everything up
   to the end of the outermost block held for both. Then take any locals `L`
   in which `n` holds what the capture, run on `L` and this memory, would
   store there. Every run of the test and the access from `L` reaches the
   access only inside the payload this memory's length word gives the block
   at `b`. *)
Theorem loop_sound : forall L G memf uo bo,
  (forall a, 0 <= memf 40 a < M32) ->
  forall pre mid ht rest,
  loop_core pre mid ht rest = true ->
  exists b n sd ws k off w,
    loop_pre pre = Some (b, n, sd)
    /\ b <> n
    /\ scan_keep (S (length (mid ++ ht ++ rest))) b 0 (mid ++ ht ++ rest) = true
    /\ scan_keep (S (length (mid ++ ht ++ rest))) n 0 (mid ++ ht ++ rest) = true
    /\ dec (S (length ht)) ht [] = Some (ws, k, off, w)
    /\ forall stk0 loc stk,
         (forall v, crun G memf uo bo (cap_of b n sd) (L, stk0) = Some (upd_loc L n v, stk0) ->
                    L n = v) ->
         crun G memf uo bo ws (L, stk0) = Some (loc, stk) ->
         exists av,
           addr_of k stk = Some av
           /\ (L b mod M32 + PAYLOAD + memf 40 (L b mod M32 + 4) <= M32 ->
               L b mod M32 + PAYLOAD <= av mod M32 + off
               /\ av mod M32 + off + w
                  <= L b mod M32 + PAYLOAD + memf 40 (L b mod M32 + 4)).
Proof.
  intros L G memf uo bo Hmem pre mid ht rest H. unfold loop_core in H.
  destruct (loop_pre pre) as [[[b n] sd]|] eqn:Ep; [| discriminate H].
  destruct (dec (S (length ht)) ht []) as [[[[ws k] off] w]|] eqn:Ed; [| discriminate H].
  apply andb_prop in H. destruct H as [H Hn].
  apply andb_prop in H. destruct H as [H Hb].
  apply andb_prop in H. destruct H as [Hne Hc].
  destruct (check (cap_of b n sd ++ ws) k off w) as [t|] eqn:Ec; [| discriminate Hc].
  apply tm_eqb_eq in Hc. subst t.
  exists b, n, sd, ws, k, off, w.
  split; [first [reflexivity | exact Ep] |].
  split; [apply negb_true_iff in Hne; apply Z.eqb_neq in Hne; exact Hne |].
  split; [exact Hb |].
  split; [exact Hn |].
  split; [first [reflexivity | exact Ed] |].
  intros stk0 loc stk Hcap Hrun.
  destruct (cap_run G memf uo bo b n sd L stk0) as [v Hv].
  pose proof (Hcap v Hv) as Ev.
  assert (Hext : forall x, upd_loc L n v x = L x).
  { intro x. unfold upd_loc. destruct (n =? x) eqn:E; [| reflexivity].
    apply Z.eqb_eq in E. subst x. symmetry. exact Ev. }
  pose proof (crun_ext G memf uo bo ws (upd_loc L n v) L stk0 Hext) as Hx.
  rewrite Hrun in Hx.
  destruct (crun G memf uo bo ws (upd_loc L n v, stk0)) as [[loc' stk']|] eqn:Er;
    [| exfalso; exact Hx].
  simpl in Hx. destruct Hx as [Hs _]. subst stk'.
  assert (Hall : crun G memf uo bo (cap_of b n sd ++ ws) (L, stk0) = Some (loc', stk)).
  { rewrite crun_app. rewrite Hv. exact Er. }
  destruct (check_sound L G memf uo bo Hmem (cap_of b n sd ++ ws) k off w (TL b)
              stk0 loc' stk Ec Hall) as [av [Ha Hin]].
  exists av. split; [exact Ha | exact Hin].
Qed.

(* ── a `for` over a list of 4-byte slots as it ships: the hold, the capture
   `local.get 8 ; i32.load 4 ; i32.const 4 ; i32.div_u ; local.set 9`, the
   counter's start and the loop's two openers, the exit test and the read
   `local.get 8 ; local.get 10 ; i32.const 4 ; i32.mul ; i32.add ;
   i32.load offset=12`, then the body, the step and the two `end`s ── *)
Example shipped_for_read :
  loop_class 17 [32;8;16;17]
    [32;8;40;2;4;65;4;110;33;9]
    [65;0;33;10;2;64;3;64]
    [32;10;32;9;79;13;1;32;8;32;10;65;4;108;106;40;2;12]
    [33;2;32;2;16;18;32;10;65;1;106;33;10;12;0;11;11] = 14.
Proof. vm_compute. reflexivity. Qed.

(* ── a loop over a string's bytes, no call and no store in it: the capture
   `local.get 0 ; i32.load 4 ; local.set 2`, the read
   `local.get 0 ; local.get 1 ; i32.add ; i32.load8_u offset=12` ── *)
Example shipped_byte_loop :
  loop_class 17 []
    [32;0;40;2;4;33;2]
    [65;0;33;1;66;0;33;3;2;64;3;64]
    [32;1;32;2;79;13;1;32;0;32;1;106;45;0;12]
    [65;192;1;113;26;32;1;65;1;106;33;1;12;0;11;11] = 13.
Proof. vm_compute. reflexivity. Qed.

(* ── two strings compared byte by byte: the test, a read of the other string
   and the read of the one whose length was captured, in one run; nothing in
   the loop writes or calls ── *)
Example shipped_compare_loop :
  loop_class 17 []
    [32;18;40;2;4;33;19]
    [65;0;33;20;2;64;3;64]
    [32;20;32;19;79;13;1;32;17;32;20;106;45;0;12;32;18;32;20;106;45;0;12]
    [71;4;64;65;0;33;21;12;2;11;32;20;65;1;106;33;20;12;0;11;11] = 13.
Proof. vm_compute. reflexivity. Qed.

(* A loop that hands the list itself to a call, with no hold before the
   capture: the core holds, and nothing stands behind the length word. *)
Example no_frame :
  loop_ok 17 []
    [32;8;40;2;4;65;4;110;33;9]
    [65;0;33;10;2;64;3;64]
    [32;10;32;9;79;13;1;32;8;32;10;65;4;108;106;40;2;12]
    [33;2;32;8;16;18;32;10;65;1;106;33;10;12;0;11;11] = false.
Proof. vm_compute. reflexivity. Qed.

(* The same loop when the test-and-access run leaves the list's own address
   on the stack for what follows: not kept, although `rest` never reads the
   local. *)
Example address_left_on_the_stack_is_not_kept :
  loop_class 17 []
    [32;8;40;2;4;65;4;110;33;9]
    [65;0;33;10;2;64;3;64]
    [32;10;32;9;79;13;1;32;8;32;8;32;10;65;4;108;106;40;2;12]
    [33;2;16;18;32;10;65;1;106;33;10;12;0;11;11] = 4.
Proof. vm_compute. reflexivity. Qed.

(* ── a loop that moves the elements out of a list nothing else holds
   (spec/wasm_cross/string_codepoint.almd as shipped): it asks for the
   block's count before the loop, and empties the slot it has just read ── *)
Example shipped_take_loop :
  loop_class 16 []
    [32;15;40;2;4;65;4;110;33;16]
    [65;0;33;17;32;15;35;3;79;32;15;40;2;0;65;1;70;113;33;18;2;64;3;64]
    [32;17;32;16;79;13;1;32;15;32;17;65;4;108;106;40;2;12]
    [33;1;32;18;4;64;32;15;32;17;65;4;108;106;65;0;54;2;12;5;32;1;16;16;11;2;64;32;1;16;20;11;32;17;65;1;106;33;17;12;0;11;11] = 20.
Proof. vm_compute. reflexivity. Qed.

(* ── a string walked character by character (spec/wasm_cross/
   assert_abort_eq.almd as shipped): the loop copies out of it ── *)
Example shipped_copy_out_loop :
  loop_class 16 []
    [32;4;40;2;4;33;5]
    [65;0;16;7;33;9;65;0;33;6;2;64;3;64]
    [32;6;32;5;79;13;1;32;4;32;6;106;45;0;12]
    [33;7;65;1;32;7;65;192;1;79;106;32;7;65;224;1;79;106;32;7;65;240;1;79;106;33;7;32;7;16;7;33;8;32;8;65;12;106;32;4;65;12;106;32;6;106;32;7;252;10;0;0;32;9;32;8;16;9;33;9;32;6;32;7;106;33;6;12;0;11;11] = 20.
Proof. vm_compute. reflexivity. Qed.

(* What the rule refuses, on the same loop. The slot emptied after the
   counter has moved on: *)
Example store_after_the_step_is_not_read :
  loop_class 16 []
    [32;15;40;2;4;65;4;110;33;16]
    [65;0;33;17;32;15;35;3;79;32;15;40;2;0;65;1;70;113;33;18;2;64;3;64]
    [32;17;32;16;79;13;1;32;15;32;17;65;4;108;106;40;2;12]
    [33;1;32;17;65;1;106;33;17;32;15;32;17;65;4;108;106;65;0;54;2;12;12;0;11;11] = 4.
Proof. vm_compute. reflexivity. Qed.

(* the store one slot further than the read: *)
Example store_to_the_next_slot_is_not_read :
  loop_class 16 []
    [32;15;40;2;4;65;4;110;33;16]
    [65;0;33;17;32;15;35;3;79;32;15;40;2;0;65;1;70;113;33;18;2;64;3;64]
    [32;17;32;16;79;13;1;32;15;32;17;65;4;108;106;40;2;12]
    [33;1;32;15;32;17;65;4;108;106;65;0;54;2;16;32;17;65;1;106;33;17;12;0;11;11] = 4.
Proof. vm_compute. reflexivity. Qed.

(* a wider store than the read: *)
Example wider_store_is_not_read :
  loop_class 16 []
    [32;15;40;2;4;65;4;110;33;16]
    [65;0;33;17;32;15;35;3;79;32;15;40;2;0;65;1;70;113;33;18;2;64;3;64]
    [32;17;32;16;79;13;1;32;15;32;17;65;4;108;106;40;2;12]
    [33;1;32;15;32;17;65;4;108;106;65;0;55;2;12;32;17;65;1;106;33;17;12;0;11;11] = 4.
Proof. vm_compute. reflexivity. Qed.

(* the store inside a loop of its own, where a second turn could run it: *)
Example store_in_an_inner_loop_is_not_read :
  loop_class 16 []
    [32;15;40;2;4;65;4;110;33;16]
    [65;0;33;17;32;15;35;3;79;32;15;40;2;0;65;1;70;113;33;18;2;64;3;64]
    [32;17;32;16;79;13;1;32;15;32;17;65;4;108;106;40;2;12]
    [33;1;3;64;32;15;32;17;65;4;108;106;65;0;54;2;12;11;32;17;65;1;106;33;17;12;0;11;11] = 4.
Proof. vm_compute. reflexivity. Qed.

(* the store after the loop, reached from the exit test and not the read: *)
Example store_past_the_loop_is_not_read :
  loop_class 16 []
    [32;15;40;2;4;65;4;110;33;16]
    [65;0;33;17;32;15;35;3;79;32;15;40;2;0;65;1;70;113;33;18;2;64;3;64]
    [32;17;32;16;79;13;1;32;15;32;17;65;4;108;106;40;2;12]
    [33;1;32;17;65;1;106;33;19;12;0;11;32;15;32;17;65;4;108;106;65;0;54;2;12;11] = 4.
Proof. vm_compute. reflexivity. Qed.

(* a store to the length word itself: *)
Example store_to_the_length_is_not_read :
  loop_class 16 []
    [32;15;40;2;4;65;4;110;33;16]
    [65;0;33;17;32;15;35;3;79;32;15;40;2;0;65;1;70;113;33;18;2;64;3;64]
    [32;17;32;16;79;13;1;32;15;32;17;65;4;108;106;40;2;12]
    [33;1;32;15;65;0;54;2;4;32;17;65;1;106;33;17;12;0;11;11] = 4.
Proof. vm_compute. reflexivity. Qed.

(* the list copied into rather than out of: *)
Example copy_into_the_block_is_not_read :
  loop_class 16 []
    [32;15;40;2;4;65;4;110;33;16]
    [65;0;33;17;32;15;35;3;79;32;15;40;2;0;65;1;70;113;33;18;2;64;3;64]
    [32;17;32;16;79;13;1;32;15;32;17;65;4;108;106;40;2;12]
    [33;1;32;15;65;12;106;32;1;65;4;252;10;0;0;32;17;65;1;106;33;17;12;0;11;11] = 4.
Proof. vm_compute. reflexivity. Qed.

(* the list's address kept in another local, stored, and passed on: *)
Example address_kept_in_a_local_is_not_read :
  loop_class 16 []
    [32;15;40;2;4;65;4;110;33;16]
    [65;0;33;17;32;15;35;3;79;32;15;40;2;0;65;1;70;113;33;18;2;64;3;64]
    [32;17;32;16;79;13;1;32;15;32;17;65;4;108;106;40;2;12]
    [33;1;32;1;16;16;32;15;65;12;106;33;19;32;17;65;1;106;33;17;12;0;11;11] = 4.
Proof. vm_compute. reflexivity. Qed.

Example address_stored_is_not_read :
  loop_class 16 []
    [32;15;40;2;4;65;4;110;33;16]
    [65;0;33;17;32;15;35;3;79;32;15;40;2;0;65;1;70;113;33;18;2;64;3;64]
    [32;17;32;16;79;13;1;32;15;32;17;65;4;108;106;40;2;12]
    [33;1;32;1;32;15;54;2;12;32;17;65;1;106;33;17;12;0;11;11] = 4.
Proof. vm_compute. reflexivity. Qed.

Example address_passed_on_is_not_read :
  loop_class 16 []
    [32;15;40;2;4;65;4;110;33;16]
    [65;0;33;17;32;15;35;3;79;32;15;40;2;0;65;1;70;113;33;18;2;64;3;64]
    [32;17;32;16;79;13;1;32;15;32;17;65;4;108;106;40;2;12]
    [33;1;32;15;32;1;16;16;32;17;65;1;106;33;17;12;0;11;11] = 4.
Proof. vm_compute. reflexivity. Qed.

(* and the address on the stack across a branch: *)
Example address_across_a_branch_is_not_read :
  loop_class 16 []
    [32;15;40;2;4;65;4;110;33;16]
    [65;0;33;17;32;15;35;3;79;32;15;40;2;0;65;1;70;113;33;18;2;64;3;64]
    [32;17;32;16;79;13;1;32;15;32;17;65;4;108;106;40;2;12]
    [33;1;32;1;16;16;32;15;32;1;13;0;26;32;17;65;1;106;33;17;12;0;11;11] = 4.
Proof. vm_compute. reflexivity. Qed.

(* The read scales by 8 while the count is in slots of 4. *)
Example refuses_other_stride :
  loop_core
    [32;8;40;2;4;65;4;110;33;9]
    [65;0;33;10;2;64;3;64]
    [32;10;32;9;79;13;1;32;8;32;10;65;8;108;106;40;2;12]
    [33;2;32;10;65;1;106;33;10;12;0;11;11] = false.
Proof. vm_compute. reflexivity. Qed.

(* The read is one slot further than the test allows. *)
Example refuses_next_slot :
  loop_core
    [32;8;40;2;4;65;4;110;33;9]
    [65;0;33;10;2;64;3;64]
    [32;10;32;9;79;13;1;32;8;32;10;65;4;108;106;40;2;16]
    [33;2;32;10;65;1;106;33;10;12;0;11;11] = false.
Proof. vm_compute. reflexivity. Qed.

(* The count was captured from another block than the one read. *)
Example refuses_other_block :
  loop_core
    [32;7;40;2;4;65;4;110;33;9]
    [65;0;33;10;2;64;3;64]
    [32;10;32;9;79;13;1;32;8;32;10;65;4;108;106;40;2;12]
    [33;2;32;10;65;1;106;33;10;12;0;11;11] = false.
Proof. vm_compute. reflexivity. Qed.

(* The body assigns the list's local: the next turn reads another block
   against the old count. *)
Example refuses_reassigned_base :
  loop_core
    [32;8;40;2;4;65;4;110;33;9]
    [65;0;33;10;2;64;3;64]
    [32;10;32;9;79;13;1;32;8;32;10;65;4;108;106;40;2;12]
    [33;2;32;2;33;8;32;10;65;1;106;33;10;12;0;11;11] = false.
Proof. vm_compute. reflexivity. Qed.

(* The body assigns the count's local. *)
Example refuses_reassigned_count :
  loop_core
    [32;8;40;2;4;65;4;110;33;9]
    [65;0;33;10;2;64;3;64]
    [32;10;32;9;79;13;1;32;8;32;10;65;4;108;106;40;2;12]
    [33;2;65;99;33;9;32;10;65;1;106;33;10;12;0;11;11] = false.
Proof. vm_compute. reflexivity. Qed.

(* No exit test before the read. *)
Example refuses_untested_read :
  loop_core
    [32;8;40;2;4;65;4;110;33;9]
    [65;0;33;10;2;64;3;64]
    [32;8;32;10;65;4;108;106;40;2;12]
    [33;2;32;10;65;1;106;33;10;12;0;11;11] = false.
Proof. vm_compute. reflexivity. Qed.

(* The test leaves the loop when the counter is ABOVE the count, so the turn
   with the counter equal to it reads one slot past the end. *)
Example refuses_off_by_one_test :
  loop_core
    [32;8;40;2;4;65;4;110;33;9]
    [65;0;33;10;2;64;3;64]
    [32;10;32;9;75;13;1;32;8;32;10;65;4;108;106;40;2;12]
    [33;2;32;10;65;1;106;33;10;12;0;11;11] = false.
Proof. vm_compute. reflexivity. Qed.

(* The strings stop before the loop closes: an instruction after them could
   assign the base and the back edge bring it to the read. *)
Example refuses_open_loop :
  loop_core
    [32;8;40;2;4;65;4;110;33;9]
    [65;0;33;10;2;64;3;64]
    [32;10;32;9;79;13;1;32;8;32;10;65;4;108;106;40;2;12]
    [33;2;32;10;65;1;106;33;10;12;0] = false.
Proof. vm_compute. reflexivity. Qed.

(* ── the proposal almide-anchor-check's loop cutter prints for its own test
   module (crates/almide-anchor-check/tests/loops.rs): held, and with
   nothing in the loop that writes, calls or reads the list's local but the
   access ── *)
Example cutter_for_read :
  loop_class 0 [32;0;16;0]
    [32;0;40;2;4;65;4;110;33;1]
    [65;0;33;2;2;64;3;64]
    [32;2;32;1;79;13;1;32;0;32;2;65;4;108;106;40;2;12]
    [33;3;32;2;65;1;106;33;2;12;0;11;11] = 15.
Proof. vm_compute. reflexivity. Qed.

Example refuses_cutter_read_one_slot_further :
  loop_core
    [32;0;40;2;4;65;4;110;33;1]
    [65;0;33;2;2;64;3;64]
    [32;2;32;1;79;13;1;32;0;32;2;65;4;108;106;40;2;16]
    [33;3;32;2;65;1;106;33;2;12;0;11;11] = false.
Proof. vm_compute. reflexivity. Qed.

(* ══ A CONTROL ON THE LENGTH TABLE ════════════════════════════════════ *)

(* The scans rest on `step1` reading each instruction's length as the binary
   format has it. Nothing here proves that; this is the control that tests
   it: the lengths `step1` gives the instructions of a byte string, in order,
   compared with the lengths an independent decoder found for the same
   bytes. *)
Fixpoint scan_lens (fuel : nat) (bs : list Z) : option (list Z) :=
  match fuel with
  | O => None
  | S f =>
      match bs with
      | [] => Some []
      | _ :: _ =>
          match step1 bs with
          | None => None
          | Some (_, r) =>
              match scan_lens f r with
              | Some ls => Some (Z.of_nat (length bs) - Z.of_nat (length r) :: ls)
              | None => None
              end
          end
      end
  end.

Fixpoint zs_eqb (a b : list Z) : bool :=
  match a, b with
  | [], [] => true
  | x :: a', y :: b' => (x =? y) && zs_eqb a' b'
  | _, _ => false
  end.

Definition lens_ok (bs ls : list Z) : bool :=
  match scan_lens (S (length bs)) bs with
  | Some l => zs_eqb l ls
  | None => false
  end.

(* `i32.const 0 ; local.set 10 ; block ; loop ; local.get 300 ; i64.load
   offset=12 ; br 0 ; end ; end`: a two-byte local index among them. *)
Example lens_of_a_loop :
  lens_ok [65;0;33;10;2;64;3;64;32;172;2;41;3;12;12;0;11;11] [2;2;2;2;3;3;2;1;1] = true.
Proof. vm_compute. reflexivity. Qed.

Example lens_refuses_a_shifted_boundary :
  lens_ok [65;0;33;10;2;64;3;64;32;172;2;41;3;12;12;0;11;11] [2;2;2;2;2;4;2;1;1] = false.
Proof. vm_compute. reflexivity. Qed.

Print Assumptions loop_sound.
Print Assumptions same_slot.

(* Almide trust spine — an access to the first twelve bytes of a block the
   function ALLOCATED, held in a local across calls of other functions.

   GuardHeader.v's rule accepts a header word addressed by "what an
   allocation of the window returned" (`HBFresh`), and GuardRulesAdequate.v
   says what that is in a run: what a call of the allocator, earlier in this
   run, left. The window it reads is a window of bytes, and a window of bytes
   stops at a call of another function: a function that allocates a block,
   passes it to a routine that fills it, and then reads the block's length
   word is, to that rule, addressed through "a local the function assigns".

   Here the function's tree is asked, by a path that may pass a call:

     `header_fresh_tree_ok`        the tree gives a path from byte `a` to the
                                   access at byte `p`; run as GuardPath.v's
                                   `prun` runs a path, the access is
                                   addressed, with nothing added, by WHAT AN
                                   ALLOCATION OF THE PATH RETURNED, and the
                                   path's own record holds that allocation;
                                   the access's own offset and width keep it
                                   in the first twelve bytes.

     `header_fresh_tree_adequate`  then, in EVERY run of the function's tree,
                                   each time the run stands at the access
                                   with its operands on the stack, the
                                   address there is what a call of the
                                   allocator, met earlier in this same run
                                   at an instruction of the tree, left.

   What it does NOT say: that the allocator hands out a block (that is the
   allocator's contract, as for every other use of what it returns), nor that
   the block is still live at the access: a release of it by a call the path
   passes is not looked for. Position only, against a block the run made. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardThrough.
Import ListNotations.
Open Scope Z_scope.

Definition header_fresh_tree_ok (alloc : Z) (a p : nat) (tree : list node) : bool :=
  match tree_reading_c alloc a p tree with
  | WFound ws f =>
      match prun ws (mkP [] [] [] O O O []) with
      | Some s =>
          match acc_of f, addr_of f (pstk s) with
          | Some (off, wd), Some (XA k) =>
              (0 <=? off) && (0 <=? wd) && (off + wd <=? 12)
              && existsb (fun e : nat * ptm => Nat.eqb (fst e) k) (pallocs s)
          | _, _ => false
          end
      | None => false
      end
  | _ => false
  end.

(* In every run of a list of path instructions: the address the access finds
   is what the term stands for, and the allocations the run recorded are the
   path's. *)
Lemma ws_addr_sound : forall ws f s A,
  prun ws (mkP [] [] [] O O O []) = Some s ->
  addr_of f (pstk s) = Some A ->
  forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
    qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
    match f with
    | FLoad _ _ => exists r, stk = pden L0 G mem ret hav jv uo bo A :: r
    | FStore _ _ => exists x r, stk = x :: pden L0 G mem ret hav jv uo bo A :: r
    | _ => False
    end
    /\ log = den_log L0 G mem ret hav jv uo bo (pallocs s).
Proof.
  intros ws f s A Es Ea L0 G mem ret hav jv uo bo under loc stk v mv gv log Hrun.
  assert (H1 : sim L0 G mem ret hav jv uo bo under (mkP [] [] [] O O O []) (L0, under, O, O, O, [])).
  { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
    repeat split; auto. }
  pose proof (prun_sound L0 G mem ret hav jv uo bo ws under _ _ s _ H1 Es Hrun) as Hs.
  cbn [sim] in Hs. destruct Hs as (Hstk & _ & _ & _ & _ & _ & Elog).
  split; [| exact Elog].
  destruct f as [| | o1 w1 | o1 w1 | g]; cbn [addr_of] in Ea; try discriminate Ea.
  - destruct (pstk s) as [|t0 r0] eqn:Ep; [discriminate Ea |].
    injection Ea as Ea. subst t0.
    exists (map (pden L0 G mem ret hav jv uo bo) r0 ++ under). subst stk. reflexivity.
  - destruct (pstk s) as [|t0 r0] eqn:Ep; [discriminate Ea |].
    destruct r0 as [|t1 r1]; [discriminate Ea |].
    injection Ea as Ea. subst t1.
    exists (pden L0 G mem ret hav jv uo bo t0), (map (pden L0 G mem ret hav jv uo bo) r1 ++ under).
    subst stk. reflexivity.
Qed.

Theorem header_fresh_tree_adequate : forall alloc a p tree,
  header_fresh_tree_ok alloc a p tree = true ->
  incb (poss tree) = true ->
  exists f off wd,
    reading_fin alloc a p tree = Some f
    /\ acc_of f = Some (off, wd)
    /\ 0 <= off /\ 0 <= wd /\ off + wd <= 12
    /\ forall uo bo O fuel s tr o,
         run uo bo O fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (needs f <= length (cstk x))%nat ->
         exists adr,
           addr_at f (cstk x) adr
           /\ based_run O alloc tree (HBFresh 0) tr x adr.
Proof.
  intros alloc a p tree H Hinc. unfold header_fresh_tree_ok in H.
  destruct (tree_reading_c alloc a p tree) as [ws f | acc |] eqn:Ht; try discriminate H.
  destruct (prun ws (mkP [] [] [] O O O [])) as [s0|] eqn:Es; [| discriminate H].
  destruct (acc_of f) as [[off wd]|] eqn:Eacc; [| discriminate H].
  destruct (addr_of f (pstk s0)) as [A|] eqn:Ea; [| discriminate H].
  destruct A; try discriminate H.
  apply andb_prop in H. destruct H as [H Hal].
  apply andb_prop in H. destruct H as [H Hle].
  apply andb_prop in H. destruct H as [Hoff Hwd].
  apply Z.leb_le in Hoff. apply Z.leb_le in Hwd. apply Z.leb_le in Hle.
  apply existsb_exists in Hal. destruct Hal as ([k' t] & Hin & Ek).
  cbn [fst] in Ek. apply Nat.eqb_eq in Ek. subst k'.
  exists f, off, wd.
  split; [unfold reading_fin; rewrite Ht; reflexivity |]. split; [exact Eacc |].
  split; [exact Hoff |]. split; [exact Hwd |]. split; [exact Hle |].
  unfold tree_reading_c in Ht.
  destruct (find (fuel_of tree) a tree) as [suf|] eqn:Ef; [| discriminate Ht].
  destruct (has p suf) eqn:Eh; [| discriminate Ht].
  intros uo bo O fuel s tr o Hr x Hx Hn.
  destruct (adequate_machine uo bo O true alloc p fuel tree s tr o (fuel_of tree) a suf (fuel_of tree)
              ws f Hr (incb_nodup _ Hinc) Ef Eh Ht x Hx)
    as (sa & Hh & loc & stk & v & mv & gv & log & below & Hq & _ & Hs & _ & _ & HA).
  destruct (ws_addr_sound ws f s0 _ Es Ea
              (cloc sa) (hG Hh) (hmem Hh) (hret Hh) (hhav Hh) (hjv Hh) uo bo (cstk sa)
              loc stk v mv gv log Hq) as [Hshape Elog].
  cbn [pden] in Hshape.
  exists (hret Hh k). split.
  - apply (addr_at_app f (cstk x) below (hret Hh k) Hn). rewrite <- Hs. exact Hshape.
  - cbn [based_run].
    assert (Hin' : In (k, pden (cloc sa) (hG Hh) (hmem Hh) (hret Hh) (hhav Hh) (hjv Hh) uo bo t) log).
    { rewrite Elog. unfold den_log.
      exact (in_map (fun e : nat * ptm =>
                       (fst e, pden (cloc sa) (hG Hh) (hmem Hh) (hret Hh) (hhav Hh) (hjv Hh) uo bo (snd e)))
                    (pallocs s0) (k, t) Hin). }
    rewrite Forall_forall in HA.
    destruct (HA _ Hin') as (q & y & Hq' & Ha & Hy & E & Hbf). cbn [fst snd] in Hy, E.
    exists q, y, (pden (cloc sa) (hG Hh) (hmem Hh) (hret Hh) (hhav Hh) (hjv Hh) uo bo t).
    split; [exact Hq' |]. split; [exact Ha |]. split; [exact Hy |].
    split; [exact E | exact Hbf].
Qed.

Print Assumptions header_fresh_tree_adequate.

(* Every listed access of one function: `(a, p)`. *)
Definition headers_fresh_tree_ok (alloc : Z) (tree : list node) (cs : list (nat * nat)) : bool :=
  incb (poss tree)
  && forallb (fun c => header_fresh_tree_ok alloc (fst c) (snd c) tree) cs.

(* ══ EXAMPLE ═══════════════════════════════════════════════════════════

   GuardThrough.v's module (function 7 the allocator, function 9 takes one
   number and leaves one).

     i32.const 16 ; call 7 ; local.set 2            (a block, kept in local 2)
     local.get 1 ; call 9 ; drop                    (another function is called)
     local.get 2 ; i32.load offset=4                (the load: byte 13)

   No window of bytes reaches from the allocation to the load. The tree's
   reading passes `call 9`: the load is at what the allocation returned. *)
Definition ex_kept : list Z :=
  [ 65; 16; 16; 7; 33; 2; 32; 1; 16; 9; 26; 32; 2; 40; 2; 4; 26; 11 ].

Definition ex_kept_tree : list node :=
  match parse_body ex_sig9 (fun _ => None) ex_kept with
  | Some ns => ns
  | None => []
  end.

Example the_block_kept_across_a_call_is_placed :
  headers_fresh_tree_ok 7 ex_kept_tree [(0%nat, 13%nat)] = true.
Proof. vm_compute. reflexivity. Qed.

(* A path that starts after the allocation does not have it. *)
Example not_from_after_the_allocation :
  header_fresh_tree_ok 7 4 13 ex_kept_tree = false.
Proof. vm_compute. reflexivity. Qed.

(* Offset 12 is the payload, not the header. *)
Definition ex_kept_payload_tree : list node :=
  match parse_body ex_sig9 (fun _ => None)
          [ 65; 16; 16; 7; 33; 2; 32; 1; 16; 9; 26; 32; 2; 40; 2; 12; 26; 11 ] with
  | Some ns => ns
  | None => []
  end.

Example not_past_the_header :
  header_fresh_tree_ok 7 0 13 ex_kept_payload_tree = false.
Proof. vm_compute. reflexivity. Qed.

(* The local is assigned what the other call returned: no longer the block.
     ... ; local.get 1 ; call 9 ; local.set 2 ; local.get 2 ; i32.load offset=4 *)
Definition ex_kept_reset_tree : list node :=
  match parse_body ex_sig9 (fun _ => None)
          [ 65; 16; 16; 7; 33; 2; 32; 1; 16; 9; 33; 2; 32; 2; 40; 2; 4; 26; 11 ] with
  | Some ns => ns
  | None => []
  end.

Example not_when_the_local_is_assigned_again :
  header_fresh_tree_ok 7 0 14 ex_kept_reset_tree = false.
Proof. vm_compute. reflexivity. Qed.

(* The function numbered as the allocator is another one: the call at byte 2
   is then no allocation. *)
Example not_with_another_allocator :
  header_fresh_tree_ok 9 0 13 ex_kept_tree = false.
Proof. vm_compute. reflexivity. Qed.

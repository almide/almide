(* Almide trust spine — an access to the first twelve bytes at an address the
   function was HANDED, through a local it copied the address into.

   GuardHeader.v's rule accepts an access addressed by "what local `l` holds
   at the access", in the first twelve bytes. That is a statement about a
   block's header only when `l` is known to hold a block's address, and the
   one case this development can say so much about is a local the function
   never assigns: it holds, in every state, what the function was entered
   with (GuardFunction.v's `local_kept`). A function that first copies its
   argument into another local (`local.get 0 ; local.set 8 ; local.get 8 ;
   i32.load`, as the compiler writes a borrow) is addressed through a local
   it DOES assign, and nothing is said of what that local holds.

   Here the tree is asked where the address came from:

     `header_start_ok`        the tree gives a path from byte `a` to the
                              access at byte `p`, a call on the way or not;
                              run as GuardPath.v's `prun` runs a path, the
                              expression the access is addressed by is, with
                              nothing added, WHAT LOCAL `n` HELD WHERE THE
                              PATH STARTS; the function never assigns `n`;
                              and the access's own offset and width keep it
                              in the first twelve bytes.

     `header_start_adequate`  then, in EVERY run of the function's tree, each
                              time the run stands at the access with its
                              operands on the stack, the address there is
                              the value local `n` held when the run STARTED:
                              for a run of the function from its entry, its
                              `n`-th argument.

   What it does NOT say, and it is what GuardHeader.v does not say either:
   that the argument is the address of a block, let alone a live one. The
   access is reduced to that one premise about the caller. Position only. *)

From Stdlib Require Import ZArith List Bool Lia PeanoNat.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic GuardRulesAdequate
  GuardModule GuardWrites GuardFunction GuardThrough.
Import ListNotations.
Open Scope Z_scope.

Definition header_start_ok (alloc : Z) (a p : nat) (tree : list node) (n : Z) : bool :=
  never_set tree n
  && match tree_reading_c alloc a p tree with
     | WFound ws f =>
         match prun ws (mkP [] [] [] O O O []) with
         | Some s =>
             match acc_of f, addr_of f (pstk s) with
             | Some (off, wd), Some A =>
                 ptm_eqb A (XL n) && (0 <=? off) && (0 <=? wd) && (off + wd <=? 12)
             | _, _ => false
             end
         | None => false
         end
     | _ => false
     end.

(* In every run of a list of path instructions, however it was read: the
   address the access finds is what local `n` held at the start. *)
Lemma start_ws_sound : forall ws f s n,
  prun ws (mkP [] [] [] O O O []) = Some s ->
  addr_of f (pstk s) = Some (XL n) ->
  forall L0 G mem ret hav jv uo bo under loc stk v mv gv log,
    qrun G mem ret hav jv uo bo ws (L0, under, O, O, O, []) = Some (loc, stk, v, mv, gv, log) ->
    match f with
    | FLoad _ _ => exists r, stk = L0 n :: r
    | FStore _ _ => exists x r, stk = x :: L0 n :: r
    | _ => False
    end.
Proof.
  intros ws f s n Es Ea L0 G mem ret hav jv uo bo under loc stk v mv gv log Hrun.
  assert (H1 : sim L0 G mem ret hav jv uo bo under (mkP [] [] [] O O O []) (L0, under, O, O, O, [])).
  { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
    repeat split; auto. }
  pose proof (prun_sound L0 G mem ret hav jv uo bo ws under _ _ s _ H1 Es Hrun) as Hs.
  cbn [sim] in Hs. destruct Hs as (Hstk & _).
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

Theorem header_start_adequate : forall alloc a p tree n,
  header_start_ok alloc a p tree n = true ->
  incb (poss tree) = true ->
  exists f off wd,
    reading_fin alloc a p tree = Some f
    /\ acc_of f = Some (off, wd)
    /\ 0 <= off /\ 0 <= wd /\ off + wd <= 12
    /\ forall uo bo O fuel s tr o,
         run uo bo O fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (needs f <= length (cstk x))%nat ->
         addr_at f (cstk x) (cloc s n).
Proof.
  intros alloc a p tree n H Hinc. unfold header_start_ok in H.
  apply andb_prop in H. destruct H as [Hnever H].
  destruct (tree_reading_c alloc a p tree) as [ws f | acc |] eqn:Ht; try discriminate H.
  destruct (prun ws (mkP [] [] [] O O O [])) as [s0|] eqn:Es; [| discriminate H].
  destruct (acc_of f) as [[off wd]|] eqn:Eacc; [| discriminate H].
  destruct (addr_of f (pstk s0)) as [A|] eqn:Ea; [| discriminate H].
  apply andb_prop in H. destruct H as [H Hle].
  apply andb_prop in H. destruct H as [H Hwd].
  apply andb_prop in H. destruct H as [HA Hoff].
  apply Z.leb_le in Hoff. apply Z.leb_le in Hwd. apply Z.leb_le in Hle.
  apply ptm_eqb_eq in HA. subst A.
  exists f, off, wd.
  split; [unfold reading_fin; rewrite Ht; reflexivity |]. split; [exact Eacc |].
  split; [exact Hoff |]. split; [exact Hwd |]. split; [exact Hle |].
  unfold tree_reading_c in Ht.
  destruct (find (fuel_of tree) a tree) as [suf|] eqn:Ef; [| discriminate Ht].
  destruct (has p suf) eqn:Eh; [| discriminate Ht].
  intros uo bo O fuel s tr o Hr x Hx Hn.
  destruct (adequate_machine_at uo bo O true alloc p fuel tree s tr o (fuel_of tree) a suf (fuel_of tree)
              ws f Hr (incb_nodup _ Hinc) Ef Eh Ht x Hx)
    as (sa & Hh & loc & stk & v & mv & gv & log & below & Hsa & Hq & _ & Hs & _).
  pose proof (start_ws_sound ws f s0 n Es Ea
                (cloc sa) (hG Hh) (hmem Hh) (hret Hh) (hhav Hh) (hjv Hh) uo bo (cstk sa)
                loc stk v mv gv log Hq) as Hshape.
  destruct (local_kept uo bo O fuel tree s tr o n Hr Hnever) as [Hkept _].
  rewrite (Hkept a sa Hsa) in Hshape.
  apply (addr_at_app f (cstk x) below (cloc s n) Hn). rewrite <- Hs. exact Hshape.
Qed.

Print Assumptions header_start_adequate.

(* Every listed access of one function: `(a, p, n)`. *)
Definition headers_start_ok (alloc : Z) (tree : list node) (cs : list (nat * nat * Z)) : bool :=
  incb (poss tree)
  && forallb (fun c => header_start_ok alloc (fst (fst c)) (snd (fst c)) tree (snd c)) cs.

(* ══ EXAMPLE ═══════════════════════════════════════════════════════════

   GuardThrough.v's module (function 9 takes one number and leaves one).

     local.get 0 ; local.set 2                      (the argument, copied)
     local.get 1 ; call 9 ; drop
     local.get 2 ; i32.load offset=4                (the load: byte 11)

   The load is through local 2, which the function assigns. The tree says
   what local 2 holds there: the function's argument 0. *)
Definition ex_copied : list Z :=
  [ 32; 0; 33; 2; 32; 1; 16; 9; 26; 32; 2; 40; 2; 4; 26 ].

Definition ex_copied_tree : list node :=
  match parse_body ex_sig9 (fun _ => None) (ex_copied ++ [11]) with
  | Some ns => ns
  | None => []
  end.

Example the_copy_of_the_argument_is_placed :
  header_start_ok 7 0 11 ex_copied_tree 0 = true.
Proof. vm_compute. reflexivity. Qed.

(* Not argument 1; and not twelve bytes on (offset 12 is the payload). *)
Example not_the_other_argument :
  header_start_ok 7 0 11 ex_copied_tree 1 = false.
Proof. vm_compute. reflexivity. Qed.

Definition ex_copied_payload_tree : list node :=
  match parse_body ex_sig9 (fun _ => None)
          ([ 32; 0; 33; 2; 32; 1; 16; 9; 26; 32; 2; 40; 2; 12; 26 ] ++ [11]) with
  | Some ns => ns
  | None => []
  end.

Example not_past_the_header :
  header_start_ok 7 0 11 ex_copied_payload_tree 0 = false.
Proof. vm_compute. reflexivity. Qed.

(* A path that starts after the copy does not know where local 2's value
   came from: the address is what local 2 held there, and the function
   assigns local 2. *)
Example not_from_after_the_copy :
  header_start_ok 7 4 11 ex_copied_tree 2 = false.
Proof. vm_compute. reflexivity. Qed.

(* A function that assigns the argument itself: local 0 is not, in every
   state, what the function was entered with.
     local.get 0 ; local.set 2 ; i32.const 0 ; local.set 0 ; local.get 2 ; i32.load offset=4 *)
Definition ex_arg_assigned_tree : list node :=
  match parse_body ex_sig9 (fun _ => None)
          ([ 32; 0; 33; 2; 65; 0; 33; 0; 32; 2; 40; 2; 4; 26 ] ++ [11]) with
  | Some ns => ns
  | None => []
  end.

Example not_when_the_argument_is_assigned :
  header_start_ok 7 0 10 ex_arg_assigned_tree 0 = false.
Proof. vm_compute. reflexivity. Qed.

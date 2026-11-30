(* Almide trust spine — the header, tag and static-address rules, of a run
   of the function.

   GuardHeader.v, GuardTag.v and GuardStatic.v each read a window as
   GuardPath.v does (`pdec`) and prove something of every run of
   GuardPath.v's machine over the instructions read: the address the access
   takes is the value a local holds, the tag word beside it is a kind, the
   address is a constant below the heap. Like GuardPath.v's own rule, that
   is a statement about a machine this development defines.

   GuardPathAdequate.v's `adequate_same_machine` ties that machine to a run
   of the function (GuardWasmRef.v's `run`), rule or no rule. Here it is put
   under each of the three: with the two computations the path rule is asked
   (`incb`, once per function; `same_reading`, once per window), a window
   the rule accepts is a statement about EVERY RUN OF THE FUNCTION, whenever
   it comes to the access.

   `needs f <= length (cstk x)`: the access's operands are on the stack of
   the block it is in, as they are in a validated function. *)

From Stdlib Require Import ZArith List Bool Lia.
From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef
  GuardWasmFrame GuardPathAdequate GuardAcquire GuardHeader GuardTag GuardStatic.
Import ListNotations.
Open Scope Z_scope.

(* The address an access takes off the stack: on top for a load, under the
   value for a store. *)
Definition addr_at (f : fin) (stk : list Z) (a : Z) : Prop :=
  match f with
  | FLoad _ _ => exists r, stk = a :: r
  | FStore _ _ => exists v r, stk = v :: a :: r
  | _ => False
  end.

(* An address on a stack that is the block's own stack on top of others is
   on the block's own, when the access's operands are. *)
Lemma addr_at_app : forall f (l below : list Z) a,
  (needs f <= length l)%nat ->
  (match f with
   | FLoad _ _ => exists r, l ++ below = a :: r
   | FStore _ _ => exists v r, l ++ below = v :: a :: r
   | _ => False
   end) ->
  addr_at f l a.
Proof.
  intros f l below a Hn H. destruct f as [| | off w | off w | g]; cbn [addr_at needs] in *; try contradiction.
  - destruct H as (r & E). destruct l as [|y l']; cbn [length] in Hn; [lia |].
    cbn [app] in E. injection E as -> _. exists l'. reflexivity.
  - destruct H as (v & r & E). destruct l as [|y [|z l']]; cbn [length] in Hn; try lia.
    cbn [app] in E. injection E as -> -> _. exists v, l'. reflexivity.
Qed.

(* ── the header rule ──

   The address is the value local `l` holds at the access (`HBLocal`), that
   value wrapped to 32 bits (`HBWrap`), or what an allocation on the path
   returned (`HBFresh`): then the run came to an instruction of the tree
   that calls function `alloc` (at byte `q`, in state `y`, with `sz` on top
   of the stack), and the address is what that call left. *)
Definition based_run (O : orc) (alloc : Z) (tree : list node) (b : hbase) (tr : trace) (x : cst) (a : Z)
  : Prop :=
  match b with
  | HBLocal l => a = cloc x l
  | HBWrap l => a = u64 (cloc x l) mod M32
  | HBFresh _ =>
      exists q y sz, In (q, y) tr /\ In q (aposs alloc tree) /\ hd_error (cstk y) = Some sz
                     /\ a = oval O (cev y) 0%nat
                     /\ (cev y < cev x)%nat
  end.

(* The allocation a certificate names is one the path made: the run over
   expressions recorded it. A computation beside the rule's own (the rule
   itself only reads that the address IS allocation `k`'s). *)
Definition fresh_ok (b : hbase) (ws : list pin) : bool :=
  match b with
  | HBFresh k =>
      match prun ws (mkP [] [] [] O O O []) with
      | Some s => existsb (fun e : nat * ptm => Nat.eqb (fst e) k) (pallocs s)
      | None => false
      end
  | _ => true
  end.

Definition fresh_w (alloc : Z) (b : hbase) (w rest : list Z) : bool :=
  match pdec alloc (S (length w + length rest)) w rest [] with
  | Some (ws, _) => fresh_ok b ws
  | None => false
  end.

Theorem header_adequate : forall alloc b w rest a p tree,
  header_ok alloc b w rest = true ->
  fresh_w alloc b w rest = true ->
  incb (poss tree) = true ->
  same_reading alloc a p tree w rest ->
  exists ws f off wd,
    pdec alloc (S (length w + length rest)) w rest [] = Some (ws, f)
    /\ acc_of f = Some (off, wd)
    /\ 0 <= off /\ 0 < wd /\ off + wd <= 12
    /\ forall uo bo O fuel s tr o,
         run uo bo O fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (needs f <= length (cstk x))%nat ->
         exists adr,
           addr_at f (cstk x) adr
           /\ based_run O alloc tree b tr x adr.
Proof.
  intros alloc b w rest a p tree Hok Hfr Hinc Hsame.
  destruct (header_sound alloc b w rest Hok) as (ws & f & off & wd & Ed & Eacc & H0 & H1 & H2 & Hall).
  destruct (adequate_same_machine alloc a p tree w rest Hinc Hsame) as (ws' & f' & Ed' & Hrun).
  rewrite Ed in Ed'. injection Ed' as <- <-.
  unfold fresh_w in Hfr. rewrite Ed in Hfr.
  exists ws, f, off, wd. repeat (split; [assumption |]).
  intros uo bo O fuel s tr o Hr x Hx Hn.
  destruct (Hrun uo bo O fuel s tr o Hr x Hx)
    as (sa & H & loc & stk & v & mv & gv & log & below & Hq & Hl & Hs & _ & _ & HA).
  destruct (Hall (cloc sa) (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo (cstk sa) loc stk v mv gv log Hq)
    as (adr & Hshape & Hb).
  exists adr. split.
  - apply (addr_at_app f (cstk x) below adr Hn). rewrite <- Hs. exact Hshape.
  - destruct b as [l | l | k]; cbn [based based_run fresh_ok] in *.
    + rewrite <- (Hl l). exact Hb.
    + rewrite <- (Hl l). exact Hb.
    + destruct (prun ws (mkP [] [] [] 0%nat 0%nat 0%nat [])) as [sp|] eqn:Es; [| discriminate Hfr].
      apply existsb_exists in Hfr. destruct Hfr as ([k' t] & Hin & Ek).
      cbn [fst] in Ek. apply Nat.eqb_eq in Ek. subst k'.
      assert (S0 : sim (cloc sa) (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo (cstk sa)
                       (mkP [] [] [] 0%nat 0%nat 0%nat []) (cloc sa, cstk sa, 0%nat, 0%nat, 0%nat, [])).
      { cbn [sim penv pstk pfacts pver pmem pglo pallocs map app den_log plook pden].
        repeat split; auto. }
      pose proof (prun_sound (cloc sa) (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo
                    ws (cstk sa) _ _ sp _ S0 Es Hq) as Hsim.
      cbn [sim] in Hsim. destruct Hsim as (_ & _ & _ & _ & _ & _ & Elog).
      assert (Hin' : In (k, pden (cloc sa) (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo t) log).
      { rewrite Elog. unfold den_log.
        exact (in_map (fun e : nat * ptm =>
                         (fst e, pden (cloc sa) (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo (snd e)))
                      (pallocs sp) (k, t) Hin). }
      rewrite Forall_forall in HA.
      destruct (HA _ Hin') as (q & y & Hq' & Ha & Hy & E & Hbf). cbn [fst snd] in Hy, E.
      exists q, y, (pden (cloc sa) (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo t).
      split; [exact Hq' |]. split; [exact Ha |]. split; [exact Hy |].
      split; [rewrite Hb; exact E | exact Hbf].
Qed.

(* ── the tag rule ──

   At the access, the 32-bit word 12 bytes past the address, in the memory
   the access itself finds, is the kind `C`. *)
Theorem tag_adequate : forall alloc C w rest a p tree,
  tag_ok alloc C w rest = true ->
  incb (poss tree) = true ->
  same_reading alloc a p tree w rest ->
  exists ws f,
    pdec alloc (S (length w + length rest)) w rest [] = Some (ws, f)
    /\ forall uo bo O fuel s tr o,
         run uo bo O fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (needs f <= length (cstk x))%nat ->
         exists adr,
           addr_at f (cstk x) adr
           /\ u32 (mload (cmem x) 40 (u32 adr + 12)) = u32 C.
Proof.
  intros alloc C w rest a p tree Hok Hinc Hsame.
  destruct (tag_sound alloc C w rest Hok) as (ws & f & Ed & Hall).
  destruct (adequate_same_machine alloc a p tree w rest Hinc Hsame) as (ws' & f' & Ed' & Hrun).
  rewrite Ed in Ed'. injection Ed' as <- <-.
  exists ws, f. split; [exact Ed |].
  intros uo bo O fuel s tr o Hr x Hx Hn.
  destruct (Hrun uo bo O fuel s tr o Hr x Hx)
    as (sa & H & loc & stk & v & mv & gv & log & below & Hq & _ & Hs & Hm & _ & _).
  destruct (Hall (cloc sa) (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo (cstk sa) loc stk v mv gv log Hq)
    as (adr & Hshape & Ht).
  exists adr. split.
  - apply (addr_at_app f (cstk x) below adr Hn). rewrite <- Hs. exact Hshape.
  - rewrite <- Hm. exact Ht.
Qed.

(* ── the static-address rule ──

   At the access, the bytes touched lie below `H0`: the address is a
   constant the window computes. *)
Theorem static_adequate : forall alloc H0 w rest a p tree,
  static_ok alloc H0 w rest = true ->
  incb (poss tree) = true ->
  same_reading alloc a p tree w rest ->
  exists ws f off wd,
    pdec alloc (S (length w + length rest)) w rest [] = Some (ws, f)
    /\ acc_of f = Some (off, wd)
    /\ forall uo bo O fuel s tr o,
         run uo bo O fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (needs f <= length (cstk x))%nat ->
         exists adr,
           addr_at f (cstk x) adr
           /\ 0 <= u32 adr + off
           /\ u32 adr + off + wd <= H0.
Proof.
  intros alloc H0 w rest a p tree Hok Hinc Hsame.
  destruct (static_sound alloc H0 w rest Hok) as (ws & f & off & wd & Ed & Eacc & Hall).
  destruct (adequate_same_machine alloc a p tree w rest Hinc Hsame) as (ws' & f' & Ed' & Hrun).
  rewrite Ed in Ed'. injection Ed' as <- <-.
  exists ws, f, off, wd. split; [exact Ed |]. split; [exact Eacc |].
  intros uo bo O fuel s tr o Hr x Hx Hn.
  destruct (Hrun uo bo O fuel s tr o Hr x Hx)
    as (sa & H & loc & stk & v & mv & gv & log & below & Hq & _ & Hs & _ & _ & _).
  destruct (Hall (cloc sa) (hG H) (hmem H) (hret H) (hhav H) (hjv H) uo bo (cstk sa) loc stk v mv gv log Hq)
    as (adr & Hshape & Hlo & Hhi).
  exists adr. split.
  - apply (addr_at_app f (cstk x) below adr Hn). rewrite <- Hs. exact Hshape.
  - split; assumption.
Qed.

(* ── from a function's body ──

   The three rules are asked with a function's body and two bytes of it: the
   window's first instruction `a` and the access `p`. Each cuts the same
   window: the bytes from `a` through the instruction at `p`, and what
   follows. `same_at` is `same_reading` of that window: the computation
   asked beside the rule's own. *)
Definition used_at (body : list Z) (p : nat) : nat :=
  match step1x (skipn p body) with
  | Some r => (length (skipn p body) - length r)%nat
  | None => O
  end.

Definition same_at (alloc : Z) (a p : nat) (tree : list node) (body : list Z) : Prop :=
  same_reading alloc a p tree (sub body a (p + used_at body p - a)) (skipn (p + used_at body p) body).

(* `fresh_w` of the window the rule cuts. *)
Definition fresh_at (alloc : Z) (body : list Z) (c : hcert) : bool :=
  let '(b, a, p) := c in
  fresh_w alloc b (sub body a (p + used_at body p - a)) (skipn (p + used_at body p) body).

Theorem hcert_adequate : forall alloc body b a p tree,
  hcert_ok alloc body (b, a, p) = true ->
  fresh_at alloc body (b, a, p) = true ->
  incb (poss tree) = true ->
  same_at alloc a p tree body ->
  exists f off wd,
    acc_of f = Some (off, wd)
    /\ 0 <= off /\ 0 < wd /\ off + wd <= 12
    /\ forall uo bo O fuel s tr o,
         run uo bo O fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (needs f <= length (cstk x))%nat ->
         exists adr,
           addr_at f (cstk x) adr
           /\ based_run O alloc tree b tr x adr.
Proof.
  intros alloc body b a p tree Hok Hfr Hinc Hsame.
  unfold hcert_ok in Hok. unfold fresh_at, used_at in Hfr. unfold same_at, used_at in Hsame.
  apply andb_prop in Hok. destruct Hok as [_ Hok].
  destruct (step1x (skipn p body)) as [r|]; [| discriminate Hok].
  apply andb_prop in Hok. destruct Hok as [_ Hok].
  destruct (header_adequate alloc b _ _ a p tree Hok Hfr Hinc Hsame)
    as (ws & f & off & wd & _ & Eacc & H0 & H1 & H2 & Hall).
  exists f, off, wd. repeat (split; [assumption |]). exact Hall.
Qed.

Theorem tcert_adequate : forall alloc body a p C tree,
  tcert_ok alloc body (a, p, C) = true ->
  incb (poss tree) = true ->
  same_at alloc a p tree body ->
  exists f,
    forall uo bo O fuel s tr o,
      run uo bo O fuel tree s = (tr, o) ->
      forall x, In (p, x) tr ->
      (needs f <= length (cstk x))%nat ->
      exists adr,
        addr_at f (cstk x) adr
        /\ u32 (mload (cmem x) 40 (u32 adr + 12)) = u32 C.
Proof.
  intros alloc body a p C tree Hok Hinc Hsame. unfold tcert_ok in Hok. unfold same_at, used_at in Hsame.
  apply andb_prop in Hok. destruct Hok as [_ Hok].
  destruct (step1x (skipn p body)) as [r|]; [| discriminate Hok].
  apply andb_prop in Hok. destruct Hok as [_ Hok].
  destruct (tag_adequate alloc C _ _ a p tree Hok Hinc Hsame) as (ws & f & _ & Hall).
  exists f. exact Hall.
Qed.

Theorem scert_adequate : forall alloc H0 body a p tree,
  scert_ok alloc H0 body (a, p) = true ->
  incb (poss tree) = true ->
  same_at alloc a p tree body ->
  exists f off wd,
    acc_of f = Some (off, wd)
    /\ forall uo bo O fuel s tr o,
         run uo bo O fuel tree s = (tr, o) ->
         forall x, In (p, x) tr ->
         (needs f <= length (cstk x))%nat ->
         exists adr,
           addr_at f (cstk x) adr
           /\ 0 <= u32 adr + off
           /\ u32 adr + off + wd <= H0.
Proof.
  intros alloc H0 body a p tree Hok Hinc Hsame. unfold scert_ok in Hok. unfold same_at, used_at in Hsame.
  apply andb_prop in Hok. destruct Hok as [_ Hok].
  destruct (step1x (skipn p body)) as [r|]; [| discriminate Hok].
  apply andb_prop in Hok. destruct Hok as [_ Hok].
  destruct (static_adequate alloc H0 _ _ a p tree Hok Hinc Hsame) as (ws & f & off & wd & _ & Eacc & Hall).
  exists f, off, wd. split; [exact Eacc | exact Hall].
Qed.

(* `same_at`, by GuardPathAdequate.v's tactic. *)
Ltac same_at_auto := unfold same_at; same_auto.

Print Assumptions header_adequate.
Print Assumptions tag_adequate.
Print Assumptions static_adequate.
Print Assumptions hcert_adequate.
Print Assumptions tcert_adequate.
Print Assumptions scert_adequate.

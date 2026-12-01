(* Almide trust spine — the data section of a module, read, and the memory
   its segments leave.

     data_section   the data section's entries, each an active segment of
                    memory 0 at a constant offset (`0x00 ; i32.const z ; end`
                    and its bytes). Any other entry (a passive segment, a
                    memory index, an offset that is not a constant): the
                    section is not read.
     module_segs    that, of a module's bytes.
     lay            the memory the segments leave, laid in order on a memory:
                    a later segment's byte over an earlier one's.

   These stood in GuardPartHeapStart.v. They are a file of their own so that
   the theorem of the heap a module starts with (GuardPartHeapStart.v's
   `module_heap_start`) and the comparison of the module's own execution with
   engines (GuardPartModDiff.v's `ships_as`: the start a test is given IS the
   shipped module's) read a module's data with ONE definition.

   NOT SAID: that an engine's instantiation leaves this memory. *)

From Stdlib Require Import ZArith List Bool.
From AlmideTrust Require Import GuardWindow GuardModule.
Import ListNotations.
Open Scope Z_scope.

(* The entries: `0x00`, `i32.const z`, `end`, a length and that many bytes.
   Each as the offset (a 32-bit number) and the bytes. *)
Fixpoint data_entries (n : nat) (bs : list Z) : option (list (Z * list Z)) :=
  match n with
  | O => match bs with [] => Some [] | _ :: _ => None end
  | S k =>
      match bs with
      | 0 :: 65 :: r =>
          match sleb 5 r with
          | Some (z, 11 :: r1) =>
              match uleb 5 r1 with
              | Some (len, r2) =>
                  match sized len r2 with
                  | Some m =>
                      match take m r2 with
                      | Some (content, r3) =>
                          match data_entries k r3 with
                          | Some l => Some ((z mod M32, content) :: l)
                          | None => None
                          end
                      | None => None
                      end
                  | None => None
                  end
              | None => None
              end
          | _ => None
          end
      | _ => None
      end
  end.

Definition data_section (bs : list Z) : option (list (Z * list Z)) :=
  match bs with
  | [] => Some []
  | _ =>
      match uleb 5 bs with
      | Some (n, r) => match sized n r with Some k => data_entries k r | None => None end
      | None => None
      end
  end.

Definition module_segs (wasm : list Z) : option (list (Z * list Z)) :=
  match module_sections wasm with
  | Some ss => data_section (section_of 11 ss)
  | None => None
  end.

(* The memory the segments leave, laid in order on `m`: a later segment's
   byte over an earlier one's. *)
Fixpoint lay (m : Z -> Z) (segs : list (Z * list Z)) : Z -> Z :=
  match segs with
  | [] => m
  | s :: r =>
      lay (fun x => if (fst s <=? x) && (x <? fst s + Z.of_nat (length (snd s)))
                    then nth (Z.to_nat (x - fst s)) (snd s) 0 else m x) r
  end.

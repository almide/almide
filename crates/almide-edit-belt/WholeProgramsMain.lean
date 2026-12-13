import AlmideEditBelt.CoreGen

def main (args : List String) : IO UInt32 := do
  match args.map String.toNat? with
  | [some first, some count] =>
    for i in List.range count do
      IO.println (AlmideCore.row (first + i))
    return 0
  | _ =>
    IO.eprintln "usage: wholeprograms <first-seed> <count>"
    return 2

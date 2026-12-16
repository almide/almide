import AlmideEditBelt.CoreShrink

def main (args : List String) : IO UInt32 := do
  match args with
  | "smaller" :: rest =>
    match rest.mapM String.toNat? with
    | some (seed :: path) =>
      for line in AlmideCore.candidates seed path do IO.println line
      return 0
    | _ => IO.eprintln "usage: wholeprograms smaller <seed> <choice>..."; return 2
  | _ =>
    match args.map String.toNat? with
    | [some first, some count] =>
      for i in List.range count do IO.println (AlmideCore.row (first + i))
      return 0
    | _ => IO.eprintln "usage: wholeprograms <first-seed> <count>"; return 2

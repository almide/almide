import AlmideEditBelt.Operators

namespace AlmideOperators

def surfaceTypes : List (String × Ty) :=
  [("Int", .int .canonical), ("Int8", .int .i8), ("Int16", .int .i16), ("Int32", .int .i32), ("Int64", .int .i64),
   ("UInt8", .int .u8), ("UInt16", .int .u16), ("UInt32", .int .u32), ("UInt64", .int .u64),
   ("Float", .float .canonical), ("Float32", .float .f32), ("Float64", .float .f64),
   ("Bool", .bool), ("String", .str), ("Bytes", .bytes),
   ("List[Int]", .list (.int .canonical)), ("List[String]", .list .str),
   ("Int?", .other "Int?"), ("(Int, Int)", .other "(Int, Int)"), ("Map[String, Int]", .other "Map[String, Int]"),
   ("Rec", .other "Rec"), ("Col", .other "Col")]

def surfaceOps : List (String × Op) :=
  [("+", .add), ("-", .sub), ("*", .mul), ("/", .div), ("%", .mod), ("^", .pow),
   ("<", .lt), (">", .gt), ("<=", .le), (">=", .ge), ("..<", .range), ("...", .rangeInclusive)]

def resultName (τ : Ty) : String :=
  match surfaceTypes.find? (fun (_, t) => t = τ) with
  | some (n, _) => n
  | none => match τ with
    | .list σ => match surfaceTypes.find? (fun (_, t) => t = σ) with
      | some (n, _) => s!"List[{n}]"
      | none => "?"
    | _ => "?"

def tableRows : List String :=
  surfaceOps.flatMap fun (o, op) =>
    surfaceTypes.flatMap fun (l, a) =>
      surfaceTypes.map fun (r, b) =>
        let verdict := match opResult op a b with | some c => resultName c | none => "-"
        s!"{l}\t{o}\t{r}\t{verdict}"

end AlmideOperators

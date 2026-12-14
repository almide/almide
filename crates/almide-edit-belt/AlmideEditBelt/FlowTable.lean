import AlmideEditBelt.Flow

namespace AlmideFlow

open AlmideOperators (IntWidth)

def surfaceTypes : List (String × Ty) :=
  [("Int", .int .canonical), ("Int8", .int .i8), ("Int16", .int .i16), ("Int32", .int .i32), ("Int64", .int .i64),
   ("UInt8", .int .u8), ("UInt16", .int .u16), ("UInt32", .int .u32), ("UInt64", .int .u64), ("Age", .int .canonical),
   ("Float", .float .canonical), ("Float32", .float .f32), ("Float64", .float .f64),
   ("Bool", .bool), ("String", .str), ("Bytes", .bytes),
   ("List[Int]", .list (.int .canonical)), ("List[Int8]", .list (.int .i8)), ("List[String]", .list .str),
   ("Option[Int]", .opt (.int .canonical)), ("Option[Int8]", .opt (.int .i8)),
   ("Result[Int, String]", .res (.int .canonical) .str), ("Result[Int8, String]", .res (.int .i8) .str),
   ("(Int, Int)", .pair (.int .canonical) (.int .canonical)), ("(Int, Int8)", .pair (.int .canonical) (.int .i8)),
   ("Map[String, Int]", .map (.int .canonical)), ("Map[String, Float]", .map (.float .canonical)),
   ("Rec", .box "Rec" (.int .canonical)), ("Rec2", .box "Rec2" (.int .canonical)), ("Col", .named "Col"),
   ("Box[Int]", .box "Box" (.int .canonical)), ("Box[Int8]", .box "Box" (.int .i8)),
   ("{ n: Int }", .anon "n" (.int .canonical)), ("{ n: Int8 }", .anon "n" (.int .i8)), ("{ v: Int }", .anon "v" (.int .canonical)),
   ("List[Rec]", .list (.box "Rec" (.int .canonical))), ("List[{ n: Int }]", .list (.anon "n" (.int .canonical)))]

def fieldOf : Decls := fun name => if name = "Box" then "v" else "n"

def recordFits (field : String) (n : Int) (dst : Ty) : Bool := fits fieldOf (fun _ => .bool) (.record field (.literal n)) dst

def edges : List Int :=
  [0, 1, 300] ++ [IntWidth.i8, .i16, .i32, .i64, .u8, .u16, .u32, .u64].flatMap fun w =>
    [lowest w - 1, lowest w, highest w, highest w + 1].filter fun n => n ≠ 0

def row (kind source : String) (accept : Bool) (target : String) : String :=
  s!"{kind}\t{source}\t{target}\t{if accept then "accept" else "refuse"}"

def tableRows : List String :=
  (surfaceTypes.flatMap fun (b, dst) => surfaceTypes.map fun (a, src) => row "value" a (flows src dst) b) ++
  (surfaceTypes.flatMap fun (b, dst) => edges.eraseDups.map fun n => row "literal" (toString n) (literalFits n dst) b) ++
  (surfaceTypes.flatMap fun (b, dst) => [("n", 1), ("v", 1), ("n", 300), ("v", 300)].map fun (f, n) =>
    row "literal" ("{ " ++ f ++ ": " ++ toString n ++ " }") (recordFits f n dst) b)

end AlmideFlow

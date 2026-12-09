# jsonschema

JSON Schema (draft 2020-12) validation of a `Value`. import jsonschema.

`jsonschema.errors` returns every place an instance does not meet a schema,
each with a JSON Pointer into the instance and a sentence that says what is
wrong, so that whoever sent the instance can fix every problem at once.
`jsonschema.check` says whether a schema is one this module can use. Pure
Almide, the same on every target.

### `jsonschema.errors(schema: Value, instance: Value) -> Result[List[SchemaError], String]`

```almd run
import json
import jsonschema

fn main() -> Unit = {
  let schema = json.parse("{\"type\": \"object\", \"properties\": {\"path\": {\"type\": \"string\"}, \"limit\": {\"type\": \"integer\", \"minimum\": 1}}, \"required\": [\"path\"], \"additionalProperties\": false}") ?? value.null()
  let args = json.parse("{\"limit\": 0, \"force\": true}") ?? value.null()
  match jsonschema.errors(schema, args) {
    ok(errs) => for e in errs {
      println("arguments${e.path}: ${e.message}")
    },
    err(e) => println(e),
  }
}
```
```output
arguments: "path" is a required property
arguments/limit: 0 is less than the minimum of 1
arguments: Additional properties are not allowed ('force' was unexpected)
```

`[]` means the instance meets the schema. The errors come in the order the
schema's keywords and the instance's members are written. `err` is for a
schema `check` refuses.

### `jsonschema.check(schema: Value) -> Result[Unit, String]`

`ok(())` for a schema this module can use. The `err` names the first keyword
that is not: a `type` that names no JSON type, a `pattern` that is not a
regular expression, a count that is not a non-negative integer, a `$ref` that
names nothing in the document.

## What is covered

- Every keyword of the validation vocabulary: `type`, `enum`, `const`, the
  number bounds and `multipleOf`, `minLength` / `maxLength` (in code points)
  and `pattern` (searched, not anchored), the item and property counts,
  `uniqueItems`, `required`, `dependentRequired`.
- The applicators: `allOf`, `anyOf`, `oneOf`, `not`, `if` / `then` / `else`,
  `properties`, `patternProperties`, `additionalProperties`, `propertyNames`,
  `dependentSchemas`, `prefixItems`, `items`, `contains` with `minContains`
  and `maxContains`, and `unevaluatedProperties` / `unevaluatedItems`, which
  see what the others evaluated.
- Boolean schemas.
- References inside the document: `$ref` to `#`, to a JSON Pointer, to an
  `$anchor`, and to a resource an `$id` in the document names. `$dynamicRef`
  is read as `$ref`.

Numbers compare by value (`1` is `1.0`), and an integer is any number with
no fraction. `format` is an annotation, as 2020-12 makes it by default, and is
not checked. A reference to anything outside the document is refused by
`check`: nothing is fetched. A schema that refers to itself without reading
deeper into the instance stops with an `err` after 1000 nested schemas.

<!-- BEGIN GENERATED SIGNATURE INDEX (make stdlib-docs) — do not edit by hand -->

## Signature index (2 functions)

```
// ok when `schema` is a JSON Schema this module can use; err names the first thing that is not.
// @since unreleased
jsonschema.check(schema: Value) -> Result[Unit, String]

// Every way `instance` does not meet `schema`, in document order; [] when it meets it. err when the schema is not one `check` accepts.
// @since unreleased
jsonschema.errors(schema: Value, instance: Value) -> Result[List[SchemaError], String]
```

## Type index (1 types)

```
// One way an instance does not meet a schema: where (a JSON Pointer into the instance, "" for all of it), and what.
// @since unreleased
type jsonschema.SchemaError = { path: String, message: String }
```

<!-- END GENERATED SIGNATURE INDEX -->

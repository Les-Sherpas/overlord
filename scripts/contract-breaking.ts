/** `bun scripts/contract-breaking.ts <base-root> <head-root>` checks each `contract/<name>/v1` schema.
 * Breaking changes (removed properties or variants, narrower types or bounds, etc.) require `contract/<name>/v2/`. */
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import process from "node:process";

type Json = Record<string, unknown>;
type Schema = Json | boolean;

const isObject = (value: unknown): value is Json =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const LOWER_BOUNDS: readonly string[] = ["minimum", "minLength", "minItems", "exclusiveMinimum"];
const UPPER_BOUNDS: readonly string[] = ["maximum", "maxLength", "maxItems", "exclusiveMaximum"];
const ANNOTATIONS: Readonly<Record<string, true>> = {
  ["$comment"]: true,
  default: true,
  deprecated: true,
  description: true,
  examples: true,
  readOnly: true,
  title: true,
  writeOnly: true,
};
const CONTRACT_DIALECT = "https://json-schema.org/draft/2020-12/schema";

/** The schema `$ref` names in `root`, as `#/$defs/<name>`; anything else is left as it is. */
function resolve(root: Schema, schema: unknown): unknown {
  if (!isObject(schema) || typeof schema["$ref"] !== "string") {
    return schema;
  }
  const ref = schema["$ref"];
  const name = ref.startsWith("#/$defs/") ? ref.slice("#/$defs/".length) : null;
  const defs = isObject(root) ? root["$defs"] : undefined;
  return name !== null && isObject(defs) && name in defs ? defs[name] : schema;
}

function isString(value: unknown): value is string {
  return typeof value === "string";
}

function typesOf(schema: Json): readonly string[] | null {
  const type = schema["type"];
  if (typeof type === "string") {
    return [type];
  }
  return Array.isArray(type) ? type.filter(isString) : null;
}

const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b);

class Walk {
  readonly #base: Schema;
  readonly #head: Schema;
  readonly #active = new WeakMap<Json, WeakSet<Json>>();

  constructor(base: Schema, head: Schema) {
    this.#base = base;
    this.#head = head;
  }

  /** What `head` no longer accepts or promises of `base`, as one line per change, each starting with its JSON pointer. */
  compare(base: unknown, head: unknown, at: string): string[] {
    const b = resolve(this.#base, base);
    const h = resolve(this.#head, head);
    if (!isObject(b)) {
      if (b !== true) {
        return [];
      }
      // Draft 2020-12 applies sibling assertions even when the referenced target accepts anything.
      const siblingRestriction =
        h === true &&
        isObject(head) &&
        Object.keys(head).some(
          (key) =>
            key !== "$ref" &&
            key !== "$defs" &&
            !Object.hasOwn(ANNOTATIONS, key) &&
            !(head === this.#head && key === "$schema" && head[key] === CONTRACT_DIALECT),
        );
      const restricts =
        siblingRestriction ||
        h === false ||
        (isObject(h) &&
          Object.keys(h).some(
            (key) =>
              !(
                h === head &&
                (key === "$defs" ||
                  Object.hasOwn(ANNOTATIONS, key) ||
                  (h === this.#head && key === "$schema" && h[key] === CONTRACT_DIALECT))
              ),
          ));
      return restricts ? [`${at}: a schema that accepted anything now does not`] : [];
    }
    if (!isObject(h)) {
      return h === false ? [`${at}: the schema now accepts nothing`] : [];
    }
    // Only resolving a reference can revisit an object in a parsed schema. A pair
    // on the current stack closes that cycle, not a later attempt to match a variant.
    if (b === base && h === head) {
      return this.#compareObjects(b, h, at);
    }
    const heads = this.#active.get(b) ?? new WeakSet<Json>();
    if (heads.has(h)) {
      return [];
    }
    heads.add(h);
    this.#active.set(b, heads);
    try {
      return this.#compareObjects(b, h, at);
    } finally {
      heads.delete(h);
    }
  }

  #compareObjects(b: Json, h: Json, at: string): string[] {
    return [
      ...this.#kinds(b, h, at),
      ...this.#values(b, h, at),
      ...this.#variants(b, h, at),
      ...this.#object(b, h, at),
      ...this.#items(b, h, at),
      ...this.#bounds(b, h, at),
    ];
  }

  #kinds(b: Json, h: Json, at: string): string[] {
    const before = this.#acceptedTypes(b, this.#base);
    const after = this.#acceptedTypes(h, this.#head);
    if (before === null) {
      return after === null ? [] : [`${at}: now restricted to type ${after.join("|")}`];
    }
    if (after === null) {
      return [];
    }
    const lost = before.filter(
      (t) => !(after.includes(t) || (t === "integer" && after.includes("number"))),
    );
    return lost.length > 0 ? [`${at}: type ${before.join("|")} changed to ${after.join("|")}`] : [];
  }

  /** The types `schema` accepts: its own `type`, else the union of its variants' types; null when it does not say. */
  #acceptedTypes(schema: Json, root: Schema): readonly string[] | null {
    const own = typesOf(schema);
    if (own !== null) {
      return own;
    }
    const variants = schema["oneOf"] ?? schema["anyOf"];
    if (!Array.isArray(variants) || variants.length === 0) {
      return null;
    }
    const union: string[] = [];
    for (const variant of variants) {
      const resolved = resolve(root, variant);
      const types = isObject(resolved) ? this.#acceptedTypes(resolved, root) : null;
      if (types === null) {
        return null;
      }
      union.push(...types);
    }
    return union;
  }

  #values(b: Json, h: Json, at: string): string[] {
    const found: string[] = [];
    if (Array.isArray(b["enum"])) {
      const kept = Array.isArray(h["enum"]) ? h["enum"] : null;
      const gone =
        kept === null ? [] : b["enum"].filter((value) => !kept.some((k) => same(k, value)));
      for (const value of gone) {
        found.push(`${at}: enum value ${JSON.stringify(value)} was removed`);
      }
    } else if (Array.isArray(h["enum"])) {
      found.push(`${at}: now restricted to an enum`);
    }
    if ("const" in b && "const" in h && !same(b["const"], h["const"])) {
      found.push(
        `${at}: const ${JSON.stringify(b["const"])} changed to ${JSON.stringify(h["const"])}`,
      );
    } else if (!("const" in b) && "const" in h) {
      found.push(`${at}: now restricted to a const`);
    }
    if ("pattern" in h && !same(b["pattern"], h["pattern"])) {
      found.push(`${at}: the pattern changed, which cannot be shown to widen`);
    }
    return found;
  }

  #variants(b: Json, h: Json, at: string): string[] {
    const found: string[] = [];
    for (const key of ["oneOf", "anyOf"] as const) {
      const before = b[key];
      const after = h[key];
      if (!Array.isArray(before)) {
        continue;
      }
      if (!Array.isArray(after)) {
        found.push(`${at}: ${key} was removed`);
        continue;
      }
      before.forEach((variant, index) => {
        const candidates = after.map((candidate, n) =>
          this.compare(variant, candidate, `${at}/${key}/${n}`),
        );
        if (!candidates.some((issues) => issues.length === 0)) {
          const nearest = candidates.toSorted((x, y) => x.length - y.length)[0] ?? [];
          found.push(
            `${at}/${key}/${index}: variant removed or changed${nearest.length > 0 ? ` (nearest: ${nearest[0]})` : ""}`,
          );
        }
      });
    }
    return found;
  }

  #object(b: Json, h: Json, at: string): string[] {
    const found: string[] = [];
    const before = isObject(b["properties"]) ? b["properties"] : {};
    const after = isObject(h["properties"]) ? h["properties"] : {};
    for (const [name, schema] of Object.entries(before)) {
      if (name in after) {
        found.push(...this.compare(schema, after[name], `${at}/properties/${name}`));
      } else {
        found.push(`${at}/properties/${name}: property was removed`);
      }
    }
    const required = (schema: Json): string[] =>
      Array.isArray(schema["required"]) ? schema["required"].filter(isString) : [];
    const was = new Set(required(b));
    for (const name of required(h)) {
      if (!was.has(name)) {
        found.push(`${at}/required: \`${name}\` became required`);
      }
    }
    if (b["additionalProperties"] !== false && h["additionalProperties"] === false) {
      found.push(`${at}/additionalProperties: unknown properties are now refused`);
    }
    return found;
  }

  #items(b: Json, h: Json, at: string): string[] {
    return "items" in b && "items" in h ? this.compare(b["items"], h["items"], `${at}/items`) : [];
  }

  #bounds(b: Json, h: Json, at: string): string[] {
    const found: string[] = [];
    for (const key of LOWER_BOUNDS) {
      const was = b[key];
      const now = h[key];
      if (typeof now === "number" && (typeof was !== "number" || now > was)) {
        found.push(`${at}/${key}: bound narrowed to ${now}`);
      }
    }
    for (const key of UPPER_BOUNDS) {
      const was = b[key];
      const now = h[key];
      if (typeof now === "number" && (typeof was !== "number" || now < was)) {
        found.push(`${at}/${key}: bound narrowed to ${now}`);
      }
    }
    return found;
  }
}

/** The breaking changes from schema `base` to schema `head`, each a line naming where. Empty: the change is additive. */
export function breakingChanges(base: Schema, head: Schema): string[] {
  return new Walk(base, head).compare(base, head, "");
}

/** The versioned contracts under `contract/`, and what a breaking change to their v1 means. */
const CONTRACTS: readonly { readonly name: string; readonly major2: string }[] = [
  { major2: "contract major 2 and an Overlord major release", name: "plugin" },
  { major2: "overlord-node/2, a new protocol major", name: "node" },
  { major2: "task-link notice version 2", name: "task-link" },
];

function readSchema(file: string): Schema {
  const schema: unknown = JSON.parse(readFileSync(file, "utf8"));
  if (typeof schema === "boolean" || isObject(schema)) {
    return schema;
  }
  throw new TypeError(`${file}: expected a JSON Schema object or boolean`);
}

/** Every schema file of `contract/<name>/v1` in the base, compared with the head's; a file the head dropped is itself breaking. */
export function breakingInRoots(baseRoot: string, headRoot: string, name: string): string[] {
  const schemas = `contract/${name}/v1`;
  const baseDir = join(baseRoot, schemas);
  if (!existsSync(baseDir)) {
    return [];
  }
  const found: string[] = [];
  for (const file of readdirSync(baseDir)
    .filter((f) => f.endsWith(".schema.json"))
    .toSorted()) {
    const headFile = join(headRoot, schemas, file);
    if (!existsSync(headFile)) {
      found.push(`${schemas}/${file}: the schema was removed`);
      continue;
    }
    const base = readSchema(join(baseDir, file));
    const head = readSchema(headFile);
    found.push(...breakingChanges(base, head).map((line) => `${schemas}/${file}${line}`));
  }
  return found;
}

/** The check of every contract: its exit code and what to print. A breaking change to `contract/<name>/v1` passes only
 * with `contract/<name>/v2/` in the head. */
export function check(baseRoot: string, headRoot: string): { code: number; lines: string[] } {
  let code = 0;
  const lines: string[] = [];
  for (const { name, major2 } of CONTRACTS) {
    const breaking = breakingInRoots(baseRoot, headRoot, name);
    if (breaking.length === 0) {
      lines.push(`${name} contract v1: no breaking change`);
    } else if (existsSync(join(headRoot, `contract/${name}/v2`))) {
      lines.push(
        `${name} contract v1 changed incompatibly, and contract/${name}/v2/ is added:`,
        ...breaking,
      );
    } else {
      code = 1;
      lines.push(
        `${name} contract v1 changed incompatibly: that is ${major2}.`,
        `Revert it (add a minor-compatible change instead), or add contract/${name}/v2/ with the new schemas:`,
        ...breaking,
      );
    }
  }
  return { code, lines };
}

if (import.meta.main) {
  const [base, head] = process.argv.slice(2);
  if (base === undefined || head === undefined) {
    process.stderr.write("usage: bun scripts/contract-breaking.ts <base-root> <head-root>\n");
    process.exit(2);
  }
  const { code, lines } = check(base, head);
  process.stdout.write(`${lines.join("\n")}\n`);
  process.exit(code);
}

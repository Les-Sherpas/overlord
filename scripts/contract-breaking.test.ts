import { afterEach, describe, expect, it } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { breakingChanges, check } from "./contract-breaking.ts";

const object = (properties: Record<string, unknown>, required: string[] = []) => ({
  additionalProperties: false,
  properties,
  required,
  type: "object",
});

describe("breakingChanges", () => {
  const base = object({ a: { type: "string" }, n: { maximum: 10, minimum: 1, type: "integer" } }, [
    "a",
  ]);

  it("adding an optional property, widening a bound or a type is additive", () => {
    const head = object(
      {
        a: { type: "string" },
        b: { type: "string" },
        n: { maximum: 20, minimum: 0, type: "number" },
      },
      ["a"],
    );
    expect(breakingChanges(base, head)).toEqual([]);
  });

  it("a removed property, a new required one and a changed type are named by their pointer", () => {
    const head = object({ a: { type: "integer" }, b: { type: "string" } }, ["a", "b"]);
    const found = breakingChanges(base, head);
    expect(found.some((l) => l.startsWith("/properties/n: property was removed"))).toBe(true);
    expect(found.some((l) => l.includes("`b` became required"))).toBe(true);
    expect(found.some((l) => l.startsWith("/properties/a: type string changed to integer"))).toBe(
      true,
    );
  });

  it("a narrowed bound, a removed enum value and a changed const are breaking", () => {
    const before = object({
      e: { enum: ["x", "y"], type: "string" },
      k: { const: "ready", type: "string" },
      n: { maximum: 10, type: "integer" },
    });
    const after = object({
      e: { enum: ["x"], type: "string" },
      k: { const: "go", type: "string" },
      n: { maximum: 5, type: "integer" },
    });
    const found = breakingChanges(before, after);
    expect(found).toHaveLength(3);
    expect(found.join("\n")).toContain('enum value "y" was removed');
    expect(found.join("\n")).toContain("const");
    expect(found.join("\n")).toContain("bound narrowed to 5");
  });
});

describe("compound schemas", () => {
  it("a oneOf variant may be added but not removed", () => {
    const a = object({ kind: { const: "a", type: "string" } }, ["kind"]);
    const b = object({ kind: { const: "b", type: "string" } }, ["kind"]);
    expect(breakingChanges({ oneOf: [a] }, { oneOf: [a, b] })).toEqual([]);
    const removed = breakingChanges({ oneOf: [a, b] }, { oneOf: [a] });
    expect(removed).toHaveLength(1);
    expect(removed[0]).toContain("/oneOf/1: variant removed or changed");
  });

  it("a string that became a oneOf of objects changes its type, a oneOf of strings keeps it", () => {
    const strings = {
      oneOf: [
        { const: "a", type: "string" },
        { const: "b", type: "string" },
      ],
    };
    expect(breakingChanges({ type: "string" }, strings)).toEqual([]);
    const objects = { oneOf: [object({ kind: { type: "string" } })] };
    expect(breakingChanges({ type: "string" }, objects)).toEqual([
      ": type string changed to object",
    ]);
  });

  it("a change behind a $ref is followed, and a recursive one terminates", () => {
    const root = (value: unknown) => ({
      $defs: { node: { properties: { next: { $ref: "#/$defs/node" }, v: value }, type: "object" } },
      $ref: "#/$defs/node",
    });
    expect(breakingChanges(root({ type: "string" }), root({ type: "string" }))).toEqual([]);
    const found = breakingChanges(root({ type: "string" }), root({ type: "number" }));
    expect(found.length).toBeGreaterThan(0);
  });
});

describe("referenced variants", () => {
  it("compares a referenced variant against each inline alternative", () => {
    const before = {
      ["$defs"]: { labels: { enum: ["alpha", "beta"] } },
      anyOf: [{ ["$ref"]: "#/$defs/labels" }],
    };
    const other = { enum: ["gamma"] };
    const breaking = { anyOf: [other, { enum: ["alpha"] }] };
    expect(breakingChanges(before, breaking)).toEqual([
      '/anyOf/0: variant removed or changed (nearest: /anyOf/1: enum value "beta" was removed)',
    ]);

    const compatible = { anyOf: [other, { enum: ["alpha", "beta", "delta"] }] };
    expect(breakingChanges(before, compatible)).toEqual([]);
  });

  it("rechecks a shared reference after an unsuccessful variant comparison", () => {
    function root(kinds: string[], labels: string[]) {
      return {
        ["$defs"]: { payload: { enum: labels } },
        anyOf: kinds.map((kind) =>
          object({ kind: { const: kind }, payload: { ["$ref"]: "#/$defs/payload" } }, [
            "kind",
            "payload",
          ]),
        ),
      };
    }
    const before = root(["wanted"], ["alpha", "beta"]);
    const narrowed = root(["other", "wanted"], ["alpha"]);
    expect(breakingChanges(before, narrowed)).toEqual([
      '/anyOf/0: variant removed or changed (nearest: /anyOf/1/properties/payload: enum value "beta" was removed)',
    ]);

    expect(breakingChanges(before, root(["other", "wanted"], ["alpha", "beta"]))).toEqual([]);
  });
});

const tempDirs: string[] = [];
afterEach(() => {
  for (const dir of tempDirs.splice(0)) {
    rmSync(dir, { force: true, recursive: true });
  }
});

function roots(base: unknown, head: unknown, v2: boolean, contract = "plugin") {
  const dir = mkdtempSync(join(tmpdir(), "contract-"));
  tempDirs.push(dir);
  for (const [name, schema] of [
    ["base", base],
    ["head", head],
  ] as const) {
    mkdirSync(join(dir, name, `contract/${contract}/v1`), { recursive: true });
    writeFileSync(join(dir, name, `contract/${contract}/v1/x.schema.json`), JSON.stringify(schema));
  }
  if (v2) {
    mkdirSync(join(dir, `head/contract/${contract}/v2`), { recursive: true });
  }
  return [join(dir, "base"), join(dir, "head")] as const;
}

describe("check", () => {
  it("an additive change passes, a breaking one fails unless contract/plugin/v2 is added", () => {
    const base = object({ a: { type: "string" } }, ["a"]);
    const additive = object({ a: { type: "string" }, b: { type: "string" } }, ["a"]);
    const breaking = object({});
    expect(check(...roots(base, additive, false)).code).toBe(0);
    const failed = check(...roots(base, breaking, false));
    expect(failed.code).toBe(1);
    expect(failed.lines.join("\n")).toContain(
      "contract/plugin/v1/x.schema.json/properties/a: property was removed",
    );
    expect(check(...roots(base, breaking, true)).code).toBe(0);
  });
});

describe("boolean schema files", () => {
  it("rejects narrowing a boolean root or changing an object root to false", () => {
    const restricted = { type: "string" };
    const rejected = check(...roots(restricted, false, false));
    expect(rejected.code).toBe(1);
    expect(rejected.lines).toContain(
      "contract/plugin/v1/x.schema.json: the schema now accepts nothing",
    );
    expect(check(...roots(restricted, false, true)).code).toBe(0);
    expect(check(...roots(true, restricted, false)).code).toBe(1);
  });

  it("allows widening from false and to true, and accepts unchanged boolean roots", () => {
    const restricted = { type: "string" };
    expect(check(...roots(false, restricted, false)).code).toBe(0);
    expect(check(...roots(restricted, true, false)).code).toBe(0);
    expect(check(...roots(true, {}, false)).code).toBe(0);
    expect(check(...roots(false, false, false)).code).toBe(0);
    expect(check(...roots(true, true, false)).code).toBe(0);
  });

  it("diagnoses a non-schema file root rather than treating it as compatible", () => {
    expect(() => check(...roots(true, [], true))).toThrow(
      "/head/contract/plugin/v1/x.schema.json: expected a JSON Schema object or boolean",
    );
  });
});

describe("annotations on boolean schema replacements", () => {
  it("accepts annotation-only roots in place of true under the contract dialect", () => {
    const annotations = {
      ["$comment"]: "For readers",
      default: "example",
      deprecated: true,
      description: "An arbitrary value",
      examples: ["example"],
      readOnly: true,
      title: "Any value",
      writeOnly: false,
    };
    expect(check(...roots(true, annotations, false)).code).toBe(0);
    expect(
      check(
        ...roots(
          true,
          { ["$schema"]: "https://json-schema.org/draft/2020-12/schema", ...annotations },
          false,
        ),
      ).code,
    ).toBe(0);
  });

  it("allows unused definitions when replacing true, but not a reference to a rejecting definition", () => {
    const definitions = { ["$defs"]: { Reserved: false } };
    expect(check(...roots(true, definitions, false)).code).toBe(0);
    const referenced = { ...definitions, ["$ref"]: "#/$defs/Reserved" };
    expect(check(...roots(true, referenced, false)).code).toBe(1);
  });

  it("still rejects assertions, unknown keywords, and unknown dialects added to true", () => {
    for (const keyword of [
      { minLength: 1 },
      { format: "email" },
      { customValidation: true },
      { ["$schema"]: "https://example.test/custom-dialect" },
      { ["$ref"]: "https://example.test/value.schema.json" },
    ]) {
      expect(check(...roots(true, { description: "A value", ...keyword }, false)).code).toBe(1);
    }
  });

  it.each([[true], [{}], [{ description: "A value" }]] as const)(
    "distinguishes a ref to %j from the assertions beside it",
    (value) => {
      const referenced = { ["$defs"]: { value }, ["$ref"]: "#/$defs/value" };
      expect(check(...roots(true, { ...referenced, description: "A value" }, false)).code).toBe(0);
      const rejected = check(...roots(true, { ...referenced, minLength: 1 }, false));
      expect(rejected.code).toBe(1);
      expect(rejected.lines).toContain(
        "contract/plugin/v1/x.schema.json: a schema that accepted anything now does not",
      );
    },
  );
});

describe("other contracts", () => {
  it("holds the node protocol's v1 the same way, naming its contract", () => {
    const base = object({ t: { type: "string" } }, ["t"]);
    const failed = check(...roots(base, object({}), false, "node"));
    expect(failed.code).toBe(1);
    expect(failed.lines.join("\n")).toContain("node contract v1 changed incompatibly");
    expect(failed.lines.join("\n")).toContain(
      "contract/node/v1/x.schema.json/properties/t: property was removed",
    );
    expect(failed.lines).toContain("plugin contract v1: no breaking change");
    expect(check(...roots(base, object({}), true, "node")).code).toBe(0);
  });

  it("a schema the head dropped is breaking, and a base with no contract has nothing to break", () => {
    const [base, head] = roots({ type: "object" }, { type: "object" }, false);
    expect(check(join(base, "missing"), head).code).toBe(0);
    const [, other] = roots({ type: "object" }, { type: "object" }, false);
    writeFileSync(join(other, "contract/plugin/v1/y.schema.json"), "{}");
    expect(check(other, join(base, "nowhere")).code).toBe(1);
  });
});

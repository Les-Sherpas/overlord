/**
 * The panel's text goes through its one translation layer (`@overlord/core/i18n/messages`): no source of `web/src` or
 * `packages/core/src` spells display text itself; it reads it from a `*.i18n.ts` catalogue. Display text is JSX text,
 * a string a JSX attribute shows (`title`, `aria-label`, `placeholder`, …), a string a JSX expression shows (a
 * ternary's or a `&&`'s branch), a display key's value (`label: "Save"`), and any other string or template chunk that
 * reads as words: two words or more, or one capitalised word, that is no CSS class list, no comparison operand, no
 * argument of `cn`, `console.*`, an `Error` or a selector. A line that must keep a literal (a brand, a sample shown
 * as is) says why in a `// i18n-ignore: <why>` comment on it or the line above.
 * Not read: the catalogues, the generated client, the tests, the stories, story and test fixtures.
 */
import { parseSync } from "@babel/core";
import { describe, expect, it } from "vitest";

const SOURCES: Record<string, string> = {
  ...import.meta.glob(
    [
      "./**/*.{ts,tsx}",
      "!./**/*.test.{ts,tsx}",
      "!./**/*.stories.{ts,tsx}",
      "!./**/*.i18n.ts",
      "!./routeTree.gen.ts",
      "!./test/**",
    ],
    { eager: true, import: "default", query: "?raw" },
  ),
  ...import.meta.glob(
    [
      "../../packages/core/src/**/*.ts",
      "!../../packages/core/src/**/*.test.ts",
      "!../../packages/core/src/**/*.i18n.ts",
      "!../../packages/core/src/i18n/**",
      "!../../packages/core/src/testing/**",
      "!../../packages/core/src/**/story-fixture.ts",
      "!../../packages/core/src/**/sample.ts",
    ],
    { eager: true, import: "default", query: "?raw" },
  ),
};

/** JSX attributes whose string is shown to a person. */
const SHOWN_ATTRIBUTES: Readonly<Record<string, true>> = {
  alt: true,
  "aria-description": true,
  "aria-label": true,
  "aria-placeholder": true,
  "aria-roledescription": true,
  "aria-valuetext": true,
  caption: true,
  description: true,
  emptyText: true,
  heading: true,
  hint: true,
  label: true,
  lead: true,
  message: true,
  placeholder: true,
  summary: true,
  text: true,
  title: true,
  tooltip: true,
};

/** Object keys whose string value is shown to a person. */
const SHOWN_KEYS: Readonly<Record<string, true>> = {
  caption: true,
  description: true,
  empty: true,
  heading: true,
  hint: true,
  label: true,
  lead: true,
  message: true,
  note: true,
  placeholder: true,
  summary: true,
  text: true,
  title: true,
  tooltip: true,
};

/** Calls whose arguments are code, not display text. */
const CODE_CALLS =
  /^(cn|cva|clsx|twMerge|matchMedia|querySelector|querySelectorAll|closest|getPropertyValue|setProperty|require|RegExp|Error|TypeError|RangeError|SyntaxError|getElementById|addEventListener|removeEventListener|createElement|setAttribute|getAttribute|removeAttribute|hasAttribute|startsWith|endsWith|includes|split|replace|replaceAll|join|padStart|padEnd|indexOf|test|match|matchAll|postMessage|fetch|open|dispatchEvent|Event|CustomEvent|KeyboardEvent|MouseEvent|ResizeObserver|Intl\..*|toLocaleString|toLocaleDateString|toLocaleTimeString|keyframes|animate|useHotkeys|setItem|getItem|removeItem|has|get|set|delete|log|warn|error|info|debug|trace|assert)$/u;

/** A token of a CSS class list, a selector or a path: lowercase, with a `-`, `:`, `[`, `]`, `/`, `=` or `.` in it. */
const CODE_TOKEN = /^[!a-z0-9@*&>:[\]()/.,%#=_'"+-]*[-:[\]/=.][!a-z0-9@*&>:[\]()/.,%#=_'"+-]*$/u;
const PLAIN_TOKEN = /^[!a-z0-9@*&>:[\]()/.,%#=_'"+-]+$/u;

/** Whether most of `text`'s words are class names, selectors or paths: lowercase tokens that carry code punctuation. */
function looksLikeCode(text: string): boolean {
  const tokens = text.split(/\s+/u).filter((t) => t !== "");
  return (
    tokens.every((t) => PLAIN_TOKEN.test(t)) &&
    tokens.filter((t) => CODE_TOKEN.test(t)).length * 2 >= tokens.length
  );
}

type Chunk = { readonly text: string; readonly line: number; readonly shown: boolean };

function field(node: object, key: string): unknown {
  return key in node ? Reflect.get(node, key) : undefined;
}

function typeOf(node: unknown): unknown {
  return typeof node === "object" && node !== null ? field(node, "type") : undefined;
}

function lineOf(node: object): number {
  const loc = field(node, "loc");
  const start = typeof loc === "object" && loc !== null ? field(loc, "start") : undefined;
  const line = typeof start === "object" && start !== null ? field(start, "line") : undefined;
  return typeof line === "number" ? line : 0;
}

function textOf(node: object): string | null {
  const type = field(node, "type");
  const value = field(node, "value");
  if ((type === "StringLiteral" || type === "JSXText") && typeof value === "string") {
    return type === "JSXText" ? value.replace(/\s+/gu, " ") : value;
  }
  if (type === "TemplateElement" && typeof value === "object" && value !== null) {
    const cooked = field(value, "cooked");
    return typeof cooked === "string" ? cooked : null;
  }
  return null;
}

/** The called name of a call or `new`: `cn`, `console.log` reads `log`, `Intl.DateTimeFormat` reads `Intl.DateTimeFormat`. */
function calleeName(node: object): string {
  const callee = field(node, "callee");
  if (typeof callee !== "object" || callee === null) {
    return "";
  }
  if (field(callee, "type") === "Identifier") {
    return String(field(callee, "name"));
  }
  if (field(callee, "type") === "MemberExpression") {
    const object = field(callee, "object");
    const property = field(callee, "property");
    const objectName =
      typeof object === "object" && object !== null ? String(field(object, "name") ?? "") : "";
    const propertyName =
      typeof property === "object" && property !== null
        ? String(field(property, "name") ?? "")
        : "";
    return objectName === "Intl" ? `Intl.${propertyName}` : propertyName;
  }
  return "";
}

function attributeName(node: object): string {
  const name = field(node, "name");
  if (typeof name !== "object" || name === null) {
    return "";
  }
  return String(field(name, "name") ?? "");
}

function keyName(node: object): string {
  const key = field(node, "key");
  if (typeof key !== "object" || key === null) {
    return "";
  }
  return String(field(key, "name") ?? field(key, "value") ?? "");
}

/** What a child of `parent` under `key` is: code to skip, shown text, or text to judge by its words. */
type Context = "code" | "shown" | "judge";

const SKIPPED_PARENTS: Readonly<Record<string, true>> = {
  ImportDeclaration: true,
  TSLiteralType: true,
  TSEnumMember: true,
  TSPropertySignature: true,
  TSImportType: true,
  TSExternalModuleReference: true,
  Directive: true,
};

function childContext(parent: object, key: string, context: Context): Context {
  const type = field(parent, "type");
  if (Object.hasOwn(SKIPPED_PARENTS, String(type))) {
    return "code";
  }
  if ((type === "ExportNamedDeclaration" || type === "ExportAllDeclaration") && key === "source") {
    return "code";
  }
  if (type === "SwitchCase" && key === "test") {
    return "code";
  }
  if ((type === "CallExpression" || type === "NewExpression") && key === "arguments") {
    return CODE_CALLS.test(calleeName(parent)) ? "code" : "judge";
  }
  if (
    type === "BinaryExpression" &&
    ["===", "!==", "==", "!=", "in"].includes(String(field(parent, "operator")))
  ) {
    return "code";
  }
  if ((type === "ObjectProperty" || type === "ClassProperty") && key === "key") {
    return "code";
  }
  if (type === "ObjectProperty" && key === "value" && Object.hasOwn(SHOWN_KEYS, keyName(parent))) {
    return "shown";
  }
  if (type === "MemberExpression" && key === "property") {
    return "code";
  }
  if (type === "JSXAttribute" && key === "value") {
    const name = attributeName(parent);
    if (Object.hasOwn(SHOWN_ATTRIBUTES, name)) {
      return "shown";
    }
    return name === "className" || name === "class" || name.startsWith("data-") ? "code" : "judge";
  }
  if (type === "JSXExpressionContainer" && key === "expression") {
    return context === "code" ? "code" : "shown";
  }
  if (context === "shown" && type === "ConditionalExpression" && key !== "test") {
    return "shown";
  }
  if (context === "shown" && type === "LogicalExpression" && key === "right") {
    return "shown";
  }
  if (context === "shown" && (type === "TemplateLiteral" || type === "JSXAttribute")) {
    return "shown";
  }
  return context === "code" ? "code" : "judge";
}

function chunks(node: unknown, out: Chunk[], context: Context = "judge"): Chunk[] {
  if (Array.isArray(node)) {
    for (const child of node) {
      chunks(child, out, context);
    }
    return out;
  }
  if (typeof node !== "object" || node === null) {
    return out;
  }
  const text = textOf(node);
  if (text !== null && context !== "code") {
    out.push({
      line: lineOf(node),
      shown: context === "shown" || field(node, "type") === "JSXText",
      text,
    });
  }
  for (const [key, child] of Object.entries(node)) {
    if (
      !["loc", "comments", "leadingComments", "trailingComments", "innerComments"].includes(key)
    ) {
      const next =
        typeOf(child) === undefined && !Array.isArray(child)
          ? context
          : childContext(node, key, context);
      chunks(child, out, Array.isArray(child) ? childContext(node, key, context) : next);
    }
  }
  return out;
}

/** Whether `text` reads as words a person reads. */
function isDisplay({ text, shown }: Chunk): boolean {
  const trimmed = text.trim();
  if (!/\p{L}{2}/u.test(trimmed)) {
    return false;
  }
  if (shown) {
    return true;
  }
  if (looksLikeCode(trimmed)) {
    return false;
  }
  const words = trimmed.split(/\s+/u).filter((w) => /\p{L}{2}/u.test(w));
  return words.length >= 2 || /^\p{Lu}\p{Ll}+(?:['’]\p{Ll}+)?[\s\p{P}]*$/u.test(trimmed);
}

/** The display text of `code` outside the catalogues, as `file:line "text"`. */
function findDisplayText(file: string, code: string): string[] {
  const ast = parseSync(code, {
    babelrc: false,
    configFile: false,
    filename: file,
    parserOpts: { plugins: ["typescript", "jsx"] },
    sourceType: "module",
  });
  const lines = code.split("\n");
  const ignored = (line: number) =>
    [lines[line - 1], lines[line - 2]].some((l) => l?.includes("i18n-ignore:"));
  return chunks(ast, [])
    .filter((chunk) => isDisplay(chunk) && !ignored(chunk.line))
    .map(({ text, line }) => `${file}:${line} ${JSON.stringify(text)}`);
}

describe("the panel's display text", () => {
  it("catches JSX text, a shown attribute, a display key and words, never code", () => {
    const code = [
      'const a = <p title="Open it" className="flex items-center gap-2">Save</p>;',
      'const b = { label: "Delete", id: "x y" };',
      'const c = cn("px-2 py-1", busy && "opacity-50");',
      'if (key === "Enter") { throw new Error("no such thing here"); }',
      // biome-ignore lint/suspicious/noTemplateCurlyInString: the sample is source text holding a template.
      "const d = `${n} sessions left`;",
      'const e = <span>{busy ? "working" : "idle"}</span>;',
      'const f = "/api/settings/x";',
      '// i18n-ignore: a brand\nconst g = "Mimic Cloud";',
    ].join("\n");
    expect(findDisplayText("sample.tsx", code)).toEqual([
      'sample.tsx:1 "Open it"',
      'sample.tsx:1 "Save"',
      'sample.tsx:2 "Delete"',
      'sample.tsx:5 " sessions left"',
      'sample.tsx:6 "working"',
      'sample.tsx:6 "idle"',
    ]);
  });

  it("reads every source", () => {
    expect(Object.keys(SOURCES).length).toBeGreaterThan(400);
  });

  it("spells none outside the catalogues", () => {
    const found = Object.entries(SOURCES).flatMap(([file, code]) => findDisplayText(file, code));
    expect(found).toEqual([]);
  });
});

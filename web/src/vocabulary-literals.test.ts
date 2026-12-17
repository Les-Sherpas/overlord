/**
 * The web app speaks the workspace's words only through the vocabulary overlordd answers with: no display text in `web/src`
 * spells a term itself. Display text is JSX text, a string a JSX expression shows (a ternary's or a `&&`'s branch),
 * or any string or template chunk with a space in it, or an all-caps heading; a bare key elsewhere (`"todo"`,
 * `"subjects"`) is code, not text. The generated client, the tests and the stories are not read: a story's rows are
 * fixtures of what overlordd answers, already worded by the vocabulary. `lib/vocab.ts` is not read either: its defaults
 * are `vocab.rs`'s own words, the vocabulary itself.
 */
import { parseSync } from "@babel/core";
import { describe, expect, it } from "vitest";

const SOURCES: Record<string, string> = import.meta.glob(
  [
    "./**/*.{ts,tsx}",
    "!./client/**",
    "!./**/*.test.{ts,tsx}",
    "!./**/*.stories.{ts,tsx}",
    "!./routeTree.gen.ts",
    "!./lib/vocab.ts",
  ],
  { eager: true, import: "default", query: "?raw" },
);

// `agent` stays out: the chat and asks speak to any agent (the main session, a scout, a reviewer), not the `agent` term.
const TERMS =
  /\b(workspaces?|leads?|tickets?|tasks?|subjects?|todos?|scouts?|supervisor|supervisors|janitors?|special roles?|main sessions?|idle|builders?|debuggers?|coordinators?)\b/iu;
/** The same terms in the French catalogues (`vocab.rs`'s French defaults): a French text says them with a placeholder too. */
const TERMS_FR =
  /\b(espaces? de travail|tâches?|actions? (?:à faire|en attente)|éclaireurs?|superviseurs?|sessions? principales?|orchestrateurs?|relecteurs?|documentalistes?)\b/iu;
/** A catalogue placeholder's name (`{tickets}`, the `n` of `{n:one|many}`), cut out: it names a parameter, not a word shown. */
const PLACEHOLDER_NAME = /\{[A-Za-z_]\w*\}|(?<=\{)[A-Za-z_]\w*:/gu;

/** Whether `text`, its commands and placeholder names cut out, spells a term in English or French. */
function spellsTerm(text: string): boolean {
  const words = text.replace(CLI, "").replace(PLACEHOLDER_NAME, "");
  return TERMS.test(words) || TERMS_FR.test(words);
}

/** A CLI command names a verb, which stays stable whatever the words (`overlord merge request`): it is cut out first. */
const CLI = /\boverlord( [a-z][a-z-]*){1,2}/gu;
/** The app's own name, as `index.html`'s title spells it: the login page shows it before any vocabulary is readable. */
const PRODUCT = "overlord";

/** `shown`: the text is on screen as it is, whatever its shape (JSX text, a branch a JSX expression shows). */
type Chunk = { readonly text: string; readonly line: number; readonly shown: boolean };

/** A node's field, read without asserting the node's shape. */
function field(node: object, key: string): unknown {
  return key in node ? Reflect.get(node, key) : undefined;
}

function lineOf(node: object): number {
  const loc = field(node, "loc");
  const start = typeof loc === "object" && loc !== null ? field(loc, "start") : undefined;
  const line = typeof start === "object" && start !== null ? field(start, "line") : undefined;
  return typeof line === "number" ? line : 0;
}

/** The text a node shows a person, if it is a string, a template chunk or JSX text. */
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

/**
 * Every string, template chunk and JSX text of a parsed source, with its line. `shown` holds while the walk is in
 * what a JSX expression container renders: its expression, a ternary's branches, a `&&` or `||`'s right side.
 */
function chunks(node: unknown, out: Chunk[], shown = false): Chunk[] {
  if (Array.isArray(node)) {
    for (const child of node) {
      chunks(child, out);
    }
    return out;
  }
  if (typeof node !== "object" || node === null) {
    return out;
  }
  const type = field(node, "type");
  const text = textOf(node);
  if (text !== null) {
    out.push({ line: lineOf(node), shown: shown || type === "JSXText", text });
  }
  for (const [key, child] of Object.entries(node)) {
    if (
      key !== "loc" &&
      key !== "comments" &&
      key !== "leadingComments" &&
      key !== "trailingComments"
    ) {
      const renders =
        (type === "JSXExpressionContainer" && key === "expression") ||
        (shown && type === "ConditionalExpression" && key !== "test") ||
        (shown && type === "LogicalExpression" && key === "right");
      chunks(child, out, renders);
    }
  }
  return out;
}

function isDisplay(text: string): boolean {
  return /\s/u.test(text.trim()) || (/[A-Z]/u.test(text) && text === text.toUpperCase());
}

/** The display text of `code` that spells a term, as `file:line "text"`. */
function findTerms(file: string, code: string): string[] {
  const ast = parseSync(code, {
    babelrc: false,
    configFile: false,
    filename: file,
    parserOpts: { plugins: ["typescript", "jsx"] },
    sourceType: "module",
  });
  return chunks(ast, [])
    .filter(
      ({ text, shown }) =>
        (shown || isDisplay(text)) && text.trim() !== PRODUCT && spellsTerm(text),
    )
    .map(({ text, line }) => `${file}:${line} ${JSON.stringify(text)}`);
}

describe("the web app's display text", () => {
  it("catches a term in JSX text, an attribute, a string and a template, never in a command", () => {
    const code = [
      'const a = <p title="the lead says">No tickets yet, try <code>overlord todo add</code></p>;',
      'const b = "two coordinators";',
      // biome-ignore lint/suspicious/noTemplateCurlyInString: the sample is source text holding a template.
      "const c = `${n} idle now`;",
      'const d = "subjects";',
      'const e = <span>{busy ? "working" : "idle"}</span>;',
      "const f = <h2>Tickets</h2>;",
      'const g = <span>{label(busy ? "working" : "idle")}</span>;',
      'const h = <span>{open && "Todos"}</span>;',
    ].join("\n");
    expect(findTerms("sample.tsx", code)).toEqual([
      'sample.tsx:1 "the lead says"',
      'sample.tsx:1 "No tickets yet, try "',
      'sample.tsx:2 "two coordinators"',
      'sample.tsx:3 " idle now"',
      'sample.tsx:5 "idle"',
      'sample.tsx:6 "Tickets"',
      'sample.tsx:8 "Todos"',
    ]);
  });

  it("reads every source", () => {
    expect(Object.keys(SOURCES).length).toBeGreaterThan(10);
  });

  it("spells no term itself", () => {
    const found = Object.entries(SOURCES).flatMap(([file, code]) => findTerms(file, code));
    expect(found).toEqual([]);
  });
});

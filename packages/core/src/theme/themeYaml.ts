/**
 * The theme file: YAML in, a validated `Theme` out, and back. The text is parsed as data (failsafe schema: every scalar
 * a string, no tags, anchors or aliases, no duplicate keys, one document, a size cap) and checked key by key against the
 * token list and the colour-literal grammar, so no part of it ever reaches the page as CSS: the app writes each
 * validated value to a custom property of its own choosing. Every problem found is reported with its line and key path.
 *
 * ```yaml
 * name: Dusk            # required, shown in the theme select
 * description: ...      # optional
 * base: blue            # optional built-in id the unlisted tokens come from; default blue
 * tokens:
 *   light: { primary: "#0a6e7d" }   # either scheme may be left out
 *   dark:  { primary: "rgb(94 202 216)" }
 * ```
 */
import { isAlias, isMap, isScalar, LineCounter, parseDocument } from "yaml";
import { BUILTIN_THEMES, builtinTheme, DEFAULT_THEME_ID } from "./builtins";
import { colourFault } from "./colour";
import {
  isThemeToken,
  SCHEMES,
  type Theme,
  type ThemeColours,
  type ThemeScheme,
} from "./themeTokens";

export const MAX_THEME_YAML_CHARS = 16_384;
export const MAX_THEME_NAME_CHARS = 48;
export const MAX_THEME_DESCRIPTION_CHARS = 280;
const MAX_ISSUES = 20;

/** One thing wrong in a theme file; `line` is 1-based, null for a fault of the file as a whole. */
export type ThemeIssue = {
  readonly line: number | null;
  /** The key path it concerns, `tokens.dark.primary`; empty for the file. */
  readonly path: string;
  readonly message: string;
};

export type ThemeParse =
  | { readonly ok: true; readonly theme: Theme }
  | { readonly ok: false; readonly issues: readonly ThemeIssue[] };

/** `Dusk Blue` becomes `dusk-blue`: the id a custom theme is stored and selected by. */
export function themeIdOf(name: string): string {
  return name
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/gu, "-")
    .replace(/^-+|-+$/gu, "");
}

/** `line 12, tokens.dark.primary: message`, the text an owner reads. */
export function describeIssue(issue: ThemeIssue): string {
  const where = [issue.line === null ? null : `line ${issue.line}`, issue.path || null]
    .filter((part) => part !== null)
    .join(", ");
  return where === "" ? issue.message : `${where}: ${issue.message}`;
}

function shown(value: string): string {
  const text = value.length > 40 ? `${value.slice(0, 40)}…` : value;
  return JSON.stringify(text);
}

type Reader = {
  readonly issues: ThemeIssue[];
  readonly lineOf: (offset: number | undefined) => number | null;
};

function report(reader: Reader, line: number | null, path: string, message: string): void {
  if (reader.issues.length < MAX_ISSUES) {
    reader.issues.push({ line, message, path });
  }
}

type MapNode = NonNullable<ReturnType<typeof asMap>>;

function asMap(node: unknown) {
  return isMap(node) ? node : null;
}

type Entry = { readonly key: string; readonly line: number | null; readonly value: unknown };

/** The entries of a map whose keys are plain scalars; a key that is not one is reported and skipped. */
function entriesOf(reader: Reader, map: MapNode, path: string): Entry[] {
  const entries: Entry[] = [];
  for (const pair of map.items) {
    const key = pair.key;
    const line = reader.lineOf(isScalar(key) ? key.range?.[0] : undefined);
    if (!isScalar(key) || typeof key.value !== "string") {
      report(reader, line, path, "a key must be a plain word");
    } else if (key.anchor !== undefined) {
      report(reader, line, `${path}${path ? "." : ""}${key.value}`, "anchors are not allowed");
    } else {
      entries.push({ key: key.value, line, value: pair.value });
    }
  }
  return entries;
}

/** The text of a scalar value; a map, a list or an alias is reported against `path` and gives null. */
function textOf(reader: Reader, entry: Entry, path: string): string | null {
  const value = entry.value;
  if (isScalar(value) && typeof value.value === "string") {
    if (value.anchor === undefined) {
      return value.value;
    }
    report(reader, entry.line, path, "anchors are not allowed");
    return null;
  }
  const what = isAlias(value) ? "an alias" : "a map or a list";
  report(reader, entry.line, path, `must be a single value, not ${what}`);
  return null;
}

/** What is wrong with the text given as a colour; null when it is a colour literal. */
function colourProblem(text: string): string | null {
  if (text === "") {
    return "has no value (quote a hex colour: an unquoted # starts a YAML comment)";
  }
  const fault = colourFault(text);
  return fault === null ? null : `${shown(text)} is not a colour: ${fault}`;
}

function readScheme(
  reader: Reader,
  scheme: ThemeScheme,
  node: unknown,
  line: number | null,
): Partial<Record<string, string>> {
  const path = `tokens.${scheme}`;
  const map = asMap(node);
  if (map === null) {
    report(reader, line, path, "must be a map of token names to colours");
    return {};
  }
  const colours: Record<string, string> = {};
  for (const entry of entriesOf(reader, map, path)) {
    const at = `${path}.${entry.key}`;
    const text = textOf(reader, entry, at);
    if (!isThemeToken(entry.key)) {
      report(reader, entry.line, at, `unknown token ${shown(entry.key)}`);
    } else if (text !== null && colourProblem(text) === null) {
      colours[entry.key] = text.trim();
    } else if (text !== null) {
      report(reader, entry.line, at, colourProblem(text) ?? "");
    }
  }
  return colours;
}

function readTokens(
  reader: Reader,
  entry: Entry,
): Record<ThemeScheme, Partial<Record<string, string>>> {
  const none = { dark: {}, light: {} };
  const map = asMap(entry.value);
  if (map === null) {
    report(reader, entry.line, "tokens", "must be a map with a light and a dark section");
    return none;
  }
  const out: Record<ThemeScheme, Partial<Record<string, string>>> = { dark: {}, light: {} };
  for (const section of entriesOf(reader, map, "tokens")) {
    const scheme = SCHEMES.find((s) => s === section.key);
    if (scheme === undefined) {
      report(reader, section.line, `tokens.${section.key}`, "unknown section: use light or dark");
    } else {
      out[scheme] = readScheme(reader, scheme, section.value, section.line);
    }
  }
  return out;
}

function readName(reader: Reader, entry: Entry | undefined): string | null {
  if (entry === undefined) {
    report(reader, null, "name", "is required");
    return null;
  }
  const name = textOf(reader, entry, "name")?.trim();
  if (name === undefined) {
    return null;
  }
  const id = themeIdOf(name);
  if (name === "" || id === "") {
    report(reader, entry.line, "name", "needs at least one letter or digit");
  } else if (name.length > MAX_THEME_NAME_CHARS || /\p{Cc}/u.test(name)) {
    report(
      reader,
      entry.line,
      "name",
      `must be one line of at most ${MAX_THEME_NAME_CHARS} characters`,
    );
  } else if (BUILTIN_THEMES.some((t) => t.id === id)) {
    report(
      reader,
      entry.line,
      "name",
      `${shown(name)} is a built-in theme: give yours another name`,
    );
  } else {
    return name;
  }
  return null;
}

function readDescription(reader: Reader, entry: Entry | undefined): string | undefined {
  const text = entry === undefined ? undefined : textOf(reader, entry, "description")?.trim();
  if (entry === undefined || text === undefined || text === "") {
    return undefined;
  }
  if (text.length > MAX_THEME_DESCRIPTION_CHARS) {
    report(
      reader,
      entry.line,
      "description",
      `is longer than ${MAX_THEME_DESCRIPTION_CHARS} characters`,
    );
    return undefined;
  }
  return text;
}

function readBase(reader: Reader, entry: Entry | undefined): Theme {
  const fallback = builtinTheme(DEFAULT_THEME_ID);
  if (fallback === undefined) {
    throw new Error(`the default theme ${DEFAULT_THEME_ID} is not built in`);
  }
  const text = entry === undefined ? null : textOf(reader, entry, "base");
  if (entry === undefined || text === null) {
    return fallback;
  }
  const base = builtinTheme(text.trim());
  if (base === undefined) {
    const ids = BUILTIN_THEMES.map((t) => t.id).join(", ");
    report(reader, entry.line, "base", `${shown(text)} is not a built-in theme (${ids})`);
    return fallback;
  }
  return base;
}

const TOP_LEVEL = ["name", "description", "base", "tokens"];

/** Parse and check a theme file; the theme it holds has every token of both schemes, from `base` where unlisted. */
export function parseThemeYaml(text: string): ThemeParse {
  if (text.length > MAX_THEME_YAML_CHARS) {
    const message = `the file is ${text.length} characters, over the ${MAX_THEME_YAML_CHARS} limit`;
    return { issues: [{ line: null, message, path: "" }], ok: false };
  }
  const lines = new LineCounter();
  const doc = parseDocument(text, {
    lineCounter: lines,
    schema: "failsafe",
    uniqueKeys: true,
    version: "1.2",
  });
  const reader: Reader = {
    issues: [],
    lineOf: (offset) => (offset === undefined ? null : lines.linePos(offset).line),
  };
  for (const problem of [...doc.errors, ...doc.warnings]) {
    report(reader, problem.linePos?.[0].line ?? null, "", problem.message.split("\n")[0] ?? "");
  }
  if (reader.issues.length > 0) {
    return { issues: reader.issues, ok: false };
  }
  const root = asMap(doc.contents);
  if (root === null) {
    report(reader, null, "", "the file must be a map with name and tokens");
    return { issues: reader.issues, ok: false };
  }
  const entries = entriesOf(reader, root, "");
  for (const entry of entries.filter((e) => !TOP_LEVEL.includes(e.key))) {
    report(reader, entry.line, entry.key, `unknown key: use ${TOP_LEVEL.join(", ")}`);
  }
  const named = (key: string) => entries.find((e) => e.key === key);
  const name = readName(reader, named("name"));
  const description = readDescription(reader, named("description"));
  const base = readBase(reader, named("base"));
  const tokensEntry = named("tokens");
  const tokens = tokensEntry === undefined ? null : readTokens(reader, tokensEntry);
  if (tokensEntry === undefined) {
    report(reader, null, "tokens", "is required");
  }
  if (reader.issues.length > 0 || name === null || tokens === null) {
    return { issues: reader.issues, ok: false };
  }
  const theme: Theme = {
    dark: { ...base.dark, ...tokens.dark } as ThemeColours,
    ...(description === undefined ? {} : { description }),
    id: themeIdOf(name),
    light: { ...base.light, ...tokens.light } as ThemeColours,
    name,
  };
  return { ok: true, theme };
}

/**
 * The panel's one translation layer: each feature keeps its texts in a `*.i18n.ts` file beside it, one
 * `messages({ en, fr })` per file, the English and French text of every key. `fr` must hold every key of `en` and no
 * other (the type refuses a missing or an extra key; `web/src/i18n-catalogues.test.ts` also holds each key's
 * placeholders the same in both).
 *
 * A text's placeholders:
 * - `{name}`: the parameter `name` as text.
 * - `{n:one|many}`: the form the current language's plural rules pick for the number `n` (French says one for 0 and
 *   1); `#` inside a form is the number itself: `{n:# session|# sessions}`.
 * - `<tag>inner</tag>` and `<tag/>` (`say.rich` only): the parameter `tag` called with what is inside.
 * Any other brace (`{{ USER }}`, `{ "a": 1 }`) is text.
 */
import { createElement, Fragment, type ReactNode } from "react";
import { currentLanguage, type Language, locale } from "./language";

export type Params = Readonly<Record<string, string | number>>;

/** A rich text's parameters: a value or node for `{name}`, a function of the inside for `<tag>…</tag>`. */
export type RichParams = Readonly<Record<string, ReactNode | ((inner: ReactNode) => ReactNode)>>;

export type Catalogue<K extends string> = {
  readonly [L in Language]: { readonly [Key in K]: string };
};

export type Say<K extends string> = {
  /** The text of `key` in the current language, its placeholders filled from `params`. */
  (key: K, params?: Params): string;
  /** The text of `key` as nodes: its `<tag>` parts drawn by `params`, its `{name}` parts a value or a node. */
  readonly rich: (key: K, params: RichParams) => ReactNode;
  readonly catalogue: Catalogue<K>;
};

const PLACEHOLDER = /\{([A-Za-z_]\w*)(?::([^{}]*))?\}/gu;
const RICH =
  /<([A-Za-z_]\w*)\/>|<([A-Za-z_]\w*)>([\s\S]*?)<\/\2>|\{([A-Za-z_]\w*)(?::([^{}]*))?\}/gu;

const PLURAL_RULES = new Map<string, Intl.PluralRules>();

function pluralRules(): Intl.PluralRules {
  const at = locale();
  let rules = PLURAL_RULES.get(at);
  if (rules === undefined) {
    rules = new Intl.PluralRules(at);
    PLURAL_RULES.set(at, rules);
  }
  return rules;
}

/** The form of `forms` (`one|many`) the current language picks for `count`, `#` read as the count. */
function pluralForm(forms: string, count: number): string {
  const [one = "", many = one] = forms.split("|");
  const form = pluralRules().select(count) === "one" ? one : many;
  return form.replaceAll("#", String(count));
}

/** One placeholder filled: its value, its plural form, or the placeholder itself when its parameter is missing. */
function fill(whole: string, forms: string | undefined, value: unknown): string | null {
  if (value === undefined || value === null) {
    return whole;
  }
  if (forms !== undefined) {
    return typeof value === "number" ? pluralForm(forms, value) : whole;
  }
  return typeof value === "string" || typeof value === "number" ? String(value) : null;
}

/** `template` with its `{name}` and `{n:one|many}` placeholders filled from `params`. */
export function format(template: string, params: Params = {}): string {
  return template.replace(
    PLACEHOLDER,
    (whole, name: string, forms: string | undefined) => fill(whole, forms, params[name]) ?? whole,
  );
}

/** A `<tag>inner</tag>` or `<tag/>` drawn by its parameter, or left as written when the parameter is no function. */
function richTag(
  whole: string,
  inner: string | undefined,
  draw: RichParams[string],
  params: RichParams,
) {
  if (typeof draw !== "function") {
    return whole;
  }
  return draw(
    inner === undefined ? null : createElement(Fragment, null, ...richParts(inner, params)),
  );
}

/** A `{name}` or `{n:one|many}` filled by its parameter: text, else the node itself. */
function richValue(whole: string, forms: string | undefined, value: RichParams[string]): ReactNode {
  return typeof value === "function" ? whole : (fill(whole, forms, value) ?? value);
}

function richParts(template: string, params: RichParams): ReactNode[] {
  const parts: ReactNode[] = [];
  let last = 0;
  for (const match of template.matchAll(RICH)) {
    const [whole, lone, tag, inner, name, forms] = match;
    parts.push(template.slice(last, match.index));
    last = match.index + whole.length;
    const key = lone ?? tag;
    if (key !== undefined) {
      parts.push(richTag(whole, inner, params[key], params));
    } else if (name !== undefined) {
      parts.push(richValue(whole, forms, params[name]));
    }
  }
  parts.push(template.slice(last));
  return parts.filter((part) => part !== "");
}

/** `template` as nodes: `<tag>` parts drawn by their function, `{name}` parts a value or a node. */
export function formatRich(template: string, params: RichParams): ReactNode {
  return createElement(Fragment, null, ...richParts(template, params));
}

/** A feature's texts in every language, read in the current one. */
export function messages<const E extends Readonly<Record<string, string>>>(catalogue: {
  readonly en: E;
  readonly fr: { readonly [K in keyof E]: string };
}): Say<keyof E & string> {
  const text = (key: keyof E & string): string => catalogue[currentLanguage()][key];
  const say = (key: keyof E & string, params?: Params) => format(text(key), params);
  return Object.assign(say, {
    catalogue: catalogue as Catalogue<keyof E & string>,
    rich: (key: keyof E & string, params: RichParams) => formatRich(text(key), params),
  });
}

/** The placeholders and tags of `template`, sorted: what its other languages' text must hold too. */
export function placeholders(template: string): string[] {
  const found = new Set<string>();
  for (const [whole, lone, tag, , name, forms] of template.matchAll(RICH)) {
    if (lone !== undefined) {
      found.add(`<${lone}/>`);
    } else if (tag !== undefined) {
      found.add(`<${tag}>`);
      // A tag's inside may hold placeholders of its own.
      for (const inner of placeholders(whole.slice(tag.length + 2, -(tag.length + 3)))) {
        found.add(inner);
      }
    } else if (name !== undefined) {
      found.add(forms === undefined ? `{${name}}` : `{${name}:}`);
    }
  }
  return [...found].sort();
}

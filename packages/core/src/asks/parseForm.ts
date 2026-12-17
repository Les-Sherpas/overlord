/**
 * A child's `ask` form read into controls in the browser, the way the agent reads it: which inputs count, option values,
 * disabled options, a single select's default, how each control is named. The agent fails the whole `ask` on a reply its
 * own reading of the form refuses, so every constraint the form states is checked (`invalid`) before anything is
 * sent. The parser decodes character references in text and attributes, so the decoded value is what is sent.
 * The text no control is named by stays with the form as prose (`parseAsk`): it is what the session says around its
 * questions. A table, a code block, a list or a picture stays whole, as markdown the dialog draws.
 *
 * The lead's own `ask` (the tool, answered by overlordd, not by the agent) reads a little more, as a terminal
 * form does: a `<booldeck>`'s cards, each a yes/no (`CardControl`), and an "Other" free text on every radio or
 * checkbox group of two options or more (`parseAsk`'s `other`).
 */
import { type HtmlElement, type HtmlNode, isElement, isText, parseHtml } from "./htmlParser";
import { parseFormText } from "./parseForm.i18n";

/** One option of a choice: a radio or checkbox of a group, or an `<option>`. A disabled one is never sent. */
export type Choice = {
  readonly value: string;
  label: string;
  readonly disabled: boolean;
  checked: boolean;
};

/**
 * A radio group or single `<select>` (one value), a checkbox group or `<select multiple>` (`multi`). Its reply is
 * an array when `multi` with more than one option, else one string; the agent refuses the other shape. `source` is what
 * the form wrote, so a select is drawn as one.
 */
export type ChoiceControl = {
  readonly kind: "choice";
  readonly source: "group" | "select";
  readonly multi: boolean;
  readonly name: string;
  label: string;
  required: boolean;
  readonly choices: Choice[];
  /**
   * A single select whose form marked no option, so its first enabled option stands as the answer (the agent's rule)
   * though nobody picked it; false once the owner touches it.
   */
  preset?: boolean;
  /**
   * The "Other" answer in the owner's words, on a group that offers one: sent as the radio's value, or as one more
   * entry of the checkboxes' array.
   */
  other?: { readonly checked: boolean; readonly text: string };
};

/** One card of a `<booldeck>`: a yes/no on one item, `null` while skipped (a skipped card is not sent). */
export type CardControl = {
  readonly kind: "card";
  readonly name: string;
  label: string;
  /** What the card shows under its question, as markdown: pictures, a table, more text. */
  readonly detail: string;
  readonly value: boolean | null;
};

/** A typed field: its constraints as the form states them, its text as typed. */
export type FieldControl = {
  readonly kind: "text" | "number" | "email" | "url" | "textarea";
  readonly name: string;
  label: string;
  readonly required: boolean;
  readonly min: number | null;
  readonly max: number | null;
  readonly minlength: number | null;
  readonly maxlength: number | null;
  readonly pattern: string | null;
  value: string;
};

export type FormControl =
  | ChoiceControl
  | FieldControl
  | CardControl
  | { readonly kind: "hidden"; readonly name: string; readonly value: string };

/**
 * A run of the session's text that names no control: a heading (`h1`–`h6`, a fieldset's legend) or a paragraph; a
 * table, code block, list or picture keeps its shape as `markdown`, `text` its words in one line.
 */
export type Prose = {
  readonly kind: "prose";
  readonly text: string;
  readonly heading: boolean;
  readonly markdown?: string;
};

/** A form as the owner reads it: its controls and its prose, in document order. */
export type AskPart = FormControl | Prose;

/** The form's values by control name, as the agent reads a reply; what `POST /api/asks/{id}/answer` takes as `data`. */
export type AskReply = Record<string, string | number | boolean | string[]>;

/** `<input>` types that are a field of their own kind; any other type the agent keeps is plain text. */
const FIELD_KINDS: Readonly<Record<string, "number" | "email" | "url">> = {
  email: "email",
  number: "number",
  range: "number",
  url: "url",
};

/** `<input>` types the agent leaves out of the form. */
const NOT_FIELDS: Readonly<Record<string, true>> = {
  button: true,
  file: true,
  image: true,
  reset: true,
  submit: true,
};

/** Elements whose content the agent skips, controls included. */
const SKIPPED: Readonly<Record<string, true>> = {
  button: true,
  head: true,
  iframe: true,
  noscript: true,
  script: true,
  style: true,
  template: true,
  title: true,
};

/** Elements that end a run of text: the run before a control is what it is about. */
const BLOCKS: Readonly<Record<string, true>> = Object.fromEntries(
  [
    "address",
    "article",
    "aside",
    "blockquote",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "figure",
    "figcaption",
    "footer",
    "header",
    "li",
    "main",
    "nav",
    "p",
    "section",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "summary",
    "ul",
    "ol",
    "pre",
    "table",
    "tr",
    "td",
    "th",
    "booldeck",
  ].map((tag) => [tag, true] as const),
);

/** Blocks kept whole as markdown when no control is inside them: their shape is what they say. */
const RICH: Readonly<Record<string, true>> = { ol: true, pre: true, table: true, ul: true };

/** A cell's or an item's words for markdown: one line, a table's pipes escaped. */
function cell(el: HtmlElement): string {
  return clean(inline(el)).replaceAll("|", "\\|");
}

/** An element's words with their inline marks as markdown: code, bold, italics, links; anything else as its text. */
function inline(node: HtmlNode): string {
  if (isText(node)) {
    return node.textContent ?? "";
  }
  if (!isElement(node)) {
    return "";
  }
  const inner = [...node.childNodes].map(inline).join("");
  switch (node.localName) {
    case "code":
      return `\`${node.textContent ?? ""}\``;
    case "strong":
    case "b":
      return inner.trim() === "" ? inner : `**${inner.trim()}**`;
    case "em":
    case "i":
      return inner.trim() === "" ? inner : `*${inner.trim()}*`;
    case "a": {
      const href = node.getAttribute("href");
      return href === null || inner.trim() === "" ? inner : `[${inner.trim()}](<${href}>)`;
    }
    case "br":
      return " ";
    default:
      return inner;
  }
}

/** A picture as markdown; the chat's markdown fetches only pictures on the host, never an outside URL. */
function imageMarkdown(el: HtmlElement): string | null {
  const src = el.getAttribute("src")?.trim() ?? "";
  if (src === "") {
    return null;
  }
  const alt = clean(el.getAttribute("alt") ?? "").replace(/[[\]]/gu, "");
  return `![${alt}](<${src}>)`;
}

/** A table, code block or list as markdown. */
function richMarkdown(el: HtmlElement): string {
  switch (el.localName) {
    case "pre": {
      const code = (el.textContent ?? "").replace(/\n$/u, "");
      const fence = code.includes("```") ? "~~~" : "```";
      return `${fence}\n${code}\n${fence}`;
    }
    case "table": {
      const rows = [...el.querySelectorAll("tr")].map((tr) =>
        [...tr.children].filter((c) => c.localName === "td" || c.localName === "th").map(cell),
      );
      const width = Math.max(0, ...rows.map((r) => r.length));
      if (width === 0) {
        return "";
      }
      const line = (r: readonly string[]) =>
        `| ${Array.from({ length: width }, (_, i) => r[i] ?? "").join(" | ")} |`;
      const [head = [], ...body] = rows;
      return [line(head), `|${" --- |".repeat(width)}`, ...body.map(line)].join("\n");
    }
    default: {
      const ordered = el.localName === "ol";
      return [...el.children]
        .filter((li) => li.localName === "li")
        .map((li, at) => `${ordered ? `${at + 1}.` : "-"} ${cell(li).replaceAll("\\|", "|")}`)
        .join("\n");
    }
  }
}

/** True when `el` holds a control: it is then read as a form, never kept whole. */
function holdsControl(el: HtmlElement): boolean {
  return el.querySelector("input, select, textarea, card[name]") !== null;
}

/** Marks an element whose children were read already: the walk does not enter it. */
const READ = (): void => undefined;

/** Text as one line, its whitespace runs one space: every label, option and lead goes through it alike. */
function clean(raw: string): string {
  return raw.replace(/\s+/gu, " ").trim();
}

/** A numeric attribute, null when absent, blank or not a number. */
function attrNumber(value: string | null): number | null {
  const n = value === null || value.trim() === "" ? Number.NaN : Number(value);
  return Number.isFinite(n) ? n : null;
}

/**
 * A typed field from `el`'s attributes. A textarea keeps only its required flag and lengths; its value is its text,
 * read at its end tag.
 */
function fieldControl(el: HtmlElement, name: string, kind: FieldControl["kind"]): FieldControl {
  const input = kind !== "textarea";
  return {
    kind,
    label: "",
    max: input ? attrNumber(el.getAttribute("max")) : null,
    maxlength: attrNumber(el.getAttribute("maxlength")),
    min: input ? attrNumber(el.getAttribute("min")) : null,
    minlength: attrNumber(el.getAttribute("minlength")),
    name,
    // The agent compiles the decoded value, and an empty pattern checks nothing there.
    pattern: input ? el.getAttribute("pattern") || null : null,
    required: el.hasAttribute("required"),
    value: input ? (el.getAttribute("value") ?? "") : "",
  };
}

/** A choice control with no choices yet: its options or buttons follow. */
function choiceControl(
  name: string,
  source: ChoiceControl["source"],
  multi: boolean,
  required: boolean,
): ChoiceControl {
  return { choices: [], kind: "choice", label: "", multi, name, required, source };
}

/**
 * What a control or choice is called, settled once the whole form is read, since a `<label for>` may follow its
 * control: its own `<label>`, else that `for` label, `aria-label` or `title`, else the text just before it, else its
 * fieldset's legend, else `fallback`.
 */
type Naming = {
  readonly target: { label: string };
  own: string;
  readonly id: string | null;
  readonly aria: string;
  readonly lead: Prose | null;
  readonly section: Prose | null;
  readonly fallback: () => string;
};

/**
 * The controls of a form and the prose around them, in document order; text that names a control is no prose.
 * `other` offers an "Other" free text on every radio or checkbox group of two options or more: the lead's own `ask`
 * takes it, a child's blocking form would refuse a value it did not list.
 */
export function parseAsk(
  html: string,
  { other = false }: { readonly other?: boolean } = {},
): AskPart[] {
  const parts = new FormReader().read(html);
  if (!other) {
    return parts;
  }
  return parts.map((part) =>
    part.kind === "choice" && part.source === "group" && part.choices.length >= 2
      ? { ...part, other: { checked: false, text: "" } }
      : part,
  );
}

/** Joined form summaries by html: the panel re-renders on every poll and keystroke, and the parse is the only cost. */
const SUMMARIES = new Map<string, string>();

/**
 * An ask in one line: the session's prose up to its first question, then that question; the rest of the form, and
 * every option label, is the dialog's to show.
 */
export function askSummary(html: string): string {
  const hit = SUMMARIES.get(html);
  if (hit !== undefined) {
    return hit;
  }
  const lines: string[] = [];
  for (const part of parseAsk(html)) {
    if (part.kind === "hidden") {
      continue;
    }
    lines.push(part.kind === "prose" ? part.text : part.label);
    if (part.kind !== "prose") {
      break;
    }
  }
  const text = lines.join(" · ");
  if (SUMMARIES.size >= 256) {
    SUMMARIES.clear();
  }
  SUMMARIES.set(html, text);
  return text;
}

/**
 * One form walked into controls. Every mutable part of the walk — the text since the last block, the control being
 * read, the fieldset and select nesting — is a field, so each step is a method instead of a closure over locals.
 */
class FormReader {
  private readonly parts: AskPart[] = [];
  private readonly namings: Naming[] = [];
  /** `<label for>` text by the id it names; the first such label wins, as in the agent. */
  private readonly forLabels = new Map<string, string>();
  private readonly groups = new Map<string, ChoiceControl>();
  /** Text since the last block boundary. */
  private ambient = "";
  /** The last run of text before a control, until a control takes it. */
  private lead: Prose | null = null;
  private fieldsetDepth = 0;
  /** The outermost fieldset's legend: its section title. */
  private section: Prose | null = null;
  private label: { raw: string; readonly forId: string | null; readonly names: Naming[] } | null =
    null;
  private select: ChoiceControl | null = null;
  private inSelect = false;
  private option: {
    raw: string;
    readonly value: string | null;
    readonly selected: boolean;
    readonly disabled: boolean;
  } | null = null;
  private textarea: { raw: string; readonly field: FieldControl | null } | null = null;

  /**
   * The whole form, walked once; the namings settle last, since a `<label for>` may follow its control. A prose run
   * that ends up naming a control is that control's label, so it is no longer prose.
   */
  read(html: string): AskPart[] {
    this.walk(parseHtml(html));
    this.flush(false);
    const named = new Set<Prose>();
    // Last first: a group's choices follow it, and a one-option group falls back on its choice's settled label.
    for (const n of this.namings.toReversed()) {
      const own = n.own || (n.id === null ? "" : (this.forLabels.get(n.id) ?? "")) || n.aria;
      const by = own === "" ? (n.lead ?? n.section) : null;
      if (by !== null) {
        named.add(by);
      }
      n.target.label = own || (by?.text ?? "") || n.fallback();
    }
    return this.parts.filter((part) => part.kind !== "prose" || !named.has(part));
  }

  private flush(heading: boolean): void {
    const text = clean(this.ambient);
    this.ambient = "";
    if (text !== "") {
      const prose: Prose = { heading, kind: "prose", text };
      this.parts.push(prose);
      this.lead = prose;
    }
  }

  /**
   * The naming of a new control, group or choice. A control or group takes what precedes it as its lead (once) and
   * its fieldset's legend; a choice is named by its own label alone. A group has no label or id of its own.
   */
  private named(
    target: { label: string },
    el: HtmlElement,
    role: "control" | "group" | "choice",
    fallback: () => string,
  ): void {
    const naming: Naming = {
      aria:
        role === "group"
          ? ""
          : clean(el.getAttribute("aria-label") ?? el.getAttribute("title") ?? ""),
      fallback,
      id: role === "group" ? null : el.getAttribute("id"),
      lead: role === "choice" ? null : this.lead,
      own: "",
      section: role === "choice" ? null : this.section,
      target,
    };
    if (role !== "choice") {
      this.lead = null;
    }
    if (role !== "group") {
      this.label?.names.push(naming);
    }
    this.namings.push(naming);
  }

  private endOption(): void {
    if (this.option !== null && this.select !== null) {
      const text = clean(this.option.raw);
      this.select.choices.push({
        checked: this.option.selected,
        disabled: this.option.disabled,
        label: text,
        value: this.option.value ?? text,
      });
    }
    this.option = null;
  }

  /** A new named control in the form, called by its name's words when nothing else names it. */
  private addControl(control: FieldControl | ChoiceControl, el: HtmlElement): void {
    this.parts.push(control);
    this.named(control, el, "control", () => control.name.replace(/[_-]+/gu, " "));
  }

  private input(el: HtmlElement): void {
    const name = el.getAttribute("name");
    const type = (el.getAttribute("type") ?? "text").toLowerCase();
    if (this.inSelect || NOT_FIELDS[type] || !name) {
      return;
    }
    const value = el.getAttribute("value");
    if (type === "hidden") {
      this.parts.push({ kind: "hidden", name, value: value ?? "" });
      return;
    }
    this.flush(false);
    if (type === "radio" || type === "checkbox") {
      const key = `${type}\u0000${name}`;
      let group = this.groups.get(key);
      if (group === undefined) {
        const fresh = choiceControl(name, "group", type === "checkbox", false);
        this.named(fresh, el, "group", () =>
          fresh.choices.length === 1 ? (fresh.choices[0]?.label ?? name) : name,
        );
        this.groups.set(key, fresh);
        this.parts.push(fresh);
        group = fresh;
      }
      group.required ||= el.hasAttribute("required");
      const choice: Choice = {
        checked: el.hasAttribute("checked"),
        disabled: el.hasAttribute("disabled"),
        label: "",
        value: value ?? "on",
      };
      group.choices.push(choice);
      this.named(choice, el, "choice", () => value ?? name);
      return;
    }
    this.addControl(fieldControl(el, name, FIELD_KINDS[type] ?? "text"), el);
  }

  /** A table, code block, list or picture, kept whole as markdown; it names no control. */
  private rich(text: string, markdown: string | null): void {
    this.flush(false);
    if (markdown !== null && markdown !== "") {
      this.parts.push({ heading: false, kind: "prose", markdown, text: clean(text) });
    }
    this.lead = null;
  }

  /** A `<booldeck>` card: its first paragraph or heading is its question, the rest its detail. */
  private card(el: HtmlElement, name: string): void {
    this.flush(false);
    const head = [...el.children].find((c) => c.localName === "p" || /^h[1-6]$/u.test(c.localName));
    const label = clean(inline(head ?? el)) || name;
    const detail = head === undefined ? [] : [...el.childNodes].filter((n) => n !== head);
    const blocks = detail.flatMap((n) => {
      if (!isElement(n)) {
        const words = clean(n.textContent ?? "");
        return words === "" ? [] : [words];
      }
      if (n.localName === "img") {
        return [imageMarkdown(n) ?? ""];
      }
      if (RICH[n.localName]) {
        return [richMarkdown(n)];
      }
      const imgs = [...n.querySelectorAll("img")].flatMap((img) => imageMarkdown(img) ?? []);
      return [clean(inline(n)), ...imgs];
    });
    this.parts.push({
      detail: blocks.filter((b) => b !== "").join("\n\n"),
      kind: "card",
      label,
      name,
      value: null,
    });
    this.lead = null;
  }

  /** What opening `el` does; the returned callback runs at its end tag, once its children are read. */
  private open(el: HtmlElement, tag: string): (() => void) | null {
    const free = !this.inSelect && this.label === null && this.textarea === null;
    if (free && RICH[tag] && !holdsControl(el)) {
      this.rich(el.textContent ?? "", richMarkdown(el));
      return READ;
    }
    if (free && tag === "img") {
      this.rich(el.getAttribute("alt") ?? "", imageMarkdown(el));
      return READ;
    }
    if (free && tag === "card" && el.getAttribute("name")) {
      this.card(el, el.getAttribute("name") ?? "");
      return READ;
    }
    if (BLOCKS[tag]) {
      if (this.inSelect) {
        return null;
      }
      this.flush(false);
      const heading = /^h[1-6]$/u.test(tag);
      return () => this.flush(heading);
    }
    switch (tag) {
      case "hr":
        this.flush(false);
        return null;
      case "br":
        if (this.label === null) {
          this.ambient += "\n";
        }
        return null;
      case "fieldset":
        return this.openFieldset();
      case "legend":
        return this.openLegend();
      case "label":
        return this.openLabel(el);
      case "input":
        this.input(el);
        return null;
      case "select":
        return this.openSelect(el);
      case "option":
        return this.openOption(el);
      case "textarea":
        return this.openTextarea(el);
      default:
        return null;
    }
  }

  private openFieldset(): () => void {
    this.flush(false);
    this.fieldsetDepth++;
    if (this.fieldsetDepth === 1) {
      this.lead = null;
      this.section = null;
    }
    return () => {
      this.flush(false);
      this.fieldsetDepth--;
      if (this.fieldsetDepth === 0) {
        this.lead = null;
        this.section = null;
      }
    };
  }

  /** The outermost fieldset's first legend titles its section; any other reads as a heading. */
  private openLegend(): () => void {
    this.flush(false);
    if (this.fieldsetDepth !== 1 || this.section !== null) {
      return () => this.flush(true);
    }
    return () => {
      const text = clean(this.ambient);
      this.ambient = "";
      if (text !== "") {
        const legend: Prose = { heading: true, kind: "prose", text };
        this.parts.push(legend);
        this.section = legend;
      }
    };
  }

  private openLabel(el: HtmlElement): () => void {
    const opened: NonNullable<FormReader["label"]> = {
      forId: el.getAttribute("for"),
      names: [],
      raw: "",
    };
    this.label = opened;
    return () => {
      const text = clean(opened.raw);
      if (opened.forId !== null) {
        if (!this.forLabels.has(opened.forId)) {
          this.forLabels.set(opened.forId, text);
        }
      } else if (opened.names.length === 0) {
        this.ambient += opened.raw;
      }
      for (const naming of opened.names) {
        naming.own = text;
      }
      this.label = null;
    };
  }

  /** A single select with no option chosen shows its first enabled one: chosen, but flagged as no answer yet. */
  private openSelect(el: HtmlElement): () => void {
    const name = el.getAttribute("name");
    this.inSelect = true;
    this.flush(false);
    const control = name
      ? choiceControl(name, "select", el.hasAttribute("multiple"), el.hasAttribute("required"))
      : null;
    if (control !== null) {
      this.addControl(control, el);
    }
    this.select = control;
    return () => {
      this.endOption();
      if (control !== null && !control.multi && !control.choices.some((c) => c.checked)) {
        const first = control.choices.find((c) => !c.disabled);
        if (first !== undefined) {
          first.checked = true;
          control.preset = first.value !== "";
        }
      }
      this.select = null;
      this.inSelect = false;
    };
  }

  private openOption(el: HtmlElement): (() => void) | null {
    if (!this.inSelect) {
      return null;
    }
    this.endOption();
    const opened = {
      disabled: el.hasAttribute("disabled"),
      raw: "",
      selected: el.hasAttribute("selected"),
      value: el.getAttribute("value"),
    };
    this.option = opened;
    return () => {
      if (this.option === opened) {
        this.endOption();
      }
    };
  }

  private openTextarea(el: HtmlElement): () => void {
    const name = el.getAttribute("name");
    this.flush(false);
    const field = name ? fieldControl(el, name, "textarea") : null;
    if (field !== null) {
      this.addControl(field, el);
    }
    const opened = { field, raw: "" };
    this.textarea = opened;
    return () => {
      // The HTML parser already dropped the newline right after `<textarea>`, as the agent does.
      if (opened.field !== null) {
        opened.field.value = opened.raw;
      }
      this.textarea = null;
    };
  }

  private text(data: string): void {
    if (this.option !== null) {
      this.option.raw += data;
    } else if (this.textarea !== null) {
      this.textarea.raw += data;
    } else if (this.inSelect) {
      // Text between a select's options is no option's: the agent drops it.
    } else if (this.label === null) {
      this.ambient += data;
    } else {
      this.label.raw += data;
    }
  }

  private walk(node: HtmlNode): void {
    if (isText(node)) {
      this.text(node.textContent ?? "");
      return;
    }
    if (!isElement(node)) {
      return;
    }
    const tag = node.localName;
    if (SKIPPED[tag]) {
      return;
    }
    const end = this.open(node, tag);
    if (end === READ) {
      return;
    }
    for (const child of node.childNodes) {
      this.walk(child);
    }
    end?.();
  }
}

/** The values a choice sends: its checked options that are not disabled, in option order, then its "Other" words. */
function chosen(c: ChoiceControl): string[] {
  const values = c.choices.flatMap((choice) =>
    choice.checked && !choice.disabled ? [choice.value] : [],
  );
  const other = c.other?.checked === true ? c.other.text.trim() : "";
  return other === "" ? values : [...values, other];
}

/** True when `c`'s reply is an array: the agent's rule, every option counted, disabled ones too. */
function sendsArray(c: ChoiceControl): boolean {
  return c.multi && c.choices.length > 1;
}

/** A number field's bounds in words, or null when it states none. */
export function bounds(control: FieldControl): string | null {
  const { min, max } = control;
  if (min !== null && max !== null) {
    return parseFormText("fromTo", { max, min });
  }
  if (min !== null) {
    return parseFormText("orMore", { min });
  }
  return max === null ? null : parseFormText("orLess", { max });
}

/**
 * Why `control`'s current value would fail the ask, or null when it passes; drawn under the control, so it never
 * repeats the label. A single select left on its empty-valued placeholder option is unanswered, as in a browser.
 */
export function invalid(control: FormControl): string | null {
  switch (control.kind) {
    case "hidden":
    case "card":
      return null;
    case "choice": {
      if (control.other?.checked === true && control.other.text.trim() === "") {
        return parseFormText("other");
      }
      const placeholder = control.source === "select" && !control.multi;
      const answered = chosen(control).filter((value) => !placeholder || value !== "");
      if (!control.required || answered.length > 0) {
        return null;
      }
      return parseFormText(sendsArray(control) ? "chooseSome" : "chooseOne");
    }
    default: {
      const value = control.value;
      if (value.trim() === "") {
        return control.required ? parseFormText("required") : null;
      }
      if (control.kind === "number") {
        const n = Number(value);
        if (!Number.isFinite(n)) {
          return parseFormText("enterNumber");
        }
        if (
          (control.min !== null && n < control.min) ||
          (control.max !== null && n > control.max)
        ) {
          return `${bounds(control)}.`;
        }
      }
      if (control.minlength !== null && value.length < control.minlength) {
        return parseFormText("atLeast", { n: control.minlength });
      }
      if (control.maxlength !== null && value.length > control.maxlength) {
        return parseFormText("atMost", { n: control.maxlength });
      }
      if (control.kind === "email" && !/^[^\s@]+@[^\s@]+$/u.test(value)) {
        return parseFormText("enterEmail");
      }
      if (control.kind === "url" && !URL.canParse(value)) {
        return parseFormText("enterUrl");
      }
      if (control.pattern !== null) {
        let pattern: RegExp | null = null;
        try {
          pattern = new RegExp(`^(?:${control.pattern})$`, "v");
        } catch {
          // a pattern the agent cannot compile, the agent ignores
        }
        if (pattern !== null && !pattern.test(value)) {
          return parseFormText("noPattern");
        }
      }
      return null;
    }
  }
}

/** The form's values as the agent reads a reply: a choice's shape by its own rule, an empty choice omitted. */
export function formData(controls: readonly FormControl[]): AskReply {
  const data: AskReply = {};
  for (const c of controls) {
    if (c.kind === "card") {
      if (c.value !== null) {
        data[c.name] = c.value;
      }
    } else if (c.kind === "choice") {
      const values = chosen(c);
      if (sendsArray(c)) {
        data[c.name] = values;
      } else if (values[0] !== undefined) {
        data[c.name] = values[0];
      }
    } else if (c.kind === "number") {
      if (c.value.trim() !== "") {
        data[c.name] = Number(c.value);
      }
    } else {
      data[c.name] = c.value;
    }
  }
  return data;
}

/** What a choice answers in words: its checked options' labels, then its "Other" words quoted. */
function chosenLabels(c: ChoiceControl): string[] {
  const placeholder = c.source === "select" && !c.multi;
  const labels = c.choices.flatMap((choice) =>
    choice.checked && !choice.disabled && !(placeholder && choice.value === "")
      ? [choice.label || choice.value]
      : [],
  );
  const other = c.other?.checked === true ? c.other.text.trim() : "";
  return other === "" ? labels : [...labels, `“${clean(other)}”`];
}

/**
 * The answers as the user read them, one line per answered question (`- <question>: <answer>`): what the session reads
 * above the form data, so it never has to map values back to labels. An unanswered or skipped question is left out.
 */
export function answerLines(parts: readonly AskPart[]): string {
  const lines: string[] = [];
  for (const part of parts) {
    let answer = "";
    switch (part.kind) {
      case "prose":
      case "hidden":
        continue;
      case "card":
        // i18n-ignore: the session reads its answers in English
        answer = part.value === null ? "" : part.value ? "Yes" : "No";
        break;
      case "choice":
        answer = chosenLabels(part).join(", ");
        break;
      default:
        answer = clean(part.value);
    }
    if (answer !== "") {
      lines.push(`- ${part.label}: ${answer}`);
    }
  }
  return lines.join("\n");
}

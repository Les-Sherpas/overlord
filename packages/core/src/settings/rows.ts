/**
 * The settings page's rows as text, with no state and no drawing: what a row shows, its description, the text search
 * reads, how a section splits into groups, and what a sealed secret says about who reads it.
 */
import type { SettingRow } from "@overlord/api/client/types.gen";
import { NO_VOCAB, type Vocab } from "@overlord/api/vocab";
import { modelName } from "../models";
import { capitalise } from "../text";
import { msOf } from "../time";
import { word } from "../vocab";
import { accessWords } from "./access";
import { editable } from "./control";
import { rowsText } from "./rows.i18n";

type Sealed = NonNullable<SettingRow["sealed"]>;
type Use = Sealed["usedBy"][number];

/** Said once above the Secrets section rather than on every secret. */
export function refsUnknown(): string {
  return rowsText("refsUnknown");
}

/** A switch's state: its toggle, else its value. */
export function switchOn(row: SettingRow): boolean {
  return row.toggle ? row.toggle.enabled : row.value === "on";
}

/** The label of `value` among a submenu's options, else the value itself. */
function optionLabel(row: SettingRow, value: string): string {
  const c = row.control;
  return c.k === "submenu" ? (c.options.find((o) => o.value === value)?.label ?? value) : value;
}

/**
 * The value in the row's own words: `set`/`unset` for a sealed secret, `hidden` for another secret, a switch's
 * `on`/`off`, an option's label, `—` for empty.
 */
export function displayValue(row: SettingRow): string {
  if (row.sealed) {
    return rowsText(row.value === null ? "unset" : "set");
  }
  if (row.secret || row.value === null) {
    return rowsText("hidden");
  }
  if (row.control.k === "switch") {
    return rowsText(switchOn(row) ? "on" : "off");
  }
  if (row.control.k === "prompt") {
    return rowsText(row.changed ? "overridden" : "default");
  }
  const shown = optionLabel(row, row.value);
  return shown === "" ? "—" : shown;
}

/** `value` as the row would show it once written: what a confirmation names. */
export function worded(row: SettingRow, value: string): string {
  if (row.control.k === "switch") {
    return rowsText(value === "on" ? "on" : "off");
  }
  const shown = optionLabel(row, value);
  return shown === "" ? "—" : shown;
}

/**
 * The default as the row's control names it: `On`/`Off`, an option's label, a prompt's
 * shipped text by name (it is pages long), else the text.
 */
export function defaultLabel(row: SettingRow): string {
  const value = row.default ?? "";
  if (row.control.k === "prompt") {
    return rowsText("shippedDefault");
  }
  if (row.control.k === "switch") {
    return rowsText(value === "on" ? "onCapital" : "offCapital");
  }
  if (row.control.k === "access" && value === "") {
    return accessWords(row.control.kind).every;
  }
  const shown = optionLabel(row, value);
  return shown === "" ? rowsText("none") : shown;
}

/**
 * A leading word that keeps its case: a lowercase product name (`overlordd`, `ntfy`), or a code-like token (`w1`,
 * `mcp.json`, `$VAR`).
 */
const KEEP_CASE =
  /^(?:workspace|overlordd|mimic|ntfy|gh|git|op|uvx|[^\s,;:]*[\d./_$@][^\s,;:]*)(?=\s|$|[,;:])/u;

/** `text` with its first letter capitalised, unless it starts with a name or token that keeps its case. */
function capitalised(text: string): string {
  return KEEP_CASE.test(text) ? text : capitalise(text);
}

/** A sentence starts with a capital and ends in punctuation: the parts of a description join with one space. */
function sentence(text: string): string {
  const t = capitalised(text.trim());
  return t === "" || /[.!?:]$/u.test(t) ? t : `${t}.`;
}

/** What the environment variable does to the row, or nothing: a detail, not the description. */
export function envNote(row: SettingRow): string {
  if (!row.env) {
    return "";
  }
  return rowsText("envNote", { env: `$${row.env.name}` });
}

/** A vocabulary term's row: its value is one word, or `one|many`. */
export function isVocab(row: SettingRow): boolean {
  return row.id.startsWith(VOCAB) && row.control.k === "text";
}

/**
 * The row's description: the note, then the default when the row differs from it. Whether a change applies live or at
 * a restart is the row's badge, not a sentence here; the environment variable in play is a detail. A secret's note is
 * left out (its readers line says who reads it), and so is a term's syntax note (its two fields say it).
 */
export function description(row: SettingRow): string {
  const parts = [
    row.sealed !== undefined || isVocab(row) ? "" : sentence(row.note),
    row.changed && row.control.k !== "prompt"
      ? rowsText("defaultIs", { label: defaultLabel(row) })
      : "",
  ];
  return parts.filter((p) => p !== "").join(" ");
}

/** A warning as the row shows it: a sentence. */
export function warningText(row: SettingRow): string {
  return row.warning === undefined ? "" : sentence(row.warning);
}

/**
 * Whether a row's warning is a callout. A prompt row's is not: it says the shipped default moved under the override,
 * a state its control says in plain text. Every other warning is callout-level by the daemon's contract
 * (`Setting::warning`).
 */
export function warningIsCallout(row: SettingRow): boolean {
  return row.control.k !== "prompt";
}

/** The values a cycle or a submenu offers, as text search reads them. */
function choices(row: SettingRow): string {
  const c = row.control;
  if (c.k === "enum") {
    return c.values.join(" ");
  }
  if (c.k === "submenu") {
    return c.options.map((o) => `${o.value} ${o.label}`).join(" ");
  }
  return "";
}

/**
 * The text search reads: label, id, shown value, description, warning, and the
 * values a cycle or a submenu offers.
 */
export function filterText(row: SettingRow): string {
  return [
    row.label,
    plainRow(row).label,
    row.id,
    displayValue(row),
    row.note,
    row.warning ?? "",
    choices(row),
  ]
    .join(" ")
    .replace(/\s+/gu, " ")
    .trim();
}

/** A row as a group draws it: the row (its label the accessible name), and the shorter label shown inside the group. */
export type Shown = { readonly row: SettingRow; readonly label?: string };

/** Part of a section under its own small heading (or none); `fold` parts start closed unless a row in them changed. */
export type Part = {
  readonly title: string | null;
  readonly shown: readonly Shown[];
  readonly fold: boolean;
};

/** A section's name: what its rows' `section` holds. */
export type Section = SettingRow["section"];

/** The section of what is set per role (its prompt stack, its access, its model): the page draws it role by role. */
// i18n-ignore: overlordd's section key, never shown
export const ROLES_SECTION = "Roles";
/** The section where the page also draws the agent dir's MCP servers and skills, omp's plugins and marketplaces. */
// i18n-ignore: overlordd's section key, never shown
export const INTEGRATIONS = "Integrations";
/** The Roles part of a role part's override the parser refuses: drawn above the roles, not as a list of its own. */
// i18n-ignore: overlordd's part key, compared, never shown
export const OVERRIDES_PART = "Overrides to fix";

/**
 * A section: its name, its parts, a note said once above it, and whether every editable row asks to be confirmed
 * (said in the note, so no row repeats it).
 */
export type Group = {
  readonly section: Section;
  readonly parts: readonly Part[];
  readonly note: string | null;
  readonly allAsk: boolean;
};

/** A section's visible rows (only the changed ones when `changedOnly`) as one group, in the order they come. */
export function sectionGroup(
  section: Section,
  rows: readonly SettingRow[],
  changedOnly = false,
): Group {
  const inGroup = rows.filter(
    (r) => r.visible && r.section === section && (!changedOnly || r.changed),
  );
  const unknownRefs = inGroup.some((r) => r.sealed !== undefined && !r.sealed.refs);
  const writable = inGroup.filter(editable);
  const allAsk = writable.length > 1 && writable.every((r) => r.direct === true);
  const notes = [unknownRefs ? refsUnknown() : "", allAsk ? rowsText("allAsk") : ""].filter(
    (n) => n !== "",
  );
  return {
    allAsk,
    note: notes.length === 0 ? null : notes.join(" "),
    parts: partsOf(section, inGroup),
    section,
  };
}

/** The workspace's words as its Vocabulary rows hold them (`one` or `one|many`); none when no term row is read. */
export function rowsVocab(rows: readonly SettingRow[]): Vocab {
  return Object.fromEntries(
    rows
      .filter((row) => isVocab(row) && row.value !== null && row.value !== "")
      .map((row) => {
        const { one, many } = termWords(row.value ?? "");
        return [row.id.slice(VOCAB.length), { many: many === "" ? `${one}s` : many, one }];
      }),
  );
}

/**
 * Whether a reader that runs now goes without the secret: it is not stored and an active reader names it. A server
 * given the whole scope asks for no name, so it makes nothing needed.
 */
export function needed(sealed: Sealed): boolean {
  return !sealed.stored && sealed.usedBy.some((u) => u.active);
}

/**
 * A section's rows under their small headings: terms by kind in Vocabulary; elsewhere each row under its `part`, a
 * secret under its scope, the untitled rows first and the titles where they first appear, then the timers and limits
 * folded under Advanced.
 */
export function partsOf(section: Section, rows: readonly SettingRow[]): Part[] {
  if (section === VOCABULARY) {
    return bucket(
      rows,
      (row) => {
        const { title, label } = vocabPlace(row);
        return { shown: { label, row: plainRow(row) }, title };
      },
      true,
      [rowsText("words"), rowsText("roles"), ...new Set(vocabKinds().map(([, title]) => title))],
    );
  }
  const advanced = rows.filter((row) => row.advanced === true);
  return [
    ...bucket(
      rows.filter((row) => row.advanced !== true),
      (row) => ({
        shown: { row },
        title: row.part ?? (row.sealed ? scopeName(row.sealed.scope) : null),
      }),
      false,
      [null],
    ),
    ...(advanced.length === 0
      ? []
      : [{ fold: true, shown: advanced.map((row) => ({ row })), title: rowsText("advanced") }]),
  ];
}

/** Rows under titles, the titles of `order` first, then each other title where it first appears. */
function bucket(
  rows: readonly SettingRow[],
  place: (row: SettingRow) => { readonly title: string | null; readonly shown: Shown },
  fold: boolean,
  order: readonly (string | null)[],
): Part[] {
  const parts = new Map<string | null, Shown[]>(order.map((t) => [t, []]));
  for (const row of rows) {
    const { title, shown } = place(row);
    const list = parts.get(title) ?? [];
    list.push(shown);
    parts.set(title, list);
  }
  return [...parts]
    .filter(([, shown]) => shown.length > 0)
    .map(([title, shown]) => ({ fold, shown, title }));
}

/** A secret's scope as the page names it. */
export function scopeName(scope: Sealed["scope"]): string {
  return rowsText(scope === "perso" ? "personal" : "work");
}

const VOCAB = "vocab.";

/** The kinds of term, in the order the Vocabulary section draws them after the plain words and the roles. */
function vocabKinds(): readonly (readonly [prefix: string, title: string])[] {
  const ticket = word(NO_VOCAB, "ticket", { sentence: true });
  const todo = word(NO_VOCAB, "todo", { sentence: true });
  const times = rowsText("times");
  return [
    ["state.ticket.", rowsText("kindStates", { term: ticket })],
    ["state.live.", rowsText("agentStates")],
    ["state.todo.", rowsText("kindStates", { term: todo })],
    ["menu.todo.", rowsText("kindMenu", { term: todo })],
    ["alert.", rowsText("alerts")],
    ["group.", rowsText("panelGroups")],
    ["when.", times],
    ["time.", times],
    ["now.", times],
  ];
}
// i18n-ignore: overlordd's section key, never shown
const VOCABULARY = "Vocabulary";
/** The workspace's own name: the row whose empty value the page words as the project. */
export const WORKSPACE_NAME = "workspace.name";
/** The row the Mimic card follows: it shows beside Mimic's address. */
export const MIMIC_URL = "mimic.url";

/** A term id's last part as a label: `pane-gone` → `Pane gone`. */
function termLabel(part: string): string {
  return capitalised(part.replaceAll("-", " "));
}

/** A term's kind and its label inside that kind; `plain` for a plain word, which has no kind. */
function vocabPlace(row: SettingRow): {
  readonly title: string;
  readonly label: string;
  readonly plain?: true;
} {
  const term = row.id.slice(VOCAB.length);
  const role = /^role\.(.+?)(\.short)?$/u.exec(term);
  if (role !== null) {
    const name = termLabel(role[1] ?? term);
    return {
      label: role[2] === undefined ? name : rowsText("shortForm", { name }),
      title: rowsText("roles"),
    };
  }
  const kind = vocabKinds().find(([prefix]) => term.startsWith(prefix));
  if (kind !== undefined) {
    return { label: termLabel(term.slice(kind[0].length)), title: kind[1] };
  }
  return { label: termLabel(term), plain: true, title: rowsText("words") };
}

/** A term's row with a label a person reads (`Ticket states · Queued`) in place of its id; any other row as given. */
export function plainRow(row: SettingRow): SettingRow {
  if (!isVocab(row)) {
    return row;
  }
  const { title, label, plain } = vocabPlace(row);
  return { ...row, label: plain ? label : `${title} · ${label}` };
}

/** A term's stored text as its two words: one, and several, empty when not stored (the word and an `s`). */
export function termWords(text: string): { readonly one: string; readonly many: string } {
  const [one = "", many = ""] = text.split("|").map((part) => part.trim());
  return { many, one };
}

/** Two words as a term's stored text: `one`, or `one|many` when the plural is not the word and an `s`. */
export function termText(one: string, many: string): string {
  const o = one.trim();
  const m = many.trim();
  return m === "" || m === `${o}s` ? o : `${o}|${m}`;
}

export function mask(hint: string | null): string {
  return hint === null ? "••••••••" : `••••${hint}`;
}

/** When a change reaches one reader. */
function when(use: Use): string {
  switch (use.via) {
    case "header":
      return rowsText("whenHeader");
    case "env":
      return rowsText("whenEnv");
    case "oauth":
      return rowsText("whenOauth");
    default:
      return rowsText(use.applies === "live" ? "whenLive" : "whenRestart");
  }
}

/** Who reads it and when a new value reaches them: what the value dialog says. */
export function landing(sealed: Sealed): string {
  const parts = sealed.usedBy.map((use) =>
    rowsText("readsIt", { consumer: use.consumer, when: when(use) }),
  );
  if (sealed.scopeWide.length > 0) {
    parts.push(rowsText("readsScopeWide", { names: sealed.scopeWide.join(", ") }));
  }
  const said =
    parts.length > 0 ? `${capitalised(parts.join(" · "))}.` : rowsText("nothingReadsYet");
  return sealed.refs ? said : `${said} ${refsUnknown()}`;
}

/** What goes without it: the delete dialog's warning. */
export function loses(sealed: Sealed): string {
  const parts = sealed.usedBy.map((use) =>
    rowsText(use.via === "header" ? "losesHeader" : "losesIt", {
      consumer: use.consumer,
      when: when(use),
    }),
  );
  if (sealed.scopeWide.length > 0) {
    parts.push(rowsText("losesScopeWide", { names: sealed.scopeWide.join(", ") }));
  }
  if (parts.length > 0) {
    return `${capitalised(parts.join(rowsText("semicolon")))}.`;
  }
  return sealed.refs ? rowsText("nothingReadsDot") : refsUnknown();
}

/** How a reader takes the secret, in words. */
function how(use: Use): string {
  switch (use.via) {
    case "header":
      return rowsText("howHeader");
    case "env":
      return rowsText("howEnv");
    case "oauth":
      return rowsText("howOauth");
    default:
      return "";
  }
}

/**
 * Who reads the secret: each reader with how, then the scope-wide env. Whether MCP servers read it is said once
 * above the section, not here.
 */
export function readers(sealed: Sealed): string {
  const named = sealed.usedBy.map((use) =>
    [use.consumer, how(use), use.active ? "" : rowsText("offParen")]
      .filter((p) => p !== "")
      .join(" "),
  );
  const names = sealed.scopeWide.join(", ");
  const parts = [
    named.length > 0 ? rowsText("usedBy", { named: named.join(" · ") }) : "",
    named.length === 0 && sealed.refs ? rowsText("nothingReads") : "",
    sealed.scopeWide.length > 0
      ? rowsText(named.length > 0 ? "envOfAlso" : "envOf", { names })
      : "",
  ];
  return capitalised(parts.filter((p) => p !== "").join(" · "));
}

/** `2026-11-23`, local time, from a stamp in seconds. */
function day(ts: number): string {
  const at = new Date(msOf(ts));
  const pad = (n: number): string => String(n).padStart(2, "0");
  return `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}`;
}

/** When the secret was set, rotated and last read, by day; nothing while it is not stored (its badge says so). */
export function history(sealed: Sealed): string {
  if (!sealed.stored || sealed.setTs === null) {
    return "";
  }
  const by = sealed.rotatedBy;
  const rotated = sealed.rotatedTs !== null && sealed.rotatedTs > sealed.setTs;
  const set = day(sealed.setTs);
  const changes = rotated
    ? [
        rowsText("setOn", { day: set }),
        rowsText(by === null ? "rotatedOn" : "rotatedOnBy", {
          by: by ?? "",
          day: day(sealed.rotatedTs ?? sealed.setTs),
        }),
      ]
    : [rowsText(by === null ? "setOn" : "setOnBy", { by: by ?? "", day: set })];
  const read =
    sealed.lastReadTs === null
      ? rowsText("neverRead")
      : rowsText("readOn", { day: day(sealed.lastReadTs) });
  return capitalised([...changes, read].join(" · "));
}

/** Model rows with a default of their own, not the main session's: the fallback, and the model that orders commands. */
const OWN_DEFAULT: Readonly<Record<string, true>> = {
  "footprint.model": true,
  "model.fallback": true,
};

/**
 * What a model row runs on while it holds no model of its own, in one sentence: the main session's model, named
 * (`main`, what a new main session starts on; empty when that is the agent's default). Null for a row that is no model
 * row or that has a default of its own, which its field shows.
 */
export function inheritance(row: SettingRow, main: string, vocab: Vocab): string | null {
  if (row.control.k !== "model" || OWN_DEFAULT[row.id] === true) {
    return null;
  }
  return rowsText("usesMainModel", {
    mainSession: word(vocab, "main-session"),
    model: main === "" ? rowsText("agentDefault") : modelName(main),
  });
}

/**
 * Whether a model row holds no model of its own: empty, or the very model it falls back to (the server fills an
 * session's row with the main session's model when it has none).
 */
export function inherits(row: SettingRow): boolean {
  const value = row.value ?? "";
  return value === "" || (row.default !== undefined && !row.changed && value === row.default);
}

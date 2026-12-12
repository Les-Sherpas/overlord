/**
 * The settings page's rows as text, with no state and no drawing: what a row shows, its description, the text search
 * reads, how a section splits into groups, and what a sealed secret says about who reads it.
 */
import type { SettingRow, SettingsTab } from "@overlord/api/client/types.gen";
import { NO_VOCAB, type Vocab } from "@overlord/api/vocab";
import { modelName } from "../models";
import { capitalise } from "../text";
import { msOf } from "../time";
import { word } from "../vocab";
import { accessRowOf, accessWords, roleTitle } from "./access";
import { editable } from "./control";

type Sealed = NonNullable<SettingRow["sealed"]>;
type Use = Sealed["usedBy"][number];

/** Said once above the Secrets section rather than on every secret. */
export const REFS_UNKNOWN = "Which MCP servers read these secrets is unknown.";

/** Said once above a section whose every editable row asks before it writes, in place of a badge on each row. */
const ALL_ASK = "Every change here asks you to confirm before it applies.";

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
    return row.value ?? "unset";
  }
  if (row.secret || row.value === null) {
    return "hidden";
  }
  if (row.control.k === "switch") {
    return switchOn(row) ? "on" : "off";
  }
  if (row.control.k === "prompt") {
    return row.changed ? "overridden" : "default";
  }
  const shown = optionLabel(row, row.value);
  return shown === "" ? "—" : shown;
}

/** `value` as the row would show it once written: what a confirmation names. */
export function worded(row: SettingRow, value: string): string {
  if (row.control.k === "switch") {
    return value;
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
    return "the shipped default";
  }
  if (row.control.k === "switch") {
    return value === "on" ? "On" : "Off";
  }
  if (row.control.k === "access" && value === "") {
    return `every ${accessWords(row.control.kind).one}`;
  }
  const shown = optionLabel(row, value);
  return shown === "" ? "none" : shown;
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
  return `While this is empty, $${row.env.name} applies.`;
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
    row.changed && row.control.k !== "prompt" ? `Default: ${defaultLabel(row)}.` : "",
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

/** A sealed row's rank in its section: the key first, then perso, then work. */
function secretRank(row: SettingRow): number {
  if (row.key) {
    return 0;
  }
  return row.sealed?.scope === "work" ? 2 : 1;
}

/** The Secrets section's rows in the order drawn: the key, then perso, then work, each by name. */
function secretOrder(rows: readonly SettingRow[]): SettingRow[] {
  return [...rows].sort((a, b) => secretRank(a) - secretRank(b) || a.label.localeCompare(b.label));
}

/** A row as a group draws it: the row (its label the accessible name), and the shorter label shown inside the group. */
export type Shown = { readonly row: SettingRow; readonly label?: string };

/** Part of a section under its own small heading (or none); `fold` parts start closed unless a row in them changed. */
export type Part = {
  readonly title: string | null;
  readonly shown: readonly Shown[];
  readonly fold: boolean;
};

/** The sections that hold no row: the page draws the agent dir's MCP servers and skills there. */
export const MCP_SERVERS = "MCP servers";
export const SKILLS = "Skills";
/** The section of omp's plugins, which the page draws (`/api/plugins`). */
export const PLUGINS = "Plugins";
/** The section of omp's marketplaces, which the page draws (`/api/plugins/marketplaces`). */
export const MARKETPLACES = "Marketplaces";

/** The sections that hold no row: the page draws each of them itself. */
const DRAWN_SECTIONS: ReadonlySet<string> = new Set([MCP_SERVERS, SKILLS, PLUGINS, MARKETPLACES]);

/** The section of each role's MCP servers and skills: its rows are chips, and the page summarises them. */
export const ROLE_ACCESS = "Role access";

/**
 * A section of a tab: its heading, its parts, a note said once above it, and whether every editable row asks to be
 * confirmed (said in the note, so no row repeats it).
 */
export type Group = {
  readonly section: string;
  readonly parts: readonly Part[];
  readonly note: string | null;
  readonly allAsk: boolean;
};

/** A tab's visible rows (only the changed ones when `changedOnly`), section by section in the tab's order. */
export function tabGroups(
  tab: SettingsTab,
  rows: readonly SettingRow[],
  changedOnly = false,
): Group[] {
  const vocab = rowsVocab(rows);
  return tab.groups.flatMap((section) => {
    const inGroup = rows.filter(
      (r) => r.visible && r.section === section && (!changedOnly || r.changed),
    );
    if (inGroup.length === 0) {
      return DRAWN_SECTIONS.has(section) && !changedOnly
        ? [{ allAsk: false, note: null, parts: [], section }]
        : [];
    }
    const unknownRefs = inGroup.some((r) => r.sealed !== undefined && !r.sealed.refs);
    const writable = inGroup.filter(editable);
    const allAsk = writable.length > 1 && writable.every((r) => r.direct === true);
    const notes = [unknownRefs ? REFS_UNKNOWN : "", allAsk ? ALL_ASK : ""].filter((n) => n !== "");
    return [
      {
        allAsk,
        note: notes.length === 0 ? null : notes.join(" "),
        parts: partsOf(section, inGroup, vocab),
        section,
      },
    ];
  });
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
 * A section's rows split where they have a natural grouping: secrets by scope, merge rows by repo, terms by kind, and
 * the roles and models by what they set.
 */
export function partsOf(
  section: string,
  rows: readonly SettingRow[],
  vocab: Vocab = NO_VOCAB,
): Part[] {
  if (section === "Secrets") {
    return bucket(
      secretOrder(rows),
      (row) => ({ shown: { row }, title: row.sealed ? scopeName(row.sealed.scope) : null }),
      false,
      [null],
    );
  }
  if (section === MODELS) {
    return bucket(
      rows,
      (row) => ({ shown: { row }, title: PROVIDER_ROWS[row.id] === true ? PROVIDERS : null }),
      false,
      [null, PROVIDERS],
    );
  }
  if (section === ROLES) {
    const workspace = word(vocab, "workspace", { sentence: true });
    const reviewers = word(vocab, "reviewer", { many: true, sentence: true });
    return bucket(
      rows,
      (row) => ({
        shown: { row },
        title:
          row.id === WORKSPACE_NAME ? workspace : row.id.startsWith(REVIEWERS) ? reviewers : null,
      }),
      false,
      [workspace, reviewers],
    );
  }
  if (section === ROLE_ACCESS) {
    return bucket(
      rows,
      (row) => {
        const found = accessRowOf(row);
        return {
          shown: {
            label: found === null ? row.label : capitalise(accessWords(found.kind).many),
            row,
          },
          title: roleTitle(row.label),
        };
      },
      false,
      [],
    );
  }
  if (rows.every(isVocab)) {
    return bucket(
      rows,
      (row) => {
        const { title, label } = vocabPlace(row);
        return { shown: { label, row: plainRow(row) }, title };
      },
      true,
      [WORDS, ROLES, ...new Set(VOCAB_KINDS.map(([, title]) => title))],
    );
  }
  return [{ fold: false, shown: rows.map((row) => ({ row })), title: null }];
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

const SCOPES: Readonly<Record<Sealed["scope"], string>> = { perso: "Personal", work: "Work" };

/** A secret's scope as the page names it. */
export function scopeName(scope: Sealed["scope"]): string {
  return SCOPES[scope];
}

const VOCAB = "vocab.";

/** The kinds of term, in the order the Vocabulary section draws them after the plain words and the roles. */
const VOCAB_KINDS: readonly (readonly [prefix: string, title: string])[] = [
  ["state.ticket.", `${word(NO_VOCAB, "ticket", { sentence: true })} states`],
  ["state.live.", "Agent states"],
  ["state.todo.", `${word(NO_VOCAB, "todo", { sentence: true })} states`],
  ["menu.todo.", `${word(NO_VOCAB, "todo", { sentence: true })} menu`],
  ["alert.", "Alerts"],
  ["group.", "Panel groups"],
  ["when.", "Times"],
  ["time.", "Times"],
  ["now.", "Times"],
];
const WORDS = "Words";
const ROLES = "Roles";
/** The workspace's own name: the first row of the Roles section. */
export const WORKSPACE_NAME = "workspace.name";
/** The row the Mimic card follows: it shows beside Mimic's address. */
export const MIMIC_URL = "mimic.url";
const REVIEWERS = "reviewers.";
const MODELS = "Models";
const PROVIDERS = "Providers";

/** The Models rows about the providers rather than who runs on what: Mimic, the fallback and the rate-limit watch. */
const PROVIDER_ROWS: Readonly<Record<string, true>> = {
  "anthropic429.cooldown_minutes": true,
  "anthropic429.mimic": true,
  "mimic.key": true,
  "mimic.url": true,
  "model.fallback": true,
};

/** A term id's last part as a label: `pane-gone` → `Pane gone`. */
function termLabel(part: string): string {
  return capitalised(part.replaceAll("-", " "));
}

/** A term's kind and its label inside that kind. */
function vocabPlace(row: SettingRow): { readonly title: string; readonly label: string } {
  const term = row.id.slice(VOCAB.length);
  const role = /^role\.(.+?)(\.short)?$/u.exec(term);
  if (role !== null) {
    const name = termLabel(role[1] ?? term);
    return { label: role[2] === undefined ? name : `${name}, short form`, title: ROLES };
  }
  const kind = VOCAB_KINDS.find(([prefix]) => term.startsWith(prefix));
  if (kind !== undefined) {
    return { label: termLabel(term.slice(kind[0].length)), title: kind[1] };
  }
  return { label: termLabel(term), title: WORDS };
}

/** A term's row with a label a person reads (`Ticket states · Queued`) in place of its id; any other row as given. */
export function plainRow(row: SettingRow): SettingRow {
  if (!isVocab(row)) {
    return row;
  }
  const { title, label } = vocabPlace(row);
  return { ...row, label: title === WORDS ? label : `${title} · ${label}` };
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
      return "at its next connect";
    case "env":
      return "at its next start";
    case "oauth":
      return "when the MCP config is written again";
    default:
      return use.applies === "live" ? "at its next use" : "at its next restart";
  }
}

/** Who reads it and when a new value reaches them: what the value dialog says. */
export function landing(sealed: Sealed): string {
  const parts = sealed.usedBy.map((use) => `${use.consumer} reads it ${when(use)}`);
  if (sealed.scopeWide.length > 0) {
    parts.push(`${sealed.scopeWide.join(", ")} at their next start (whole scope)`);
  }
  const said = parts.length > 0 ? `${capitalised(parts.join(" · "))}.` : "Nothing reads it yet.";
  return sealed.refs ? said : `${said} ${REFS_UNKNOWN}`;
}

/** What goes without it: the delete dialog's warning. */
export function loses(sealed: Sealed): string {
  const parts = sealed.usedBy.map(
    (use) => `${use.consumer} loses ${use.via === "header" ? "its header" : "it"} ${when(use)}`,
  );
  if (sealed.scopeWide.length > 0) {
    parts.push(`${sealed.scopeWide.join(", ")} lose it from their env at their next start`);
  }
  if (parts.length > 0) {
    return `${capitalised(parts.join("; "))}.`;
  }
  return sealed.refs ? "Nothing reads it." : REFS_UNKNOWN;
}

/** How a reader takes the secret, in words. */
function how(use: Use): string {
  switch (use.via) {
    case "header":
      return "as a request header";
    case "env":
      return "in its environment";
    case "oauth":
      return "to sign in";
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
    [use.consumer, how(use), use.active ? "" : "(off)"].filter((p) => p !== "").join(" "),
  );
  const also = named.length > 0 ? "also " : "";
  const parts = [
    named.length > 0 ? `Used by ${named.join(" · ")}` : "",
    named.length === 0 && sealed.refs ? "Nothing reads it" : "",
    sealed.scopeWide.length > 0
      ? `${also}in the environment of ${sealed.scopeWide.join(", ")} (whole scope)`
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
  const by = sealed.rotatedBy === null ? "" : ` by ${sealed.rotatedBy}`;
  const rotated = sealed.rotatedTs !== null && sealed.rotatedTs > sealed.setTs;
  const changes = rotated
    ? [`set ${day(sealed.setTs)}`, `rotated ${day(sealed.rotatedTs ?? sealed.setTs)}${by}`]
    : [`set ${day(sealed.setTs)}${by}`];
  const read = sealed.lastReadTs === null ? "never read" : `read ${day(sealed.lastReadTs)}`;
  return capitalised([...changes, read].join(" · "));
}

/** The main session's model row: the workspace default every other session's model row falls back to. */
export const MAIN_MODEL = "workspace.model";
/** Model rows with a default of their own, not the main session's: the fallback, and the model that orders commands. */
const OWN_DEFAULT: Readonly<Record<string, true>> = {
  "footprint.model": true,
  "model.fallback": true,
};

/**
 * What a model row runs on while it holds no model of its own, in one sentence: the main session's row the agent's default, every
 * session's and the reviewers' row the main session's model, named (`main`, the main session row's value; empty when that is the agent's
 * default too). Null for a row that is no model row or that has a default of its own, which its field shows.
 */
export function inheritance(row: SettingRow, main: string, vocab: Vocab): string | null {
  if (row.control.k !== "model" || OWN_DEFAULT[row.id] === true) {
    return null;
  }
  if (row.id === MAIN_MODEL) {
    return "Uses the agent's default model";
  }
  return `Uses the ${word(vocab, "main-session")}'s model (${main === "" ? "the agent's default" : modelName(main)})`;
}

/**
 * Whether a model row holds no model of its own: empty, or the very model it falls back to (the server fills an
 * session's row with the main session's model when it has none).
 */
export function inherits(row: SettingRow): boolean {
  const value = row.value ?? "";
  return value === "" || (row.default !== undefined && !row.changed && value === row.default);
}

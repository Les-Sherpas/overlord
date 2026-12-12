/**
 * Role access as text and as chips: what a `sessions.mcp.<role>` or `sessions.skills.<role>` setting lets a session
 * start with. The setting is a comma-separated list the daemon reads (`session_access.rs`): names allow (only those),
 * names with a leading `-` deny (everything but those), empty filters nothing. This module reads and writes that list
 * and says it in words; the chips and the summary draw from it.
 */
import type { SettingRow } from "@overlord/api/client/types.gen";

/** `all`: no filter. `only`: just the names. `except`: everything but the names. */
export type AccessMode = "all" | "only" | "except";

export type Access = { readonly mode: AccessMode; readonly names: readonly string[] };

/** What a row lists: the MCP servers or the skills a role starts with. */
export type AccessKind = "mcp" | "skills";

const WORDS: Readonly<Record<AccessKind, { readonly one: string; readonly many: string }>> = {
  mcp: { many: "servers", one: "server" },
  skills: { many: "skills", one: "skill" },
};

/** What the list's entries are called: `server`/`servers` or `skill`/`skills`. */
export function accessWords(kind: AccessKind) {
  return WORDS[kind];
}

/** The setting's text as a mode and its names: entries allowing win over entries denying, as the daemon reads them. */
export function parseAccess(spec: string): Access {
  const entries = spec
    .split(",")
    .map((e) => e.trim())
    .filter((e) => e !== "");
  const allowed = entries.filter((e) => !e.startsWith("-"));
  if (allowed.length > 0) {
    return { mode: "only", names: unique(allowed) };
  }
  const denied = entries.map((e) => e.slice(1).trim()).filter((e) => e !== "");
  return denied.length > 0 ? { mode: "except", names: unique(denied) } : { mode: "all", names: [] };
}

function unique(names: readonly string[]): string[] {
  return [...new Set(names)];
}

/** The text that says `access`: empty for `all`, a comma list for `only`, `-`-prefixed entries for `except`. */
export function formatAccess({ mode, names }: Access): string {
  switch (mode) {
    case "all":
      return "";
    case "only":
      return names.join(",");
    case "except":
      return names.map((n) => `-${n}`).join(",");
  }
}

/** A role's access to one kind, in words for the summary. */
export type AccessSummary = {
  /** The headline: `All 4 servers`, `2 of 4 servers`, `All servers but 1`. */
  readonly headline: string;
  /** The names that stand out: the ones allowed, or the ones kept out. */
  readonly names: readonly string[];
  /** Whether `names` are allowed or kept out; null when there are none to show. */
  readonly listed: "allowed" | "kept out" | null;
  /** The names the list holds that nothing installed answers to (a removed server, a typo; a glob is no name). */
  readonly unknown: readonly string[];
};

/** Whether `name` matches an entry: a `*` stands for any run of characters, as omp's skill filter reads it. */
export function entryMatches(entry: string, name: string): boolean {
  if (!entry.includes("*")) {
    return entry === name;
  }
  const parts = entry.split("*").map((p) => p.replace(/[.+?^${}()|[\]\\]/gu, "\\$&"));
  return new RegExp(`^${parts.join(".*")}$`, "u").test(name);
}

/** What `access` lets through of the `installed` names. */
export function allowedOf(access: Access, installed: readonly string[]): string[] {
  switch (access.mode) {
    case "all":
      return [...installed];
    case "only":
      return installed.filter((n) => access.names.some((e) => entryMatches(e, n)));
    case "except":
      return installed.filter((n) => !access.names.some((e) => entryMatches(e, n)));
  }
}

/** `access` over the `installed` names, said for the summary. */
export function summarizeAccess(
  kind: AccessKind,
  access: Access,
  installed: readonly string[],
): AccessSummary {
  const words = accessWords(kind);
  const total = installed.length;
  const unknown = access.names.filter((e) => !installed.some((n) => entryMatches(e, n)));
  if (access.mode === "all") {
    return {
      headline: `All ${total} ${total === 1 ? words.one : words.many}`,
      listed: null,
      names: [],
      unknown: [],
    };
  }
  const allowed = allowedOf(access, installed);
  if (access.mode === "only") {
    return {
      headline: `${allowed.length} of ${total} ${total === 1 ? words.one : words.many}`,
      listed: "allowed",
      names: access.names,
      unknown,
    };
  }
  return {
    headline: `${allowed.length} of ${total} ${total === 1 ? words.one : words.many}, all but ${access.names.length}`,
    listed: "kept out",
    names: access.names,
    unknown,
  };
}

/** The role and the kind a role-access row sets: `sessions.mcp.worker` is `worker`, `mcp`. Null for any other row. */
export function accessRowOf(
  row: Pick<SettingRow, "id">,
): { readonly role: string; readonly kind: AccessKind } | null {
  const found = /^sessions\.(mcp|skills)\.(.+)$/u.exec(row.id);
  return found === null ? null : { kind: found[1] as AccessKind, role: found[2] ?? "" };
}

/**
 * The role a row's label names (`MCP servers of the main session` is `Main session`): the part after ` of the `, its
 * first letter capital. The label itself when it has no such part.
 */
export function roleTitle(label: string): string {
  const after = /^.+? of the (.+)$/u.exec(label)?.[1] ?? label;
  return after.charAt(0).toUpperCase() + after.slice(1);
}

/** The chips a field offers: the installed names, then the entries the list holds that are none of them. */
export function accessOptions(installed: readonly string[], held: readonly string[]): string[] {
  return unique([...installed, ...held]);
}

/**
 * One role's line of the summary: what it starts with of each kind (null where its row is not read), and its running
 * sessions that started with something else: they get the saved access at their next start.
 */
export type RoleAccessLine = {
  readonly role: string;
  readonly title: string;
  readonly mcp: AccessSummary | null;
  readonly skills: AccessSummary | null;
  readonly awaitingRestart: readonly string[];
};

/** A running session as the Role access read reports it: its role, and whether it runs what its role has saved now. */
export type RunningAccess = {
  readonly name: string;
  readonly role: string;
  readonly current: boolean;
};

/**
 * The summary of every role's access, in the rows' order, from the roles' rows, the names installed for each kind
 * (undefined while a list is read: its cells wait) and the running sessions (none while unread).
 */
export function roleAccessLines(
  rows: readonly SettingRow[],
  installed: Readonly<Record<AccessKind, readonly string[] | undefined>>,
  running: readonly RunningAccess[] = [],
): RoleAccessLine[] {
  const lines = new Map<string, { -readonly [K in keyof RoleAccessLine]: RoleAccessLine[K] }>();
  for (const row of rows) {
    const found = accessRowOf(row);
    if (found === null) {
      continue;
    }
    const line = lines.get(found.role) ?? {
      awaitingRestart: running
        .filter((s) => s.role === found.role && !s.current)
        .map((s) => s.name),
      mcp: null,
      role: found.role,
      skills: null,
      title: roleTitle(row.label),
    };
    const names = installed[found.kind];
    line[found.kind] =
      names === undefined ? null : summarizeAccess(found.kind, parseAccess(row.value ?? ""), names);
    lines.set(found.role, line);
  }
  return [...lines.values()];
}

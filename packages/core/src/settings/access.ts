/**
 * Role access as text and as chips: what a `sessions.mcp.<role>` or `sessions.skills.<role>` setting lets a session
 * start with. The setting is a comma-separated list the daemon reads (`session_access.rs`): names allow (only those),
 * names with a leading `-` deny (everything but those), empty filters nothing. This module reads and writes that list,
 * and says, name by name, what a role is allowed and what it is not: its servers and skills by its two settings, its
 * overlord verbs as the role fixes them.
 */
import type { Profile, RoleAccess, RoleVerb, SettingRow } from "@overlord/api/client/types.gen";

export type Access =
  | { readonly mode: "all" | "only" | "except"; readonly names: readonly string[] }
  | {
      readonly mode: "mixed";
      readonly names: readonly string[];
      readonly excluded: readonly string[];
    };

export type AccessMode = Access["mode"];

/** What a row lists: the MCP servers or the skills a role starts with. */
export type AccessKind = "mcp" | "skills";

const WORDS: Readonly<
  Record<AccessKind, { readonly one: string; readonly many: string; readonly title: string }>
> = {
  mcp: { many: "servers", one: "server", title: "MCP servers" },
  skills: { many: "skills", one: "skill", title: "Skills" },
};

/** What the list's entries are called (`server`/`servers`), and the kind's title (`MCP servers`). */
export function accessWords(kind: AccessKind) {
  return WORDS[kind];
}

/** The setting's text as a mode and its names. With both lists, exclusions narrow the allowed names. */
export function parseAccess(spec: string): Access {
  const allowed = new Set<string>();
  const denied = new Set<string>();
  for (const raw of spec.split(",")) {
    const entry = raw.trim();
    if (entry.startsWith("-")) {
      const name = entry.slice(1).trim();
      if (name !== "") {
        denied.add(name);
      }
    } else if (entry !== "") {
      allowed.add(entry);
    }
  }
  if (allowed.size > 0) {
    return denied.size > 0
      ? { excluded: [...denied], mode: "mixed", names: [...allowed] }
      : { mode: "only", names: [...allowed] };
  }
  return denied.size > 0 ? { mode: "except", names: [...denied] } : { mode: "all", names: [] };
}

function unique(names: readonly string[]): string[] {
  return [...new Set(names)];
}

/** Whether a selected mode is complete enough to replace the saved filter. */
export function accessReady(access: Access): boolean {
  return (
    access.mode === "all" ||
    (access.names.length > 0 && (access.mode !== "mixed" || access.excluded.length > 0))
  );
}

/** The stored comma list, or null while a filtered mode still needs a name. */
export function formatAccess(access: Access): string | null {
  const { mode, names } = access;
  if (!accessReady(access)) {
    return null;
  }
  if (mode === "all") {
    return "";
  }
  if (mode === "only") {
    return names.join(",");
  }
  const denied = (mode === "mixed" ? access.excluded : names).map((n) => `-${n}`).join(",");
  return mode === "mixed" ? `${names.join(",")},${denied}` : denied;
}

/** Whether `name` matches an entry: a `*` stands for any run of characters, as omp's skill filter reads it. */
export function entryMatches(entry: string, name: string, kind: AccessKind = "skills"): boolean {
  if (kind === "mcp") {
    return entry.endsWith("*") ? name.startsWith(entry.slice(0, -1)) : name === entry;
  }
  if (!entry.includes("*")) {
    return entry === name;
  }
  const parts = entry.split("*").map((p) => p.replace(/[.+?^${}()|[\]\\]/gu, "\\$&"));
  return new RegExp(`^${parts.join(".*")}$`, "u").test(name);
}

/** What `access` lets through of the `installed` names. */
export function allowedOf(
  access: Access,
  installed: readonly string[],
  kind: AccessKind = "skills",
): string[] {
  if (access.mode === "all") {
    return [...installed];
  }
  const allowed = access.mode === "except" ? null : access.names;
  const denied =
    access.mode === "except" ? access.names : access.mode === "mixed" ? access.excluded : [];
  return installed.filter(
    (name) =>
      (kind === "mcp" && name === "overlord") ||
      ((allowed === null || allowed.some((entry) => entryMatches(entry, name, kind))) &&
        !denied.some((entry) => entryMatches(entry, name, kind))),
  );
}

/** A role's access to one kind, name by name; an installed name is in exactly one of the first three lists. */
export type Allowance = {
  /** What its sessions start with: let through by the role, and not turned off. */
  readonly allowed: readonly string[];
  /** What the role keeps out. */
  readonly notAllowed: readonly string[];
  /** What the role lets through but is turned off for every role, so no session starts with it either. */
  readonly off: readonly string[];
  /** The entries the setting holds that nothing installed answers to (a removed server, a typo; a glob is no name). */
  readonly unknown: readonly string[];
};

/** `access` over the `installed` names, of which `off` are turned off for every role. */
export function allowanceOf(
  access: Access,
  installed: readonly string[],
  off: readonly string[],
  kind: AccessKind = "skills",
): Allowance {
  const through = allowedOf(access, installed, kind);
  const known = (entry: string) => installed.some((name) => entryMatches(entry, name, kind));
  return {
    allowed: through.filter((n) => !off.includes(n)),
    notAllowed: installed.filter((n) => !through.includes(n)),
    off: through.filter((n) => off.includes(n)),
    unknown: [
      ...access.names.filter((entry) => !known(entry)),
      ...(access.mode === "mixed"
        ? access.excluded.filter((entry) => !known(entry)).map((n) => `-${n}`)
        : []),
    ],
  };
}

/** A role's overlord verbs: the ones its sessions call, and the other roles' ones, which it does not have. */
export type VerbAllowance = {
  readonly allowed: readonly RoleVerb[];
  /** Every other role's verb this role lacks, sorted, each once. */
  readonly notAllowed: readonly string[];
};

/** `role`'s verbs out of every role's `verbs`. */
export function verbAllowance(verbs: RoleAccess["verbs"], role: Profile): VerbAllowance {
  const allowed = verbs.find((v) => v.role === role)?.verbs ?? [];
  const mine = new Set(allowed.map((v) => v.name));
  const others = verbs.flatMap((v) => v.verbs.map((verb) => verb.name)).filter((n) => !mine.has(n));
  return { allowed, notAllowed: unique(others).sort() };
}

/** The role and the kind a role-access row sets: `sessions.mcp.worker` is `worker`, `mcp`. Null for any other row. */
export function accessRowOf(
  row: Pick<SettingRow, "id">,
): { readonly role: string; readonly kind: AccessKind } | null {
  const found = /^sessions\.(mcp|skills)\.(.+)$/u.exec(row.id);
  return found === null ? null : { kind: found[1] as AccessKind, role: found[2] ?? "" };
}

/** What each on/off role row allows, by the word after `sessions.`: the server browser, setting lenses. */
const SWITCHES: Readonly<Record<"browser" | "lenses", string>> = {
  browser: "Server browser",
  lenses: "Lenses",
};

/**
 * The role an on/off row allows and what it is called: `sessions.browser.worker` is `worker`, `Server browser`;
 * `sessions.lenses.worker` is `worker`, `Lenses`. A switch, not a list. Null for any other row.
 */
export function switchRowOf(
  row: Pick<SettingRow, "id">,
): { readonly role: string; readonly label: string } | null {
  const found = /^sessions\.([^.]+)\.(.+)$/u.exec(row.id);
  const what = found?.[1];
  if (found === null || (what !== "browser" && what !== "lenses")) {
    return null;
  }
  return { label: SWITCHES[what], role: found[2] ?? "" };
}

/** The chips a field offers: the installed names, then the entries the list holds that are none of them. */
export function accessOptions(installed: readonly string[], held: readonly string[]): string[] {
  return unique([...installed, ...held]);
}

/**
 * What one role is allowed. A kind is null while the Role access read is not in, or when its row is not among the
 * rows. `verbs` is null while the read is not in, or when it could not list the verbs: `verbsError` then says why.
 * `awaitingRestart`: the role's running sessions that started with something else; they get the saved access at their
 * next start.
 */
export type RoleAllowance = {
  readonly mcp: Allowance | null;
  readonly skills: Allowance | null;
  readonly verbs: VerbAllowance | null;
  readonly verbsError: string | null;
  readonly awaitingRestart: readonly string[];
};

/** `role`'s allowance from the rows of its access (`rows`, any role's: the others are skipped) and the read. */
export function roleAllowance(
  role: Profile,
  rows: readonly SettingRow[],
  read: RoleAccess | undefined,
): RoleAllowance {
  const kind = (k: AccessKind): Allowance | null => {
    const row = rows.find((r) => {
      const at = accessRowOf(r);
      return at?.role === role && at.kind === k;
    });
    if (row === undefined || read === undefined) {
      return null;
    }
    const access = parseAccess(row.value ?? "");
    return k === "mcp"
      ? allowanceOf(access, read.servers, read.serversOff, k)
      : allowanceOf(access, read.skills, read.skillsOff, k);
  };
  return {
    awaitingRestart: (read?.sessions ?? [])
      .filter((s) => s.role === role && !s.current)
      .map((s) => s.name),
    mcp: kind("mcp"),
    skills: kind("skills"),
    verbs: read === undefined || read.verbsError !== null ? null : verbAllowance(read.verbs, role),
    verbsError: read?.verbsError ?? null,
  };
}

/** What the setup form asks of a name, and the names it offers; `create`'s answer. */
import type { WorkspaceListing } from "@overlord/api/client/types.gen";
import { NO_VOCAB } from "@overlord/api/vocab";
import { word } from "../vocab";
import { setupText } from "./setup.i18n";

/** `create`'s refusal when it stopped partway and the workspace exists anyway. */
export type Outcome = { readonly error: string };

/** As the server's `checkName`, on the trimmed name the API stores. */
export function nameProblem(
  name: string,
  key: string,
  workspaces: WorkspaceListing[],
): string | null {
  const n = name.trim();
  if (n === "") {
    return setupText("giveName", { workspace: word(NO_VOCAB, "workspace") });
  }
  if (n.startsWith("/")) {
    return setupText("nameSlash");
  }
  const other = workspaces.find((r) => r.name === n && r.key !== key);
  return other === undefined ? null : setupText("nameTaken", { key: other.key, name: n });
}

/**
 * A two-word name nobody on this Mac has taken: `Quiet Harbor`. The first of a few tries that is free; after the last
 * the name carries a number, so the answer is always one `nameProblem` accepts.
 */
export function randomName(
  taken: WorkspaceListing[],
  random: () => number = Math.random,
  not?: string,
): string {
  const adjectives = setupText("adjectives").split(" ");
  const nouns = setupText("nouns").split(" ");
  const pick = () =>
    setupText("pairName", {
      adjective: adjectives[Math.floor(random() * adjectives.length)] ?? "",
      noun: nouns[Math.floor(random() * nouns.length)] ?? "",
    });
  const used = new Set(taken.map((r) => r.name));
  const tries = 12;
  for (let i = 0; i < tries; i += 1) {
    const name = pick();
    if (!used.has(name) && name !== not) {
      return name;
    }
  }
  const base = pick();
  for (let n = 2; ; n += 1) {
    if (!used.has(`${base} ${n}`)) {
      return `${base} ${n}`;
    }
  }
}

/** The page's title: the setup of a project, then its workspace's. */
export function titleOf(project: string, name: string | null | undefined, exists: boolean): string {
  if (!exists) {
    return setupText("setUp", { project, workspace: word(NO_VOCAB, "workspace") });
  }
  const named = name === undefined || name === null || name.trim() === "" ? project : name.trim();
  return setupText("configure", { name: named });
}

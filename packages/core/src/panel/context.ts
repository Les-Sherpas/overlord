import type { AskJson } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { createContext, useContext } from "react";
import type { Act } from "./actions";

/** A field a prompt asks for before its action runs. */
export type PromptField = {
  readonly name: string;
  readonly label: string;
  readonly multiline?: boolean;
};

/**
 * An action that needs a word from the user first: its text fields (none for a plain confirmation), the button that
 * runs it, and the action built from what was typed.
 */
export type Prompt = {
  readonly title: string;
  readonly description?: string;
  readonly fields: readonly PromptField[];
  readonly confirm: string;
  readonly act: (values: Readonly<Record<string, string>>) => Act;
};

/**
 * Where a panel link goes: a router location the panel can reach, its params, and the workspace it carries; the
 * settings page opens at `section`.
 */
export type PanelLink =
  | {
      readonly to: "/settings";
      readonly search: { readonly project: string; readonly section: string; readonly q?: string };
    }
  | {
      readonly to: "/sessions/$name";
      readonly params: { readonly name: string };
      readonly search: { readonly project: string };
    }
  | {
      readonly to: "/tasks";
      readonly search: { readonly project: string; readonly task: string };
    };

/** A session's chat in `project`. */
export function sessionLink(name: string, project: string): PanelLink {
  return { params: { name }, search: { project }, to: "/sessions/$name" };
}

/** The tasks' table in `project` with the ticket `slug`'s panel open. */
export function ticketLink(slug: string, project: string): PanelLink {
  return { search: { project, task: slug }, to: "/tasks" };
}

/** The settings page at the row `id` of `section`: its search finds the row. */
export function settingLink(id: string, section: string, project: string): PanelLink {
  return { search: { project, q: id, section }, to: "/settings" };
}

/** What every section reads: the workspace's words and the panel's actions and dialogs. Times read `@overlord/core/now`. */
export type PanelContext = {
  readonly project: string;
  readonly vocab: Vocab;
  readonly act: (a: Act) => void;
  /** Go to another page of the app, typed: a route id, its params and the workspace it carries. */
  readonly open: (link: PanelLink) => void;
  /** That page's real href, from the route tree, so a modified or middle click is the browser's own. */
  readonly hrefOf: (link: PanelLink) => string;
  /** Points at an ask: opens the Questions list at it, the one place an ask is answered. */
  readonly openAsk: (ask: AskJson) => void;
  readonly prompt: (p: Prompt) => void;
};

export const Ctx = createContext<PanelContext | null>(null);

export function usePanel(): PanelContext {
  const ctx = useContext(Ctx);
  if (ctx === null) {
    throw new Error("a panel section outside the panel");
  }
  return ctx;
}

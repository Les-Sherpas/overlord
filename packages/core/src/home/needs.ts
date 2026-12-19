import type { AskJson, Snapshot } from "@overlord/api/client/types.gen";
import type { LensAction } from "@overlord/api/lenses/query";
import type { Vocab } from "@overlord/api/vocab";
import { type AskReply, answerLines, formData, parseAsk } from "../asks/parseForm";
import { type SessionState, sessionAttention, statusWord } from "../sessions/status";
import { word } from "../vocab";
import { listed } from "../workspace/alerts";

/** What waits on the owner, as the home's strip lists it. */
export type Needs = {
  /** Every open ask, the main session's first, then oldest first: the order the Questions list shows them. */
  readonly asks: readonly AskJson[];
  /** The sessions stopped or stalled, stopped first; the main session is left out, its chat and banner already say so. */
  readonly sessions: readonly SessionState[];
};

/** What waits on the owner. */
export function readNeeds(panel: Snapshot): Needs {
  const main = panel.table.workspace.main ?? null;
  return {
    sessions: sessionAttention(panel).filter((a) => a.name !== main),
    asks: panel.asks.toSorted((a, b) => Number(b.session === main) - Number(a.session === main)),
  };
}

/** How many items the strip lists, every one blocking: nothing at all means it draws nothing. */
export function needsCount(needs: Needs): number {
  return needs.asks.length + needs.sessions.length;
}

/** Names as the folded line says them: up to three, then "Ann, Bob and 2 more", so a phone's one line holds them. */
function fewNames(names: readonly string[]): string {
  return names.length <= 3
    ? listed(names)
    : listed([...names.slice(0, 2), `${names.length - 2} more`]);
}

/**
 * The strip's one line, as the phone shows it folded: who needs the owner and how, "Ann and Bob stopped · 1 ask · Cy
 * stalled", in the strip's order: the stopped sessions, the asks, the other sessions.
 */
export function needsLine(needs: Needs, vocab: Vocab): string {
  const byStatus = new Map<SessionState["status"], string[]>();
  for (const session of needs.sessions) {
    byStatus.set(session.status, [...(byStatus.get(session.status) ?? []), session.name]);
  }
  const said = (status: SessionState["status"], names: readonly string[]) =>
    `${fewNames(names)} ${statusWord(status, vocab).toLowerCase()}`;
  const stopped = byStatus.get("stopped");
  byStatus.delete("stopped");
  const parts: string[] = stopped === undefined ? [] : [said("stopped", stopped)];
  if (needs.asks.length > 0) {
    parts.push(`${needs.asks.length} ${word(vocab, "ask", { count: needs.asks.length })}`);
  }
  for (const [status, names] of byStatus) {
    parts.push(said(status, names));
  }
  return parts.join(" · ");
}

/** One answer the strip can send in a single tap: its label as the form words it, and the reply it sends. */
export type QuickChoice = {
  readonly label: string;
  readonly data: AskReply;
  /** The answer as the user reads it (`answerLines`), which the main session's own `ask` sends above the data. */
  readonly lines: string;
  /** A lens button's recommended action (`default`) or one that cannot be undone (`danger`); none for a form's choice. */
  readonly emphasis?: "default" | "danger";
};

/**
 * A lens's buttons as one-tap answers: each sends the action alone, its label as the words, as the lens's own click
 * without a note does (`card_answer_text` in `crates/overlord/src/store/asks.rs` reads `data.action`).
 */
export function lensChoices(actions: readonly LensAction[]): readonly QuickChoice[] {
  return actions.map((action) => ({
    data: { action: action.id },
    label: action.label,
    lines: action.label,
    ...(action.danger
      ? { emphasis: "danger" as const }
      : action.default
        ? { emphasis: "default" as const }
        : {}),
  }));
}

/** An ask's one-tap answers: a lens's buttons, else a plain choice's options (`quickChoices`). */
export function askChoices(ask: Pick<AskJson, "html" | "lens">): readonly QuickChoice[] | null {
  return ask.lens === undefined ? quickChoices(ask.html) : lensChoices(ask.lens.actions);
}

/** A choice label longer than this is a sentence, not a button: the ask opens in its dialog instead. */
const QUICK_LABEL_MAX = 24;

/**
 * The answers to offer as buttons when the ask is one plain choice of two or three short options (yes / no, approve /
 * decline), its hidden fields sent along as the dialog would; null for any other form, which the dialog answers.
 */
export function quickChoices(html: string): readonly QuickChoice[] | null {
  const controls = parseAsk(html).filter((part) => part.kind !== "prose");
  const shown = controls.filter((c) => c.kind !== "hidden");
  const [only] = shown;
  if (shown.length !== 1 || only === undefined || only.kind !== "choice" || only.multi) {
    return null;
  }
  const options = only.choices.filter((c) => !c.disabled && c.value !== "");
  if (
    options.length < 2 ||
    options.length > 3 ||
    options.some((c) => c.label === "" || c.label.length > QUICK_LABEL_MAX)
  ) {
    return null;
  }
  return options.map((option) => {
    const picked = controls.map((c) =>
      c === only
        ? { ...only, choices: only.choices.map((x) => ({ ...x, checked: x === option })) }
        : c,
    );
    return { data: formData(picked), label: option.label, lines: answerLines(picked) };
  });
}

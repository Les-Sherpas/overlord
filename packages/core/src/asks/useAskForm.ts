import { useState } from "react";
import { useAskDraft } from "./drafts";
import { type AskPart, invalid } from "./parseForm";
import { answered, type PendingAsk, type ReplyAct, replyOf, useAskReply } from "./reply";
import type { ReplyTrouble } from "./replyTrouble";

/** What `useAskForm` holds for one ask: its draft parts, what is wrong with each, how far it is, and its sends. */
export type AskFormState = {
  readonly answeredCount: number;
  readonly decline: () => void;
  /** Index of the paragraph that opens the ask, drawn at full contrast; -1 when none. */
  readonly lead: number;
  readonly parts: readonly AskPart[];
  readonly problemOf: readonly (string | null)[];
  readonly problems: number;
  readonly questionCount: number;
  readonly sending: "answer" | "decline" | null;
  readonly setPart: (at: number, next: AskPart) => void;
  /** Sends the answer; the index of the first part to fix when a constraint fails (nothing is sent), else null. */
  readonly submit: () => number | null;
  readonly taken: boolean;
  readonly title: string | null;
  readonly tried: boolean;
  readonly trouble: ReplyTrouble | null;
};

/**
 * One ask's form as the Questions list draws it in place: the draft's parts and the answer's trouble, what is wrong with
 * each part (shown once Send was tried), how far the form is, and Send and Decline. `taken` turns true once overlordd took
 * a reply: the row leaves with the next snapshot, and nothing more can be sent meanwhile.
 */
export function useAskForm({
  project,
  ask,
  act,
}: {
  readonly project: string;
  readonly ask: PendingAsk;
  readonly act: (a: ReplyAct) => void;
}): AskFormState {
  const draft = useAskDraft(project, ask);
  const { parts } = draft;
  const [taken, setTaken] = useState(false);
  const { send, sending, trouble } = useAskReply(ask, act, () => {
    draft.drop();
    setTaken(true);
  });
  const [tried, setTried] = useState(false);
  const problemOf = parts.map((part) => (part.kind === "prose" ? null : invalid(part)));
  const problems = problemOf.filter((why) => why !== null).length;
  const questions = parts.filter((part) => part.kind !== "prose" && part.kind !== "hidden");
  const [first] = parts;
  const title = first?.kind === "prose" && first.heading ? first.text : null;
  const lead = parts.findIndex((part, at) => part.kind === "prose" && !part.heading && at <= 1);
  return {
    answeredCount: questions.filter(answered).length,
    decline: () => send("decline", { cancelled: true }),
    lead,
    parts,
    problemOf,
    problems,
    questionCount: questions.length,
    sending,
    setPart: draft.setPart,
    /** Sends the answer; the index of the first part to fix when a constraint fails (nothing is sent), else null. */
    submit: (): number | null => {
      if (taken || sending !== null) {
        return null;
      }
      setTried(true);
      const bad = problemOf.findIndex((why) => why !== null);
      if (bad >= 0) {
        return bad;
      }
      send("answer", replyOf(ask, parts));
      return null;
    },
    taken,
    title,
    tried,
    trouble,
  };
}

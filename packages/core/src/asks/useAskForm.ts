import { useState } from "react";
import { useAskDraft } from "./drafts";
import { invalid } from "./parseForm";
import { answered, type PendingAsk, type ReplyAct, replyOf, useAskReply } from "./reply";

/**
 * One ask's form as the dialog draws it: the draft's parts and the answer's trouble, what is wrong with each part (shown
 * once Send was tried), how far the form is, and Send, Decline and Close. `settled` is true once the ask left the snapshot
 * without this form's reply. `onClose` follows a close; `onDone` (else `onClose`) follows a reply overlordd took.
 */
export function useAskForm({
  project,
  ask,
  settled,
  act,
  onClose,
  onDone,
}: {
  readonly project: string;
  readonly ask: PendingAsk;
  readonly settled: boolean;
  readonly act: (a: ReplyAct) => void;
  readonly onClose: () => void;
  readonly onDone: (() => void) | undefined;
}) {
  const draft = useAskDraft(project, ask);
  const { parts } = draft;
  const { send, sending, trouble } = useAskReply(ask, act, () => {
    draft.drop();
    (onDone ?? onClose)();
  });
  const [tried, setTried] = useState(false);
  const open = !settled || sending !== null;
  const problemOf = parts.map((part) => (part.kind === "prose" ? null : invalid(part)));
  const problems = problemOf.filter((why) => why !== null).length;
  const questions = parts.filter((part) => part.kind !== "prose" && part.kind !== "hidden");
  const [first] = parts;
  const title = first?.kind === "prose" && first.heading ? first.text : null;
  const lead = parts.findIndex((part, at) => part.kind === "prose" && !part.heading && at <= 1);
  return {
    answeredCount: questions.filter(answered).length,
    close: () => {
      if (!open) {
        draft.drop();
      }
      onClose();
    },
    decline: () => send("decline", { cancelled: true }),
    lead,
    open,
    parts,
    problemOf,
    problems,
    questionCount: questions.length,
    sending,
    setPart: draft.setPart,
    /** Sends the answer; the index of the first part to fix when a constraint fails (nothing is sent), else null. */
    submit: (): number | null => {
      if (!open || sending !== null) {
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
    title,
    tried,
    trouble,
  };
}

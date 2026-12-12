import type { ArtifactView } from "@overlord/api/artifacts/api";
import { useCallback, useEffect, useRef, useState } from "react";
import { artifactSource, type Citation, type CiteSink } from "../chat/cite";
import { ELEMENT, type Picked, SELECTION, UNSELECT } from "./kit/messages";
import { type FrameMessage, QUEUE_PROMPT, SCROLL, SEND_QUEUED_PROMPTS } from "./lavishProtocol";

/** A box's size, in CSS pixels. */
export type FrameSize = { readonly height: number; readonly width: number };

/** A page's scroll position, in CSS pixels. */
export type ScrollPos = { readonly x: number; readonly y: number };

/** What the user picked in the page and where the popover stands for it. */
export type Pick = {
  /** Tells one pick from the next, so a new one starts the popover afresh. */
  readonly seq: number;
  readonly kind: "selection" | "element";
  readonly picked: Picked;
  /** The frame's size when it was picked. */
  readonly frame: FrameSize;
  /** The page's scroll when it was picked, and now: the popover follows the text as the page scrolls. */
  readonly at: ScrollPos;
  readonly now: ScrollPos;
  /** The comment field is open (a selection starts with a Cite button, an element with the field). */
  readonly writing: boolean;
};

/** How long "Added to the next message" stays up. */
export const ADDED_MS = 6000;

/** A form's answer that found no chat to go to, kept until there is one. */
type Held = { readonly citation: Citation; readonly key: string | undefined };

function give(sink: CiteSink, { citation, key }: Held): void {
  if (key === undefined) {
    sink(citation);
  } else {
    sink(citation, key);
  }
}

/**
 * Citing from an artifact's page (spec §4): the bridge's selection and element reports become a `Pick`, which
 * `ArtifactCite` draws as a popover; saving it hands the cited part to the authoring session's composer through the
 * dock's `useCiteSink`. A form's answer (`lavish:queuePrompt`) goes the same way without a popover, and the page's
 * send request (`lavish:sendQueuedPrompts`) only moves the focus to Send. Only an open review takes any of it, and only
 * once its record is known (the marker names its file). `chatless` says the session's chat is not mounted, so there is
 * no composer to hand a pick to; a form's answer is then held (`waiting`) and handed over once that chat mounts. `added`
 * says something was just handed over, for a few seconds: the composer may be out of sight (a sheet, Full screen). A new
 * report from the page does not replace a pick whose comment is being written.
 */
export function useCiting({
  artifact,
  title,
  open,
  sink,
  frameSize,
  clearPageSelection,
  focusSend,
}: {
  readonly artifact: ArtifactView | undefined;
  readonly title: string;
  readonly open: boolean;
  /** The authoring session's chat cite function while its chat is on screen, null otherwise. */
  readonly sink: CiteSink | null;
  /** Callbacks below must be stable (memoized): they sit in the dependencies of the message handler. */
  /** The frame's size now; null while it is not drawn. */
  readonly frameSize: () => FrameSize | null;
  /** Drops the selection the page itself shows. */
  readonly clearPageSelection: () => void;
  /** Moves the focus to the composer's Send. */
  readonly focusSend: () => void;
}) {
  const [pick, setPick] = useState<Pick | null>(null);
  const [citing, setCiting] = useState(false);
  const [held, setHeld] = useState<readonly Held[]>([]);
  const [added, setAdded] = useState(0);
  const drafted = useRef(false);
  const scroll = useRef<ScrollPos>({ x: 0, y: 0 });
  const seq = useRef(0);
  const sourceAt = useCallback(
    (selector: string) =>
      artifact === undefined
        ? undefined
        : artifactSource({ file: artifact.file, id: artifact.id, title }, selector),
    [artifact, title],
  );
  // Each handing over restarts the clock of the "Added" line.
  useEffect(() => {
    if (added === 0) {
      return;
    }
    const timer = setTimeout(() => setAdded(0), ADDED_MS);
    return () => clearTimeout(timer);
  }, [added]);
  // A held answer goes once Ann's chat mounts.
  useEffect(() => {
    if (sink !== null && held.length > 0) {
      for (const answer of held) {
        give(sink, answer);
      }
      setHeld([]);
      setAdded((n) => n + 1);
    }
  }, [held, sink]);
  const onPick = useCallback(
    (kind: Pick["kind"], picked: Picked) => {
      const box = frameSize();
      seq.current += 1;
      const next: Pick = {
        at: scroll.current,
        frame: { height: box?.height ?? 0, width: box?.width ?? 0 },
        kind,
        now: scroll.current,
        picked,
        seq: seq.current,
        writing: kind === "element",
      };
      setPick((now) => {
        if (now?.writing === true && drafted.current) {
          return now;
        }
        drafted.current = false;
        return next;
      });
    },
    [frameSize],
  );
  const onPrompt = useCallback(
    (prompt: Extract<FrameMessage, { type: typeof QUEUE_PROMPT }>["prompt"]) => {
      const source = sourceAt(prompt.selector ?? "");
      if (source === undefined) {
        return;
      }
      const citation = { comment: prompt.prompt, excerpt: prompt.text ?? "", source };
      // The key is the page's own: held per artifact, it makes a repeated answer replace the unsent one.
      const page = prompt._lavishQueueKey;
      const answer: Held = {
        citation,
        key: page === undefined || page === "" ? undefined : `${source.id}:${page}`,
      };
      if (sink === null) {
        setHeld((now) => [
          ...now.filter((h) => answer.key === undefined || h.key !== answer.key),
          answer,
        ]);
        return;
      }
      give(sink, answer);
      setAdded((n) => n + 1);
    },
    [sink, sourceAt],
  );
  const onMessage = useCallback(
    (message: FrameMessage) => {
      if (message.type === SCROLL) {
        scroll.current = { x: message.x, y: message.y };
        setPick((now) => (now === null ? now : { ...now, now: scroll.current }));
      } else if (message.type === UNSELECT) {
        setPick((now) => (now === null || now.writing ? now : null));
      } else if (!open || artifact === undefined) {
        return;
      } else if (message.type === QUEUE_PROMPT) {
        onPrompt(message.prompt);
      } else if (message.type === SEND_QUEUED_PROMPTS) {
        focusSend();
      } else if (message.type === SELECTION || message.type === ELEMENT) {
        const { rect, selector, tag, text } = message;
        onPick(message.type === ELEMENT ? "element" : "selection", { rect, selector, tag, text });
      }
    },
    [artifact, focusSend, onPick, onPrompt, open],
  );
  // The page's selection goes with the pick it made.
  const drop = useCallback(() => {
    drafted.current = false;
    setPick(null);
    clearPageSelection();
  }, [clearPageSelection]);
  const save = (comment: string): void => {
    const source = pick === null ? undefined : sourceAt(pick.picked.selector);
    if (open && pick !== null && source !== undefined && sink !== null) {
      sink({ excerpt: pick.picked.text, source, ...(comment === "" ? {} : { comment }) });
      setAdded((n) => n + 1);
    }
    drop();
  };
  // A resize moves the page under a selection's button: the button goes; a comment being written stays, its place kept.
  const frameResized = useCallback(({ height, width }: FrameSize) => {
    setPick((now) => {
      if (now === null || (now.frame.height === height && now.frame.width === width)) {
        return now;
      }
      return now.writing ? { ...now, frame: { height, width } } : null;
    });
  }, []);
  const reloaded = useCallback(
    () => setPick((now) => (now === null || now.writing ? now : null)),
    [],
  );
  return {
    added: added > 0,
    cancel: drop,
    chatless: artifact !== undefined && sink === null,
    citing: citing && open,
    frameResized,
    dismissAdded: () => setAdded(0),
    discardHeld: () => setHeld([]),
    onDraft: (text: string) => {
      drafted.current = text.trim() !== "";
    },
    onMessage,
    pick: open ? pick : null,
    reloaded,
    save,
    setCiting,
    startWriting: () => setPick((now) => (now === null ? now : { ...now, writing: true })),
    waiting: held.length > 0 && sink === null,
  };
}

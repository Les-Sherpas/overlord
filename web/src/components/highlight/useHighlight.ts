import type { Lang } from "@overlord/core/files/highlight/languages";
import type {
  HighlightCancel,
  HighlightReply,
  HighlightRequest,
  TokenBlocks,
  TokenLine,
} from "@overlord/core/files/highlight/protocol";
import { startTransition, useEffect, useState } from "react";

let worker: Worker | null = null;
let nextId = 0;
const listeners = new Map<number, (reply: HighlightReply) => void>();

/** The page's one highlight worker, started on the first file the panel colours and kept for the page's life. */
function theWorker(): Worker {
  if (worker === null) {
    worker = new Worker(new URL("./highlight.worker.ts", import.meta.url), { type: "module" });
    worker.onmessage = (event: MessageEvent<HighlightReply>) => {
      listeners.get(event.data.id)?.(event.data);
    };
    // A worker that failed to start or crashed answers every open request as failed: the text stays plain.
    worker.onerror = () => {
      for (const [id, listener] of listeners) {
        // i18n-ignore: a failure cause nobody reads; the text stays plain
        listener({ failed: "worker error", id });
      }
    };
  }
  return worker;
}

/**
 * Tokens for `text` in `lang`, block by block as the worker posts them. Null when `lang` is null, the browser has no
 * Worker, or the worker failed: the text stays plain. Blocks are kept with the text and language they colour, so a new
 * text never shows the previous one's tokens.
 */
export function useHighlight(text: string, lang: Lang | null): TokenBlocks | null {
  const [held, setHeld] = useState<{
    readonly text: string;
    readonly lang: Lang | null;
    readonly blocks: TokenBlocks | null;
  }>({ blocks: null, lang, text });
  useEffect(() => {
    if (lang === null || typeof Worker === "undefined") {
      return;
    }
    const id = nextId++;
    listeners.set(id, (reply) => {
      if ("failed" in reply) {
        listeners.delete(id);
        setHeld({ blocks: null, lang, text });
        return;
      }
      if (reply.last) {
        listeners.delete(id);
      }
      startTransition(() => {
        setHeld((prev) => {
          const mine = prev.text === text && prev.lang === lang ? prev.blocks : null;
          const next: (readonly TokenLine[] | undefined)[] = mine === null ? [] : [...mine];
          next[reply.index] = reply.lines;
          return { blocks: next, lang, text };
        });
      });
    });
    theWorker().postMessage({ id, lang, text } satisfies HighlightRequest);
    return () => {
      listeners.delete(id);
      worker?.postMessage({ cancel: true, id } satisfies HighlightCancel);
    };
  }, [text, lang]);
  return held.text === text && held.lang === lang ? held.blocks : null;
}

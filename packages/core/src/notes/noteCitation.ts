import type { PinView } from "@overlord/api/client/types.gen";
import type { Citation, PendingCitation } from "../chat/cite";

/** The key a note's citation is queued under in the composer: citing the same note again replaces it, never doubles it. */
export function noteQueueKey(pin: Pick<PinView, "id">): string {
  return `note:${pin.id}`;
}

/** Whether a citation of `pin` waits in the composer, among `queued` (the queue keys of the unsent citations). */
export function isNoteQueued(queued: ReadonlySet<string>, pin: Pick<PinView, "id">): boolean {
  return queued.has(noteQueueKey(pin));
}

/** The queue keys of the citations waiting in the composer. */
export function queuedKeys(cited: readonly PendingCitation[]): readonly string[] {
  return cited.flatMap((c) => (c.queueKey === undefined ? [] : [c.queueKey]));
}

/** `text` as one marker token: the marker line reads an id and a level up to the next space. */
function token(text: string): string {
  return text.replace(/\s+/gu, "_");
}

/** What ends a note, in plain words for the agent: the pin's own reference, not the label its chip shows. */
function untilWords(until: NonNullable<PinView["until"]>): string {
  switch (until.kind) {
    case "pr":
      // i18n-ignore: words for the agent that reads the cite
      return `pull request ${until.ref} lands`;
    case "ticket":
      return `ticket ${until.ref} closes`;
    case "todo":
      return `todo ${until.ref} closes`;
  }
}

/**
 * `pin` as a citation: the source names its id and level, the excerpt is its title, its body (Markdown) when it has
 * one and then, after a blank line and one per line, its command, its links, what clears it and when it expires, so the
 * agent that reads the cite has the whole note and no detail line is read as part of the body's last block.
 */
export function noteCitation(pin: PinView): Citation {
  const details = [
    // i18n-ignore: read by the agent
    ...(pin.cmd === null ? [] : [`Command: ${pin.cmd}`]),
    // i18n-ignore: read by the agent
    ...pin.links.map((link) => `Link: ${link}`),
    // i18n-ignore: read by the agent
    ...(pin.until === null ? [] : [`Clears when: ${untilWords(pin.until)}`]),
    // i18n-ignore: read by the agent
    ...(pin.expires === null ? [] : [`Expires: ${pin.expires}`]),
  ];
  return {
    excerpt: [
      [pin.title, ...(pin.text === "" ? [] : [pin.text])].join("\n"),
      ...(details.length === 0 ? [] : [details.join("\n")]),
    ].join("\n\n"),
    source: { id: token(pin.id), kind: "note", level: token(pin.level) },
  };
}

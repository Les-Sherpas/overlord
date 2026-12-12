import { ArrowDownLeftIcon, ArrowUpRightIcon } from "lucide-react";
import type { ReactNode } from "react";
import { EVENT_PROSE, EventLine } from "./EventLine";

/** The words the chat calls the session it draws, as the recipient of an incoming message and the sender of an outgoing. */
const ME = "me";

/** The longest excerpt kept, in characters; the line's width cuts it again with an ellipsis when it is narrower. */
export const EXCERPT_MAX = 160;

/** A message's words on one line: its whitespace runs as single spaces, cut at `EXCERPT_MAX` characters with `…`. */
export function excerptOf(text: string): string {
  const line = text.replace(/\s+/gu, " ").trim();
  const chars = Array.from(line);
  return chars.length <= EXCERPT_MAX
    ? line
    : `${chars
        .slice(0, EXCERPT_MAX - 1)
        .join("")
        .trimEnd()}…`;
}

/**
 * An IRC message between agents as one event line, `peer → me: excerpt` when it came in and `me → peer: excerpt` when
 * the session sent it, the words in full below it once the line is opened. `time` is drawn in the time column.
 */
export function IrcLine({
  className,
  openKey,
  outgoing = false,
  peer,
  text,
  time,
}: {
  readonly className?: string | undefined;
  readonly openKey?: string | undefined;
  readonly outgoing?: boolean;
  readonly peer: string;
  readonly text: string;
  readonly time?: ReactNode | undefined;
}) {
  const from = outgoing ? ME : peer;
  const to = outgoing ? peer : ME;
  const Arrow = outgoing ? ArrowUpRightIcon : ArrowDownLeftIcon;
  const excerpt = excerptOf(text);
  return (
    <EventLine
      body={<p className={EVENT_PROSE}>{text}</p>}
      className={className}
      detail={excerpt}
      detailInBody
      findable
      icon={<Arrow />}
      lead={
        <>
          <span className="sr-only">
            Message from {from} to {to}
            {excerpt === "" ? "" : ":"}
          </span>
          <span aria-hidden="true">
            {from} → {to}
            {excerpt === "" ? null : ":"}
          </span>
        </>
      }
      openKey={openKey}
      time={time}
      title={excerpt}
    />
  );
}

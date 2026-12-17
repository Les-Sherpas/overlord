import { IrcNamesContext } from "@overlord/core/chat/ircNames";
import { ArrowDownLeftIcon, ArrowUpRightIcon } from "lucide-react";
import { type ReactNode, use } from "react";
import { EVENT_PROSE, EventLine } from "./EventLine";
import { transcriptText } from "./transcript.i18n";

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
 * An IRC message between agents as one event line, `peer → Ann: excerpt` when it came in and `Ann → peer: excerpt` when
 * the session sent it: both ends by name, the chat's own session the one its chat (`IrcNamesContext`) says, never "me",
 * which a reader takes for themself. The words in full below it once the line is opened; `time` in the time column.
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
  const { self } = use(IrcNamesContext);
  const from = outgoing ? self : peer;
  const to = outgoing ? peer : self;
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
            {transcriptText(excerpt === "" ? "ircFrom" : "ircFromExcerpt", { from, to })}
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

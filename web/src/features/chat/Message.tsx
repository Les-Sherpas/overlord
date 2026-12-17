import type { TranscriptEntry } from "@overlord/api/events";
import { answerWords } from "@overlord/core/chat/answers";
import { type CiteSource, parseCited, USER, useComposer } from "@overlord/core/chat/cite";
import { pathCandidates } from "@overlord/core/files/paths";
import { locale } from "@overlord/core/i18n/language";
import { useNowEvery } from "@overlord/core/now";
import { clockTime } from "@overlord/core/time";
import { useSearch } from "@tanstack/react-router";
import { cn } from "cn";
import { InfoIcon, TextQuoteIcon } from "lucide-react";
import { memo } from "react";
import { FileLinksProvider, useResolved } from "@/components/fileLinks";
import { ImageStrip, ImageThumb, numbered } from "@/components/ImageThumb";
import { Markdown } from "@/components/Markdown";
import { Bubble, BubbleContent } from "@/components/ui/bubble";
import { Button } from "@/components/ui/button";
import { ChipText } from "./Chip";
import { Cited } from "./Cited";
import { EventLine } from "./EventLine";
import { FLASH } from "./flash";
import { IrcLine } from "./IrcLine";
import { CHAT_TEXT } from "./text";
import { transcriptText } from "./transcript.i18n";

/**
 * A session's words as markdown, each path in them that overlordd says may be opened drawn as its link; `streaming`
 * while the words still arrive.
 */
function SessionText({
  session,
  text,
  streaming,
}: {
  readonly session: string;
  readonly text: string;
  readonly streaming: boolean;
}) {
  const { project } = useSearch({ strict: false });
  const resolved = useResolved(session, project, pathCandidates(text));
  return (
    <FileLinksProvider resolved={resolved}>
      <Markdown image={ImageThumb} streaming={streaming} text={text} />
    </FileLinksProvider>
  );
}

/** The longest notice that stays a plain line: past it, the line may cut the words and opens to them in full. */
const NOTICE_SHORT = 40;

/** How often a drawn time checks whether its day is still today. */
const DAY_CHECK_MS = 60_000;

/** When a message was said, read at `now`: the time, the day before it when that is not today, and both in full. */
function said(
  at: number,
  now: number,
): { readonly day: string | null; readonly time: string; readonly full: string } {
  const when = new Date(at);
  const today = when.toDateString() === new Date(now).toDateString();
  return {
    day: today ? null : when.toLocaleDateString(locale(), { day: "numeric", month: "short" }),
    full: when.toLocaleString(locale()),
    time: clockTime(at),
  };
}

/**
 * When it was said, as a `<time>`: the time today, the date and time before today; the full date and time on hover.
 * The date is its own `data-day` part, which a narrow event line keeps for its opened row (`EventLine`).
 */
export function When({ at, className }: { readonly at: number; readonly className?: string }) {
  // The step's start, not its rounded-up end: a step ahead, in a day's last minute today's messages would read as dated.
  const now = useNowEvery(DAY_CHECK_MS) - DAY_CHECK_MS;
  const time = said(at, now);
  return (
    <time
      className={cn("shrink-0 text-(length:--chat-micro) tabular-nums", className)}
      dateTime={new Date(at).toISOString()}
      title={time.full}
    >
      {time.day === null ? null : <span data-day="">{time.day} </span>}
      {time.time}
    </time>
  );
}

/**
 * Who said it and when; screen readers always hear both, so every message says who wrote it. `time` draws the time,
 * shown on hover or focus of the enclosing `group/said` and always on touch, where nothing hovers; `none` nothing.
 */
export function Said({
  at,
  show,
  who,
}: {
  readonly at: number | null;
  readonly show: "time" | "none";
  readonly who: string;
}) {
  if (show === "none" || at === null) {
    return (
      <p className="sr-only">
        {at === null ? who : `${who} · ${new Date(at).toLocaleString(locale())}`}
      </p>
    );
  }
  return (
    <p className="flex min-w-0 items-baseline gap-2 text-(length:--chat-meta) text-muted-foreground">
      <span className="sr-only">{who} · </span>
      <When
        at={at}
        className="opacity-0 transition-opacity group-focus-within/said:opacity-100 group-hover/said:opacity-100 pointer-coarse:opacity-100"
      />
    </p>
  );
}

/** The data a message's row carries for the selection's Cite (`CiteSelection`) and a citation's jump to it. */
function citeData(source: CiteSource): Record<string, string> {
  return {
    "data-cite-author": source.author,
    ...(source.at === null ? {} : { "data-cite-at": String(source.at) }),
    ...(source.key === null ? {} : { "data-cite-key": source.key }),
  };
}

/**
 * Cite the whole message: shown on hover or keyboard focus of its row. Not drawn on touch, where nothing hovers and an
 * unseen 44px button over the reply's first line would catch a scrolling thumb: a selection's Cite does it there
 * (`CiteSelection`).
 */
function CiteWhole({
  className,
  excerpt,
  source,
}: {
  readonly className?: string;
  readonly excerpt: string;
  readonly source: CiteSource;
}) {
  const { cite } = useComposer();
  return (
    <Button
      aria-label={transcriptText("citeThis")}
      className={cn(
        "opacity-0 group-focus-within/msg:opacity-100 group-hover/msg:opacity-100 pointer-coarse:hidden",
        className,
      )}
      onClick={() => cite({ excerpt, source })}
      size="icon-xs"
      title={transcriptText("citeInReply")}
      variant="outline"
    >
      <TextQuoteIcon />
    </Button>
  );
}

/**
 * One said thing: what was sent to the session (the user's words, Overlord's notices, another session's message) as a bubble
 * on the right, the session's as unboxed markdown inside its turn, a harness notice as one muted line. A bubble's time
 * shows on hover; a session's reply shows its time only when it `opens` its turn, as the turn's start; it is `streaming`
 * while its words still arrive.
 */
export const Message = memo(function Message({
  session,
  entry,
  opens = false,
  streaming = false,
}: {
  readonly session: string;
  readonly entry: TranscriptEntry;
  readonly opens?: boolean;
  readonly streaming?: boolean;
}) {
  if (entry.role === "notice") {
    // A short notice is a plain line; one the line would cut opens to its words in full.
    const long = entry.text.length > NOTICE_SHORT || entry.text.includes("\n");
    return (
      <EventLine
        detail={entry.text}
        icon={<InfoIcon />}
        openKey={entry.key ?? undefined}
        time={entry.at == null ? undefined : <When at={entry.at} />}
        title={entry.text}
        wraps={long}
      />
    );
  }
  if (entry.role === "irc") {
    // Another agent's message to the session (overlordd's notices included): one muted line, never the user's bubble.
    const from = entry.from ?? transcriptText("anotherAgent");
    return (
      <article className={cn("group/said group/msg min-w-0", FLASH)}>
        <IrcLine
          openKey={entry.key ?? undefined}
          peer={from}
          text={entry.text}
          time={entry.at == null ? undefined : <When at={entry.at} />}
        />
      </article>
    );
  }
  if (entry.role === "user") {
    // An answer to an ask drawn as a message (one steered into a running turn) reads as the user's answers, not its data.
    const { body, citations } = parseCited(answerWords(entry.text) ?? entry.text);
    const source = { at: entry.at ?? null, author: USER, key: entry.key ?? null };
    return (
      <article
        className={cn(
          "group/said group/msg relative flex min-w-0 flex-col items-start gap-1",
          FLASH,
        )}
        {...citeData(source)}
      >
        {entry.images === undefined ? null : (
          <ImageStrip
            className="justify-start"
            images={numbered(entry.images)}
            label={transcriptText("imagesSent")}
          />
        )}
        {body === "" && citations.length === 0 && entry.skill === undefined ? null : (
          // The bubble caps at the measure, so a long prompt reads at the width of the reply to it.
          // A prompt line, like a terminal's: left-aligned, the shell's `❯` in the margin, the owner's words after it.
          <Bubble align="start" className="w-full max-w-(--measure,48rem)" variant="muted">
            <BubbleContent
              className={cn(
                "relative flex flex-col gap-2 rounded-md border-border py-2 pr-3 pl-8",
                CHAT_TEXT,
              )}
            >
              <span
                aria-hidden="true"
                className="absolute top-2 left-3 font-mono font-semibold text-primary select-none"
              >
                ❯
              </span>
              {citations.map((citation, index) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: a citation is its place in the message.
                <Cited citation={citation} jump key={index} />
              ))}
              {body === "" && entry.skill === undefined ? null : (
                // The skill a `/skill:<name>` invoked leads the words typed after it, never the skill's own text.
                <p className="whitespace-pre-wrap [overflow-wrap:anywhere]" data-cite-text="">
                  <ChipText session={session} skill={entry.skill} text={body} />
                </p>
              )}
            </BubbleContent>
          </Bubble>
        )}
        {entry.text === "" && entry.images === undefined && entry.skill === undefined ? (
          <p className="text-(length:--chat-meta) text-muted-foreground">
            {transcriptText("imageGone")}
          </p>
        ) : null}
        {/* In the gap under the bubble, out of the flow: a row that only shows on hover leaves no dead space. */}
        <div className="absolute top-full right-0 mt-0.5 flex items-center gap-1">
          {body === "" ? null : <CiteWhole excerpt={body} source={source} />}
          <Said at={entry.at ?? null} show="time" who={transcriptText("toSession", { session })} />
        </div>
      </article>
    );
  }
  const source = { at: entry.at ?? null, author: session, key: entry.key ?? null };
  const shown = opens ? "time" : "none";
  return (
    <article
      className={cn(
        "group/said group/msg relative flex min-w-0 flex-col gap-1 [overflow-wrap:anywhere]",
        CHAT_TEXT,
        FLASH,
      )}
      // What the log's "Start of reply" goes back to.
      data-reply=""
      {...citeData(source)}
    >
      <div data-cite-text="">
        <SessionText session={session} streaming={streaming} text={entry.text} />
      </div>
      <CiteWhole
        className="absolute -top-2 right-0 bg-card shadow-xs"
        excerpt={entry.text}
        source={source}
      />
      <Said at={entry.at ?? null} show={shown} who={session} />
    </article>
  );
});

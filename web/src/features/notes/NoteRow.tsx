import type { PinView } from "@overlord/api/client/types.gen";
import { plainLine } from "@overlord/core/markdown/plainLine";
import { excerpt, untilLabel } from "@overlord/core/notes/lists";
import { noteCitation, noteQueueKey } from "@overlord/core/notes/noteCitation";
import { hasDetails, noteBody, useNoteExpanded } from "@overlord/core/notes/noteExpansion";
import {
  type ExpiryView,
  FRESH_HIGHLIGHT_MS,
  isFresh,
  type LevelView,
  levelView,
  noteExpiry,
  shortLink,
} from "@overlord/core/notes/noteView";
import { usePanel } from "@overlord/core/panel/context";
import { agoPast } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import {
  CheckIcon,
  ChevronRightIcon,
  ExternalLinkIcon,
  GitPullRequestIcon,
  ListTodoIcon,
  type LucideIcon,
  QuoteIcon,
  TerminalIcon,
  TicketIcon,
  TimerIcon,
} from "lucide-react";
import { useEffect, useState } from "react";
import { AnimatedItem } from "@/components/atoms/AnimatedList";
import { Button } from "@/components/atoms/Button";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/atoms/Collapsible";
import { LevelBars } from "@/components/atoms/LevelBars";
import { CopyButton } from "@/components/molecules/CopyButton";
import { Markdown, NoImage } from "@/components/organisms/Markdown";
import { useAppLinkClick } from "@/lib/appLink";
import { useCiteInMain } from "@/lib/cite/useCiteInMain";
import { copyText, useCopy } from "@/lib/copy";
import { postNotice } from "@/lib/notify";
import { MarkDone, NOTE_FOCUS } from "./MarkDone";

const UNTIL_ICONS: Readonly<Record<NonNullable<PinView["until"]>["kind"], LucideIcon>> = {
  pr: GitPullRequestIcon,
  ticket: TicketIcon,
  todo: ListTodoIcon,
};

/**
 * A note's card: neutral, and for critical and high the attention row's mark (a 2px left line in the tone's core colour
 * over a 40% tint of its soft fill), so the stack is quiet until a note needs the owner.
 */
const CARD_TONES: Readonly<Record<LevelView["tone"], string>> = {
  danger: "bg-destructive-soft/40 shadow-bar-danger",
  quiet: "bg-card",
  warn: "bg-warn-soft/40 shadow-bar-warn",
};

const ID_TONES: Readonly<Record<LevelView["tone"], string>> = {
  danger: "border-destructive-border",
  quiet: "border-border-strong",
  warn: "border-warn-border",
};

const GAUGE_TONES: Readonly<Record<LevelView["tone"], string>> = {
  danger: "text-destructive",
  quiet: "text-subtle-foreground",
  warn: "text-warn",
};

const EXPIRY_TONES: Readonly<Record<ExpiryView["tone"], string>> = {
  expired: "text-muted-foreground",
  plain: "text-foreground",
  quiet: "text-muted-foreground",
  soon: "font-semibold text-warn",
};

/**
 * An ID chip, the handle the owner cites in chat (a note's `S3`, a Blockers card's `B57`): one press copies it, and the
 * chip says "Copied" for a moment. `noun` names what it is the ID of, for its accessible name.
 */
export function NoteId({
  id,
  tone,
  noun = "note",
}: {
  readonly id: string;
  readonly tone: LevelView["tone"];
  readonly noun?: string;
}) {
  const { copied, copy } = useCopy("The ID couldn't be copied");
  return (
    <button
      aria-label={copied ? `Copied ${id}` : `Copy ${noun} ID ${id}`}
      className={`inline-flex h-6 shrink-0 items-center rounded-md border bg-card px-1.5 ${ID_TONES[tone]} font-mono text-xs font-medium text-foreground hover:bg-muted pointer-coarse:h-11 ${NOTE_FOCUS}`}
      data-slot="note-id"
      onClick={() => copy(id)}
      title="Copy ID"
      type="button"
    >
      {copied ? (
        <>
          <CheckIcon aria-hidden="true" className="mr-1 size-3" />
          Copied
        </>
      ) : (
        id
      )}
    </button>
  );
}

/**
 * What ends a note or a Blockers card by itself, in words beside its icon: `clears when #687 lands`. A null `label` is
 * a card nothing machine-checked ends, and `byHand` says so instead. One line cut with an ellipsis, its full text in
 * the title; with `wrap` the whole condition is shown at the surrounding text size and wraps, never cut (the Blockers
 * reader's box).
 */
export function ClearsWhen({
  icon: Icon,
  label,
  byHand = "clears only by hand",
  wrap = false,
}: {
  readonly icon: LucideIcon;
  readonly label: string | null;
  readonly byHand?: string;
  readonly wrap?: boolean;
}) {
  const text = label === null ? byHand : `clears when ${label}`;
  if (wrap) {
    return (
      <span className="inline-flex min-w-0 items-start gap-2" data-slot="clears-when">
        <Icon aria-hidden="true" className="mt-0.5 size-4 shrink-0" />
        <span className="min-w-0 text-pretty break-words">
          {`${text.charAt(0).toUpperCase()}${text.slice(1)}`}
        </span>
      </span>
    );
  }
  return (
    <span
      className="inline-flex min-w-0 items-center gap-1 text-xs text-muted-foreground"
      data-slot="clears-when"
      title={`${text.charAt(0).toUpperCase()}${text.slice(1)}`}
    >
      <Icon aria-hidden="true" className="size-3 shrink-0" />
      <span className="truncate">{text}</span>
    </span>
  );
}

/** How a note ends, in words: what clears it, else when it expires, quiet until close; nothing for a note that never ends. */
function Ends({ pin, now }: { readonly pin: PinView; readonly now: number }) {
  const { vocab } = usePanel();
  if (pin.until !== null) {
    return <ClearsWhen icon={UNTIL_ICONS[pin.until.kind]} label={untilLabel(pin.until, vocab)} />;
  }
  const expiry = noteExpiry(pin.expires, now);
  if (expiry === null) {
    return null;
  }
  return (
    <span
      className={`inline-flex items-center gap-1 text-xs tabular-nums ${EXPIRY_TONES[expiry.tone]}`}
      title={expiry.tone === "expired" ? "Expired" : `Expires ${expiry.text}`}
    >
      {expiry.tone === "soon" || expiry.tone === "plain" ? (
        <TimerIcon aria-hidden="true" className="size-3 shrink-0" />
      ) : null}
      <span className="sr-only">{expiry.tone === "expired" ? "" : "Expires "}</span>
      {expiry.text}
    </span>
  );
}

/** A pin's command in a block to select whole, with a labelled Copy that says "Copied". */
function Command({ cmd }: { readonly cmd: string }) {
  return (
    <div className="flex max-w-full min-w-0 items-start gap-1.5">
      <code className="flex min-w-0 flex-1 items-start gap-1.5 rounded-md bg-muted px-2 py-1.5 font-mono text-xs leading-relaxed whitespace-pre-wrap select-all [overflow-wrap:anywhere]">
        <TerminalIcon aria-hidden="true" className="mt-0.5 size-3 shrink-0 text-muted-foreground" />
        {cmd}
      </code>
      <CopyButton className="shrink-0" label={`command ${cmd}`} size="xs" text={cmd}>
        Copy
      </CopyButton>
    </div>
  );
}

/**
 * A note's Cite button, never disabled. With the main session's chat on screen it puts the note in its composer as a
 * cite block (`noteCitation`) and says "Cited" while it waits there (a second press does nothing more, so it never
 * replaces the comment written under it; taking the citation out of the composer brings the button back). On any other
 * page it keeps the citation for the chat, which takes it into its composer as it mounts, and goes to that chat. With no
 * main session yet there is no chat to cite into: it copies the note's ID and says so, to paste once one exists.
 */
function CiteNote({ pin }: { readonly pin: PinView }) {
  const main = useCiteInMain();
  const { vocab } = usePanel();
  const key = noteQueueKey(pin);
  const cited = main?.here === true && main.queued(key);
  const named = excerpt(plainLine(pin.title));
  const mainWord = word(vocab, "main-session");
  const noMain = `There is no ${mainWord} yet`;
  let hint = "Cite in the chat";
  if (main === null) {
    hint = `${noMain}: copies the note's ID to cite once there is one`;
  } else if (!main.here) {
    hint = "Go to the chat and cite this note there";
  } else if (cited) {
    hint = "Cited in the next message; remove it from the composer to undo";
  }
  const cite = (): void => {
    if (cited) {
      return;
    }
    if (main === null) {
      void copyText(pin.id).then(
        () =>
          postNotice({
            area: "Notes",
            body: `Note ${pin.id}'s ID is copied: paste it in the ${mainWord}'s chat once there is one.`,
            kind: "success",
            title: noMain,
          }),
        () =>
          postNotice({
            area: "Notes",
            body: `Cite note ${pin.id} in the ${mainWord}'s chat once there is one.`,
            kind: "error",
            title: noMain,
          }),
      );
    } else {
      main.cite(noteCitation(pin), key);
    }
  };
  return (
    <Button
      aria-label={cited ? `Cited ${pin.id}: ${named}` : `Cite ${pin.id}: ${named}`}
      aria-pressed={cited}
      className="shrink-0 text-muted-foreground"
      data-slot="note-cite"
      onClick={cite}
      size="xs"
      title={hint}
      variant="ghost"
    >
      {cited ? <CheckIcon aria-hidden="true" /> : <QuoteIcon aria-hidden="true" />}
      {cited ? "Cited" : "Cite"}
    </Button>
  );
}

/** One of a note's links: a page of this app opens in place, any other in a new tab, which it says. */
function NoteLink({ link }: { readonly link: string }) {
  const inApp = useAppLinkClick(link);
  const className = `inline-flex w-fit max-w-full min-w-0 items-center gap-1 text-xs text-primary underline underline-offset-2 pointer-coarse:min-h-11 ${NOTE_FOCUS}`;
  const words = <span className="min-w-0 truncate">{shortLink(link)}</span>;
  return inApp === null ? (
    <a className={className} href={link} rel="noreferrer" target="_blank" title={link}>
      {words}
      <ExternalLinkIcon aria-hidden="true" className="size-3 shrink-0" />
      <span className="sr-only">(opens in a new tab)</span>
    </a>
  ) : (
    <a className={className} href={link} onClick={inApp} title={link}>
      {words}
    </a>
  );
}

/** A note's body: its Markdown (minus a first paragraph that only repeats the title), its command and its links, each a block of its own. */
function NoteDetails({ pin, now }: { readonly pin: PinView; readonly now: number }) {
  const body = noteBody(pin);
  return (
    <div className="flex min-w-0 flex-col items-start gap-2.5 pt-1">
      {body === "" ? null : (
        <div
          className="min-w-0 max-w-prose text-sm leading-relaxed [--chat-para:0.6em] [overflow-wrap:anywhere] [text-wrap:pretty] [&_:not(pre)>code]:inline-block [&_:not(pre)>code]:max-w-full [&_:not(pre)>code]:align-bottom"
          data-slot="note-text"
        >
          <Markdown breaks image={NoImage} text={body} />
        </div>
      )}
      {pin.cmd === null ? null : <Command cmd={pin.cmd} />}
      {pin.links.length === 0 ? null : (
        <div className="flex max-w-full min-w-0 flex-col items-start gap-1">
          {pin.links.map((link) => (
            <NoteLink key={link} link={link} />
          ))}
        </div>
      )}
      {pin.created === null ? null : (
        <p className="text-2xs text-muted-foreground tabular-nums">
          Pinned {agoPast(pin.created, now)}
        </p>
      )}
    </div>
  );
}

/**
 * A note, one card on a stack. Its head is two lines: the title (two at most, plain selectable text) beside the done
 * check, and under it the ID chip (click to copy), the level (a four-bar gauge and its word; nothing for a note with no
 * level), how it ends and Cite.
 * The chevron is the only toggle (`aria-expanded`, `aria-controls`), so selecting the title never folds the card; its
 * body folds in the house 150ms (instant under reduced motion). A CRITICAL note, and one just added (highlighted for a
 * moment), starts open; a choice made by hand is kept for the session. A card with nothing to open has no chevron.
 */
export function NoteRow({ pin, now }: { readonly pin: PinView; readonly now: number }) {
  const [expanded, setExpanded] = useNoteExpanded(pin, now);
  const [highlighted, setHighlighted] = useState(() => isFresh(pin, now));
  useEffect(() => {
    if (!highlighted) {
      return;
    }
    const timer = setTimeout(() => setHighlighted(false), FRESH_HIGHLIGHT_MS);
    return () => clearTimeout(timer);
  }, [highlighted]);
  const openable = hasDetails(pin);
  const level = levelView(pin.level);
  return (
    <AnimatedItem
      aria-label={level.bars === 0 ? `Note ${pin.id}` : `Note ${pin.id}, ${level.word}`}
      as="li"
      className="py-1"
      itemKey={String(pin.id)}
    >
      <div
        className={`rounded-lg border border-border ${CARD_TONES[level.tone]} ${highlighted ? "ring-2 ring-ring/40" : ""} transition-shadow motion-reduce:transition-none`}
      >
        <Collapsible onOpenChange={setExpanded} open={openable && expanded}>
          <div className="flex items-start gap-1.5 p-2">
            {openable ? (
              <CollapsibleTrigger
                aria-label={`${expanded ? "Collapse" : "Expand"} note ${pin.id}`}
                className={`flex size-6 shrink-0 items-center justify-center text-muted-foreground hover:bg-muted hover:text-foreground pointer-coarse:size-11 ${NOTE_FOCUS}`}
                title={expanded ? "Collapse" : "Expand"}
              >
                <ChevronRightIcon
                  aria-hidden="true"
                  className={`size-4 transition-transform motion-reduce:transition-none ${expanded ? "rotate-90" : ""}`}
                />
              </CollapsibleTrigger>
            ) : (
              <span aria-hidden="true" className="size-6 shrink-0 pointer-coarse:size-11" />
            )}
            <div className="flex min-w-0 flex-1 flex-col gap-1.5">
              <span
                className="line-clamp-2 min-w-0 text-sm leading-6 font-medium text-foreground [overflow-wrap:anywhere]"
                data-slot="note-title"
                title={pin.title}
              >
                {pin.title}
              </span>
              <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                <NoteId id={pin.id} tone={level.tone} />
                {level.bars === 0 ? null : (
                  <span className="inline-flex items-center gap-1 text-xs text-muted-foreground">
                    <LevelBars
                      className={`size-4 ${GAUGE_TONES[level.tone]}`}
                      count={4}
                      filled={level.bars}
                    />
                    {level.word}
                  </span>
                )}
                <Ends now={now} pin={pin} />
                <CiteNote pin={pin} />
              </div>
            </div>
            <MarkDone pin={pin} />
          </div>
          <CollapsibleContent>
            <div className="pb-3 pr-2 pl-[2.375rem]">
              <NoteDetails now={now} pin={pin} />
            </div>
          </CollapsibleContent>
        </Collapsible>
      </div>
    </AnimatedItem>
  );
}

import type { AskJson } from "@overlord/api/client/types.gen";
import { peekAskDraft } from "@overlord/core/asks/drafts";
import { answerLines, parseAsk } from "@overlord/core/asks/parseForm";
import { useAskForm } from "@overlord/core/asks/useAskForm";
import { askChoices, type QuickChoice } from "@overlord/core/home/needs";
import { askIsStale } from "@overlord/core/notes/lists";
import { usePanel } from "@overlord/core/panel/context";
import { askHeadline, headlinePartIndex } from "@overlord/core/questions/waiting";
import { cn } from "cn";
import { useState } from "react";
import { Age } from "@/components/atoms/Age";
import { Alert, AlertDescription, AlertTitle } from "@/components/atoms/Alert";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";
import { Textarea } from "@/components/atoms/Textarea";
import { AskFormFields, DeclineAsk } from "@/features/asks/AskForm";
import { AskPartView } from "@/features/asks/AskPartView";
import { ActionCardBody } from "@/features/chat/ActionCardBody";
import { CiteItem } from "@/features/dashboard/CiteItem";
import { useHeldFailure } from "@/features/readers/heldAnswers";
import type { ReaderControls, ReaderView } from "@/features/readers/ReaderPush";
import { SEND_SHORTCUT } from "@/lib/keys";
import { ApprovalActions, ApprovalBody } from "./ApprovalReader";
import { waitedWords } from "./askKind";
import type { QuestionEntry } from "./questionEntries";
import { BOX, GoneActions, type ReaderContext } from "./ReaderParts";
import type { HeldAnswers } from "./useHeldAnswers";

/** The notes typed under a card ask, by ask id: kept while the owner reads other entries, like a form's draft. */
const cardNotes = new Map<number, string>();

/** The answer an ask's form holds so far, in words; "" when nothing was typed. Reads the draft, so it is current at click time. */
function draftText(ask: AskJson, project: string): string {
  if (ask.card !== undefined) {
    return cardNotes.get(ask.id) ?? "";
  }
  const parts = peekAskDraft(project, ask.id);
  return parts === undefined ? "" : answerLines(parts);
}

/**
 * The ask's prose and nothing else: a plain choice's options are the action bar's buttons, not form controls. The
 * first paragraph is the reader's title (`askHeadline`), so it is not repeated here.
 */
function AskProse({ ask }: { readonly ask: AskJson }) {
  const all = parseAsk(ask.html);
  const headline = headlinePartIndex(all);
  const parts = all.filter((part, at) => part.kind === "prose" && at !== headline);
  return (
    <div className="flex min-w-0 flex-col gap-3">
      {parts.map((part, at) => (
        <AskPartView
          disabled
          // biome-ignore lint/suspicious/noArrayIndexKey: the form fixes its parts.
          key={at}
          lead={at === 0 && headline < 0}
          onChange={() => undefined}
          part={part}
          problem={null}
          session={ask.session}
        />
      ))}
    </div>
  );
}

/** A form ask at the reader's width; every send is held (`answers.holdAsk`), and `locked` shows it read-only. */
function AskReaderForm({
  ask,
  answers,
  formId,
  locked,
}: {
  readonly ask: AskJson;
  readonly answers: HeldAnswers;
  readonly formId: string;
  readonly locked: boolean;
}) {
  const { project } = usePanel();
  const state = useAskForm({
    act: (action) => answers.holdAsk(ask, action.label, action.run),
    ask,
    project,
  });
  return <AskFormFields ask={ask} formId={formId} headlineShown locked={locked} state={state} />;
}

/** The optional note under a card's buttons, sent with the button pressed. */
function CardNote({ ask, locked }: { readonly ask: AskJson; readonly locked: boolean }) {
  const [note, setNote] = useState(() => cardNotes.get(ask.id) ?? "");
  return (
    <Textarea
      aria-label="Note (optional)"
      className="min-h-16 max-w-[68ch] text-sm"
      disabled={locked}
      onChange={(event) => {
        cardNotes.set(ask.id, event.target.value);
        setNote(event.target.value);
      }}
      placeholder="Note (optional)"
      value={note}
    />
  );
}

function formIdOf(ask: AskJson): string {
  return `ask-form-${ask.id}`;
}

/** What an ask's reader shows under its title: the urgent reason, the stale warning, a failed send, then the answer. */
function AskBody({
  ask,
  entry,
  context,
  gone,
}: {
  readonly ask: AskJson;
  readonly entry: QuestionEntry;
  readonly context: ReaderContext;
  readonly gone: boolean;
}) {
  const failure = useHeldFailure("questions", entry.id);
  const stale = askIsStale(ask, context.now);
  const quick = ask.card === undefined && askChoices(ask) !== null;
  return (
    <div className="flex min-w-0 flex-col gap-4 font-sans text-sm leading-relaxed">
      {ask.urgent === null ? null : (
        <div className={cn(BOX, "border-destructive-border bg-destructive-soft text-destructive")}>
          <strong className="font-semibold">Urgent.</strong> {ask.urgent}
        </div>
      )}
      {stale ? (
        <div className={cn(BOX, "border-warn-border bg-warn-soft text-warn")} data-stale="">
          Asked {waitedWords(ask.created, context.now)} ago. {ask.session} may have moved on since;
          answering still reaches it as a message.
        </div>
      ) : null}
      {failure === null ? null : (
        <Alert variant="destructive">
          <AlertTitle>Your answer didn't land</AlertTitle>
          <AlertDescription className="text-pretty">{failure}</AlertDescription>
        </Alert>
      )}
      {ask.card !== undefined ? (
        <>
          {ask.card.body === undefined ? null : (
            <ActionCardBody html={ask.card.body} title={ask.card.title} />
          )}
          <CardNote ask={ask} locked={gone} />
        </>
      ) : quick ? (
        <AskProse ask={ask} />
      ) : (
        <AskReaderForm answers={context.answers} ask={ask} formId={formIdOf(ask)} locked={gone} />
      )}
    </div>
  );
}

/** A card's recommended action is the primary button, one that cannot be undone the destructive one. */
function variantOf(choice: QuickChoice, primary: boolean): "default" | "destructive" | "outline" {
  if (choice.emphasis === "danger") {
    return "destructive";
  }
  return choice.emphasis === "default" && primary ? "default" : "outline";
}

/**
 * The action bar of an ask: its own choices (a card's actions or a plain choice's options) or Send, then Decline and
 * Cite. A stale ask has no primary button on purpose: the pause is meant. An ask settled elsewhere keeps Next and Copy.
 */
function AskActions({
  entry,
  ask,
  context,
  controls,
}: {
  readonly entry: QuestionEntry;
  readonly ask: AskJson;
  readonly context: ReaderContext;
  readonly controls: ReaderControls;
}) {
  const { answers, now, project } = context;
  const stale = askIsStale(ask, now);
  if (controls.gone) {
    return (
      <>
        <GoneActions controls={controls} text={() => draftText(ask, project)} />
        <CiteItem item={entry.item} />
      </>
    );
  }
  const choices = askChoices(ask);
  return (
    <>
      {choices === null ? (
        <Button
          aria-keyshortcuts={SEND_SHORTCUT.aria}
          data-reader-primary={stale ? undefined : ""}
          form={formIdOf(ask)}
          size="sm"
          type="submit"
          variant={stale ? "outline" : "default"}
        >
          Send <span className="text-xs opacity-70 max-sm:hidden">{SEND_SHORTCUT.shown}</span>
        </Button>
      ) : (
        choices.map((choice) => (
          <Button
            aria-label={choice.label}
            data-reader-primary={choice.emphasis === "default" && !stale ? "" : undefined}
            key={choice.label}
            onClick={() => {
              const said = ask.card === undefined ? "" : (cardNotes.get(ask.id) ?? "").trim();
              cardNotes.delete(ask.id);
              answers.answer(ask, `Answered ${ask.session}: ${choice.label}`, {
                data: said === "" ? choice.data : { ...choice.data, note: said },
                ...(ask.call == null ? {} : { lines: choice.lines }),
              });
            }}
            size="sm"
            type="button"
            variant={variantOf(choice, !stale)}
          >
            {choice.label}
          </Button>
        ))
      )}
      <DeclineAsk
        busy={false}
        declining={false}
        label="Decline…"
        onDecline={() => answers.answer(ask, `Declined ${ask.session}'s ask`, { cancelled: true })}
        session={ask.session}
      />
      <CiteItem item={entry.item} />
    </>
  );
}

/**
 * One Questions entry as the push frame's reader: the title and the meta line (who, how long ago, urgent), the body
 * (an ask's form, card or choice; an approval's call) and the pinned action bar. Asks reach their session as the
 * answer, approvals run once; every answer is held for 5 s with an Undo, so the reader moves on as the frame hides the
 * entry. An entry settled elsewhere keeps its locked body with Next question and Copy my draft.
 */
export function questionReaderView(
  entry: QuestionEntry,
  controls: ReaderControls,
  context: ReaderContext,
): ReaderView {
  const meta = (
    <>
      <span className="font-medium text-foreground">{entry.asker}</span>
      <Age at={entry.requested} now={context.now} verb="asked" />
      {entry.kind === "ask" && entry.ask.urgent !== null ? (
        <Badge variant="destructive">urgent</Badge>
      ) : null}
    </>
  );
  if (entry.kind === "ask") {
    return {
      actions: <AskActions ask={entry.ask} context={context} controls={controls} entry={entry} />,
      body: <AskBody ask={entry.ask} context={context} entry={entry} gone={controls.gone} />,
      heading: entry.ask.card?.title ?? (askHeadline(entry.ask.html) || entry.item.title),
      hint: `Your answer reaches ${entry.ask.session}.`,
      meta,
    };
  }
  return {
    actions: <ApprovalActions context={context} controls={controls} entry={entry} />,
    body: <ApprovalBody context={context} entry={entry} />,
    heading: entry.card.title,
    hint: "It runs once, as this exact call.",
    meta,
  };
}

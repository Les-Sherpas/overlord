import type { PromptBody } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { chipHint, chipSpoken, fromWire } from "@overlord/core/chat/chips";
import type { PendingCitation } from "@overlord/core/chat/cite";
import { completionEdit } from "@overlord/core/chat/completionEdit";
import { type Delivery, deliveryOf, streamingOf } from "@overlord/core/chat/delivery";
import { type Draft, draftKey } from "@overlord/core/chat/draft";
import type { ChatState } from "@overlord/core/chat/fold";
import type { Suggestion } from "@overlord/core/chat/suggestion";
import { useArmedStop } from "@overlord/core/chat/useArmedStop";
import { useBuiltins } from "@overlord/core/chat/useBuiltins";
import { useCatalog } from "@overlord/core/chat/useCatalog";
import { useCompletions } from "@overlord/core/chat/useCompletions";
import type { PredictionView } from "@overlord/core/chat/useComposerPrediction";
import { useComposerTools } from "@overlord/core/chat/useComposerTools";
import { useGhost } from "@overlord/core/chat/useGhost";
import { useSend } from "@overlord/core/chat/useSend";
import { useTicketWord } from "@overlord/core/chat/useTicketWord";
import { cn } from "cn";
import { CornerDownRightIcon } from "lucide-react";
import {
  type Dispatch,
  memo,
  type ReactNode,
  type SetStateAction,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { Spinner } from "@/components/ui/spinner";
import { useIsMobile } from "@/components/ui/use-mobile";
import { CatFloor } from "@/features/cats/CatStripGate";
import { postNotice } from "@/features/notify/notify";
import { WorkSlot } from "@/features/notify/WorkSlot";
import { ContextGauge } from "@/features/usage/ContextMeter";
import { ActionButton } from "./ActionButton";
import { FileChips, ImageChips } from "./AttachmentChips";
import { CompactDialog } from "./CompactDialog";
import { CitedList } from "./ComposerButtons";
import { Keys } from "./ComposerHint";
import { type AttachKind, AttachMenu, MoreMenu } from "./ComposerMenus";
import { onComposerKey } from "./composerKeys";
import { composerDrafts } from "./drafts";
import { GhostText } from "./GhostText";
import { ModelPicker } from "./ModelPicker";
import { NewConversationDialog } from "./NewConversationDialog";
import { RefCards } from "./RefCards";
import { RouteChooser, RouteControl } from "./RouteControl";
import { Suggestions, SuggestionsNotice } from "./Suggestions";
import { TargetLine } from "./TargetLine";
import { TreeDialog } from "./TreeDialog";
import { COMPOSER_TEXT } from "./text";
import { turnOf } from "./turn";
import { Underline } from "./Underline";
import { useAttachments } from "./useAttachments";
import { useChipEditor } from "./useChipEditor";
import { useChipHint } from "./useChipHint";
import { useGrowingBox } from "./useGrowingBox";
import { useSuggestionAnchor } from "./useSuggestionAnchor";

type Props = {
  readonly session: string;
  readonly project: string;
  /** The agent is running a turn: Enter steers it, Esc aborts it. */
  readonly busy: boolean;
  /** The turn's start and last row, for the target line; null when not known (a story, the first frame). */
  readonly chat: ChatState | null;
  /** Why nothing can be sent now (the session is not ready); null when it can. */
  readonly disabled: string | null;
  readonly prompt: (body: PromptBody) => Promise<unknown>;
  readonly abort: () => Promise<unknown>;
  /** Stops the running turn and sends a message the agent holds in its queue, now (`/queued/deliver`). */
  readonly deliver: (message: string, queue: "steering" | "followUp") => Promise<unknown>;
  /** The agent's leaf moved (`/tree`): the conversation is read again from where it is now. */
  readonly onRewound: () => void;
  /** Summarise the conversation, keeping what `instructions` names (none when empty). */
  readonly compact: (instructions: string) => Promise<unknown>;
  /** Start a new conversation in the session's agent; rejects when it refuses. */
  readonly startNew: () => Promise<unknown>;
  /** The slug of the ticket the session holds; null when it holds none. */
  readonly ticket: string | null;
  /** The session isn't running: its model, thinking and conversation actions are not drawn, only a draft box. */
  readonly stopped: boolean;
  /** The excerpts the next message cites, in the order they were cited; the page owns them (`useComposer`). */
  readonly cited: readonly PendingCitation[];
  readonly setCited: Dispatch<SetStateAction<readonly PendingCitation[]>>;
  /** omp's proposed next message, drawn as ghost text in the empty box; none when absent. */
  readonly prediction?: PredictionView | undefined;
  /** On a phone, the chat's view switches (`ChatViewItems`), rows of the "…" door since the head has no room for them. */
  readonly view?: ReactNode;
};

/** What the box invites: a draft while the session is down, a steer during a turn, else a message. */
function placeholderOf(session: string, stopped: boolean, busy: boolean): string {
  if (stopped) {
    return `Draft a message to ${session}…`;
  }
  return busy ? `Steer ${session}'s running turn…` : `Message ${session}…`;
}

/**
 * What the user writes to the session, as the command bar (design B): a target line over the bar saying who and what is
 * running, the input behind a `⟩` sigil, the model and thinking level as chips under it, then the control row — attach
 * and more, the route (Steer / Queue / Stop & send, with the queue's counts), and one action whose label is the
 * destination and whose key is Enter — and one line under it saying what Enter will do. `/`, `@` and `$` still
 * complete as the agent reads them, pasted or dropped images and files ride along, and the excerpts it cites
 * (`cite.ts`) go with the message.
 *
 * Enter sends (steers while a turn runs), Ctrl+Enter or Ctrl+Q queues a follow-up, Esc aborts, Shift+Enter is a new
 * line; the route control chooses a destination for the next message alone, and Stop & send stops the turn after
 * admitting the message.
 */
export const Composer = memo(function Composer({
  abort,
  session,
  busy,
  chat,
  cited,
  compact,
  deliver,
  disabled,
  project,
  onRewound,
  prediction,
  prompt,
  setCited,
  startNew,
  stopped,
  ticket: heldTicket,
  view,
}: Props) {
  const [error, setError] = useState<string | null>(null);
  // The destination chosen by clicking the route control; Stop & send lasts one message, so a send clears it back.
  const [chosen, setChosen] = useState<Delivery | null>(null);
  const route = deliveryOf(chosen, busy);
  // A phone has no footer strip: the context it would show sits in this row instead.
  const phone = useIsMobile();
  // The draft this chat was left with, read once: the box, attachments and excerpts start from it.
  const draftAt = draftKey(project, session);
  const [kept] = useState(() => composerDrafts.load(draftAt));
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const attachments = useAttachments(session, project, setError, kept);
  const { files, images } = attachments;
  const { armed, armOrStop, disarm } = useArmedStop(abort, setError);
  const builtins = useBuiltins({
    busy,
    compact,
    onCompacted: () =>
      postNotice({
        area: "Chat",
        kind: "success",
        session,
        title: `${session}'s conversation is summarised`,
      }),
    onStarted: () =>
      postNotice({
        area: "Chat",
        kind: "success",
        session,
        title: `${session} started a new conversation`,
      }),
    report: setError,
    startNew,
    ticket: heldTicket,
  });
  const input = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const hint = useId();
  const chipList = useId();
  const chipHintId = useId();
  const menu = useId();
  const tickets = useTicketWord(project, { many: true });
  const live = disabled === null;
  const catalog = useCatalog(session, project, live);
  const chips = useChipEditor(input, catalog, kept);
  const { editor, load, replace, write } = chips;
  const { caret, highlight, refs, text } = editor;
  useGrowingBox(input, text);
  const hinting = useChipHint(refs, caret);
  const tools = useComposerTools(session, project, live && !stopped);
  const { empty, holding, send } = useSend({
    // A prompt that lands after the user left the page clears the draft the box no longer shows.
    clear: () => {
      write("", 0);
      // Only the draft this instance left: The user may have come back and written another since.
      if (!mounted.current && composerDrafts.load(draftAt) === lastSaved.current) {
        composerDrafts.forget(draftAt);
      }
    },
    cited,
    disabled,
    drawnText: chips.drawnText,
    dropFiles: attachments.dropFiles,
    dropImages: attachments.dropImages,
    files,
    images,
    prompt,
    refs,
    run: builtins.run,
    setCited,
    setError,
    text,
  });
  const { items, label, mention, notice, slash, ticket, trigger } = useCompletions(
    session,
    project,
    editor,
    live,
  );
  const at = Math.max(0, Math.min(highlight, items.length - 1));
  const ghost = useGhost(prediction, {
    empty,
    open: live && !stopped && !busy,
  });
  const ghostId = useId();
  const acceptGhost = () => {
    const proposed = ghost.accept();
    if (proposed !== null) {
      write(proposed, proposed.length);
      input.current?.focus();
    }
  };
  const anchor = useSuggestionAnchor(
    input,
    items.length > 0 || notice !== null ? trigger : null,
    editor,
  );

  // A citation added from the transcript or an artifact, or one that replaced its unsent answer: the user writes what it is
  // about next. Removing one moves nothing.
  const citedIds = useRef(new Set(cited.map((c) => c.id)));
  useEffect(() => {
    const added = cited.some((c) => !citedIds.current.has(c.id));
    citedIds.current = new Set(cited.map((c) => c.id));
    if (added) {
      input.current?.focus();
    }
  }, [cited]);

  // The excerpts the draft cited come back ahead of any cited since.
  // biome-ignore lint/correctness/useExhaustiveDependencies: once, on mount: the draft read then.
  useEffect(() => {
    if (kept !== null && kept.cited.length > 0) {
      setCited((now) => [
        ...kept.cited,
        ...now.filter((c) => !kept.cited.some((k) => k.id === c.id)),
      ]);
    }
  }, []);
  // Every change is the chat's draft at once: leaving the page keeps it, and a send, which empties it, forgets it.
  const { imageBlobs } = attachments;
  const lastSaved = useRef<Draft | null>(null);
  useEffect(() => {
    const draft: Draft = {
      caret,
      cited,
      files: files.filter((f) => f.path !== null),
      images: images.length === 0 ? [] : imageBlobs(),
      refs,
      text,
    };
    composerDrafts.save(draftAt, draft);
    lastSaved.current = composerDrafts.load(draftAt);
  }, [draftAt, caret, cited, files, images, imageBlobs, refs, text]);

  // A send chosen through the route goes once: Stop & send is not a mode, so the next message defaults to Steer again.
  useEffect(() => {
    if (!busy) {
      setChosen(null);
    }
  }, [busy]);

  const choose = (item: Suggestion) => {
    const edit = completionEdit(
      item,
      slash?.start ?? mention?.start ?? ticket?.start ?? caret,
      caret,
      text,
    );
    replace(edit.start, edit.end, edit.insert, edit.chip === undefined ? {} : { chip: edit.chip });
  };
  /**
   * Sends `raw` to `delivery`, and goes back to the default destination only once it went (a refusal keeps the user's
   * choice). Stop & send enters the message as a steer and, once the agent took it, delivers it with the server's atomic
   * abort-and-prompt: the turn is never stopped for a message that did not go.
   */
  const deliverTo = (raw: string, delivery: Delivery | null) => {
    const admitted =
      delivery === "stop"
        ? (message: string) => {
            deliver(message, "steering").catch((thrown: unknown) => setError(messageOf(thrown)));
          }
        : undefined;
    if (send(raw, streamingOf(delivery), admitted) && raw === text) {
      setChosen(null);
    }
  };
  // Stop & send with nothing to send is the stop itself: its first press arms, its second stops the turn.
  const press = () => {
    if (route === "stop" && empty) {
      armOrStop("button");
    } else {
      deliverTo(text, route);
    }
  };
  useEffect(() => {
    if (armed !== null && (!busy || (armed === "button" && route !== "stop"))) {
      disarm();
    }
  });
  const armLine =
    armed === "key"
      ? "Press Esc again to stop the turn"
      : armed === "button"
        ? "Press again to stop the turn"
        : null;

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: dropping a file anywhere on the composer attaches it.
    <div
      className="@container relative flex w-full flex-col"
      // The shell's tab bar stands down while the focus is anywhere in here: the keyboard is up (`Shell.tsx`).
      data-composer=""
      onDragOver={(event) => {
        if (event.dataTransfer.types.includes("Files")) {
          event.preventDefault();
        }
      }}
      onDrop={(event) => attachments.onDrop(event, disabled)}
    >
      <CatFloor />
      <WorkSlot />
      <TargetLine phone={phone} session={session} turn={turnOf(chat, stopped)} />
      {/* A disabled Send is the resting state of an empty box, never a reason to grey the whole surface. */}
      {/* biome-ignore lint/a11y/useSemanticElements: a fieldset's own box model would break the bar's layout. */}
      <div
        className={cn(
          "relative flex w-full flex-col rounded-md border border-field bg-card transition-[border-color,box-shadow] duration-(--motion-duration) ease-(--ease-out)",
          "has-[[data-slot=input-group-control]:focus-visible]:border-primary has-[[data-slot=input-group-control]:focus-visible]:shadow-[0_0_0_1px_var(--primary)]",
          error === null ? null : "border-destructive-border",
        )}
        role="group"
        aria-label={`Message ${session}`}
      >
        <CitedList cited={cited} setCited={setCited} />
        {images.length === 0 && files.length === 0 ? null : (
          <div className="flex w-full flex-col gap-1.5 px-2 pt-2">
            <ImageChips
              images={images}
              remove={attachments.removeImage}
              retry={attachments.retryImage}
            />
            <FileChips files={files} remove={attachments.removeFile} />
          </div>
        )}
        {/* A press on the row's padding or the prompt focuses the box, whose own target is one line tall; the box itself
            stays the control a keyboard and a screen reader reach, and a press inside its frame (a suggestion, a chip)
            is that control's own. */}
        <div
          className="flex items-start gap-2 px-3 pt-2.25 pb-1.5"
          onPointerDown={(event) => {
            const prompt = event.currentTarget.firstElementChild;
            if (
              event.target === event.currentTarget ||
              (event.target instanceof Node && prompt?.contains(event.target) === true)
            ) {
              event.preventDefault();
              input.current?.focus();
            }
          }}
        >
          <span aria-hidden="true" className="shrink-0 pt-0.5 text-primary">
            {busy ? (
              <CornerDownRightIcon className="size-3.75" />
            ) : (
              // The shell's prompt, in the mono: the box is where the owner types.
              <span className="font-mono text-base leading-none font-semibold">❯</span>
            )}
          </span>
          <div className="relative min-w-0 flex-1" ref={hinting.frame}>
            {items.length === 0 && notice !== null ? (
              <SuggestionsNotice anchor={anchor} notice={notice} />
            ) : null}
            {items.length === 0 ? null : (
              <Suggestions
                anchor={anchor}
                choose={choose}
                highlight={at}
                id={menu}
                items={items}
                label={label}
              />
            )}
            {refs.length === 0 ? null : (
              <RefCards
                catalog={catalog}
                marks={hinting.marks}
                mirror={chips.mirror}
                refs={refs}
                text={text}
              />
            )}
            {/* The chips' names, for a screen reader: the layer that draws them is hidden from it. */}
            <span className="sr-only" id={chipList}>
              {refs.length === 0
                ? null
                : `Chips: ${refs.map((r) => chipSpoken(r.chip, catalog)).join(", ")}`}
            </span>
            {hinting.hinted === undefined || hinting.hintAt === null ? null : (
              <div
                className="pointer-events-none absolute z-pane-popover w-max max-w-xs -translate-y-full rounded-md bg-foreground px-3 py-1.5 text-xs text-background shadow-md"
                id={chipHintId}
                role="tooltip"
                // The frame may be narrower than the tip: it never reaches past the composer's right edge.
                style={{
                  left: hinting.hintAt.left,
                  top: hinting.hintAt.top - 6,
                  maxWidth: `max(4rem, calc(100% - ${Math.max(0, hinting.hintAt.left)}px))`,
                }}
              >
                {chipHint(hinting.hinted.chip, catalog)}
              </div>
            )}
            <textarea
              aria-activedescendant={items.length === 0 ? undefined : `${menu}-${at}`}
              aria-autocomplete="list"
              aria-controls={items.length === 0 ? undefined : menu}
              aria-describedby={[
                hint,
                chipList,
                hinting.hinted === undefined ? null : chipHintId,
                ghost.text === null ? null : ghostId,
              ]
                .filter((id) => id !== null)
                .join(" ")}
              aria-expanded={items.length > 0}
              aria-haspopup="listbox"
              aria-label="Message"
              className={cn(
                "relative block max-h-[5lh] min-h-7.5 w-full min-w-0 resize-none border-0 bg-transparent p-0 shadow-none outline-none ring-0 placeholder:text-subtle-foreground focus-visible:ring-0 disabled:bg-transparent",
                COMPOSER_TEXT,
              )}
              data-chat-text=""
              data-slot="input-group-control"
              onBlur={hinting.onBlur}
              onChange={chips.onChange}
              onCopy={chips.onCopy}
              onCut={chips.onCut}
              onFocus={hinting.onFocus}
              onKeyDown={(event) =>
                onComposerKey(
                  {
                    acceptGhost,
                    armOrStop,
                    at,
                    busy,
                    choose,
                    dismiss: () => chips.dispatch({ type: "dismiss" }),
                    dismissGhost: ghost.dismiss,
                    ghost: ghost.text,
                    highlight: (index) => chips.dispatch({ index, type: "highlight" }),
                    items,
                    route,
                    send: deliverTo,
                    slash,
                    text,
                    ticket,
                  },
                  event,
                )
              }
              onPaste={attachments.onPaste}
              onPointerLeave={hinting.onPointerLeave}
              onPointerMove={hinting.onPointerMove}
              onScroll={chips.onScroll}
              onSelect={chips.onSelect}
              placeholder={ghost.text === null ? placeholderOf(session, stopped, busy) : ""}
              ref={input}
              role="combobox"
              rows={1}
              value={text}
            />
            {ghost.text === null ? null : (
              <>
                <GhostText onAccept={acceptGhost} text={ghost.text} />
                <span className="sr-only" id={ghostId}>
                  Suggested next message: {ghost.text}. Press Tab to insert it
                  <span className="hidden pointer-coarse:inline">, or use the Use button</span>.
                </span>
              </>
            )}
          </div>
        </div>
        <div className="flex min-w-0 items-center gap-0.5 border-t border-border-faint px-1.5 pt-1 pb-1.5">
          <AttachMenu
            disabled={!live}
            onPick={(kind: AttachKind) => {
              if (kind === "folder") {
                replace(text.length, text.length, text === "" || /\s$/u.test(text) ? "@" : " @");
                input.current?.focus();
              } else if (picker.current !== null) {
                picker.current.accept = kind === "image" ? "image/*" : "";
                picker.current.click();
              }
            }}
          />
          <input
            aria-label="Files to attach"
            className="hidden"
            multiple
            onChange={(event) => {
              const chosenFiles = [...(event.currentTarget.files ?? [])];
              event.currentTarget.value = "";
              attachments.attach(chosenFiles);
            }}
            ref={picker}
            tabIndex={-1}
            type="file"
          />
          <MoreMenu builtins={builtins} live={live} stopped={stopped} view={view} />
          {stopped || !live ? null : (
            <ModelPicker
              composer={input}
              disabled={!live}
              live={tools.modelName}
              onClose={() => builtins.model.setOpen(false)}
              onOpen={() => builtins.model.setOpen(true)}
              open={builtins.model.open}
              project={project}
              query={builtins.model.query}
              served={tools.served}
              session={session}
              setQuery={builtins.model.setQuery}
              thinking={tools.thinking}
            />
          )}
          {/* Mounted before it speaks, so a screen reader announces it. */}
          <span className="flex items-center gap-1.5 text-xs empty:hidden" role="status">
            {builtins.compact.compacting ? (
              <>
                <Spinner aria-hidden="true" className="size-3.5" />
                Summarising…
              </>
            ) : null}
          </span>
          <span className="flex-1" />
          {/* A phone's running turn gives the share's room to the destination's word. */}
          {phone && !stopped && !busy ? <ContextGauge project={project} session={session} /> : null}
          {phone ? (
            <RouteChooser busy={busy} disabled={!live} onChange={setChosen} value={route} />
          ) : (
            <RouteControl busy={busy} disabled={!live} onChange={setChosen} value={route} />
          )}
          <span className="ml-1.5" />
          <ActionButton
            armed={armed === "button"}
            blocked={!live || holding !== null || (empty && route !== "stop")}
            holding={holding}
            onPress={press}
            route={route}
          />
        </div>
      </div>
      <Underline
        armLine={armLine}
        disabled={disabled}
        error={error}
        holding={empty ? null : holding}
        id={hint}
        idleKeys={<Keys tickets={tickets} />}
        onDismiss={() => setError(null)}
        route={route}
      />
      <CompactDialog session={session} compact={builtins.compact} />
      <NewConversationDialog session={session} newConversation={builtins.newConversation} />
      <TreeDialog
        session={session}
        onEditorText={(editorText) => {
          // A rewound message comes back as the agent holds it: its chips as wire text, made chips again.
          const back = fromWire(editorText, catalog);
          load(back.text, back.refs);
        }}
        onOpenChange={builtins.tree.setOpen}
        onRewound={onRewound}
        open={builtins.tree.open}
        project={project}
      />
    </div>
  );
});

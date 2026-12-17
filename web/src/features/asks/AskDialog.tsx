import { closedMessage, type PendingAsk } from "@overlord/core/asks/reply";
import { useAskForm } from "@overlord/core/asks/useAskForm";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import type { Act } from "@overlord/core/panel/actions";
import { usePanel } from "@overlord/core/panel/context";
import { agoPast } from "@overlord/core/time";
import { MOTION_EASE_MOVE, MOTION_FAST_MS, MOTION_SLOW_MS } from "@overlord/core/tokens/motion";
import { word } from "@overlord/core/vocab";
import {
  type ReactNode,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";
import { SessionLink } from "@/components/panel/SessionLink";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { isSendChord, SEND_SHORTCUT } from "@/lib/keys";
import { useReducedMotion } from "@/lib/motion";
import { AskPartView } from "./AskControl";
import { askDialogText } from "./AskDialog.i18n";

/** Busy controls keep focus (so it never falls to the page) and look disabled. */
const BUSY = "data-disabled:opacity-50 data-disabled:cursor-not-allowed";

/**
 * The control to focus in the first of `form`'s parts matching `selector` that has one: a group's checked radio,
 * else its first enabled input. The dialog's header link never takes first focus.
 */
export function controlIn(form: HTMLFormElement | null, selector: string): HTMLElement | null {
  for (const part of form?.querySelectorAll(selector) ?? []) {
    const control =
      part.querySelector<HTMLElement>('input[type="radio"]:checked:not(:disabled)') ??
      part.querySelector<HTMLElement>(":is(input, select, textarea):not(:disabled)");
    if (control !== null) {
      return control;
    }
  }
  return null;
}

/** Where the footer's left side says how far the form is: what to fix once Send was refused, else what is answered. */
function Progress({
  questions,
  done,
  problems,
}: {
  readonly questions: number;
  readonly done: number;
  readonly problems: number;
}) {
  const place = "order-first w-full text-right text-xs sm:order-none sm:w-auto";
  if (problems > 0) {
    // Each problem is drawn under its control, and Send moves focus to the first; the alert says how many.
    return (
      <p className={`${place} text-destructive`} role="alert">
        {askDialogText("needFixing", { n: problems })}
      </p>
    );
  }
  return questions < 2 ? null : (
    <p className={`${place} text-muted-foreground tabular-nums`}>
      {askDialogText("answered", { done, questions })}
    </p>
  );
}

/**
 * The dialog's way out: Send and, set apart and drawn as danger, "Decline to answer…", which asks before it ends the
 * ask (as text under a finger, so the footer keeps one slab). Busy buttons keep focus. Once the ask is settled
 * elsewhere only Close is left, and it takes focus from the controls that just froze.
 */
function AskFooter({
  session,
  open,
  sending,
  progress,
  onClose,
  onDecline,
}: {
  readonly session: string;
  readonly open: boolean;
  readonly sending: "answer" | "decline" | null;
  readonly progress: ReactNode;
  readonly onClose: () => void;
  readonly onDecline: () => void;
}) {
  const [declining, setDeclining] = useState(false);
  const keep = useRef<HTMLButtonElement>(null);
  const decline = useRef<HTMLButtonElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  const busy = sending !== null;
  const footer = "flex-row flex-wrap items-center justify-end";
  useEffect(() => {
    if (!open) {
      close.current?.focus();
    }
  }, [open]);
  if (!open) {
    return (
      <DialogFooter className={footer}>
        <Button onClick={onClose} ref={close} type="button" variant="outline">
          {askDialogText("close")}
        </Button>
      </DialogFooter>
    );
  }
  if (declining) {
    return (
      <DialogFooter className={footer}>
        <p className="w-full text-sm text-pretty [overflow-wrap:anywhere] sm:mr-auto sm:w-auto">
          {askDialogText("declineAsk", { session })}
        </p>
        <Button
          className={BUSY}
          disabled={busy}
          focusableWhenDisabled
          onClick={() => {
            flushSync(() => setDeclining(false));
            decline.current?.focus();
          }}
          ref={keep}
          type="button"
          variant="outline"
        >
          {askDialogText("keep")}
        </Button>
        <Button
          className={BUSY}
          disabled={busy}
          focusableWhenDisabled
          onClick={onDecline}
          type="button"
          variant="destructive"
        >
          {askDialogText(sending === "decline" ? "declining" : "decline")}
        </Button>
      </DialogFooter>
    );
  }
  return (
    <DialogFooter className={footer}>
      <Button
        className={`mr-auto pointer-coarse:border-transparent pointer-coarse:bg-transparent pointer-coarse:px-1 ${BUSY}`}
        disabled={busy}
        focusableWhenDisabled
        onClick={() => {
          flushSync(() => setDeclining(true));
          keep.current?.focus();
        }}
        ref={decline}
        type="button"
        variant="destructive"
      >
        {askDialogText("declineToAnswer")}
      </Button>
      {progress}
      <Button
        aria-keyshortcuts={SEND_SHORTCUT.aria}
        className={`min-w-24 ${BUSY}`}
        disabled={busy}
        focusableWhenDisabled
        type="submit"
      >
        {sending === "answer" ? (
          askDialogText("sending")
        ) : (
          <>
            {askDialogText("send")}
            <span aria-hidden="true" className="hidden pointer-fine:inline">
              <kbd className="font-sans font-normal">{SEND_SHORTCUT.shown}</kbd>
            </span>
          </>
        )}
      </Button>
    </DialogFooter>
  );
}

/** The scroll pane's state: which edges hide more of the form, and whether the chrome leaves it too little room. */
type Pane = { readonly above: boolean; readonly below: boolean; readonly compact: boolean };

/** The fade on each edge that hides more of the form, so a form cut between two questions never looks finished. */
function fadeOf({ above, below }: Pane): string | undefined {
  if (!above && !below) {
    return undefined;
  }
  // i18n-ignore: a CSS mask
  return `linear-gradient(to bottom, transparent 0, black ${above ? "1.5rem" : "0"}, black calc(100% - ${below ? "1.5rem" : "0px"}), transparent 100%)`;
}

/**
 * The pane's edges and room, measured after every render (an error line or a reply alert changes them) and on
 * scroll and resize. Compact once the header and footer would take more than 45% of the room the dialog has, as at
 * 200% text or a phone on its side: the header then scrolls with the form and only the footer stays.
 */
function usePane(form: RefObject<HTMLFormElement | null>) {
  const pane = useRef<HTMLDivElement>(null);
  const header = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<Pane>({ above: false, below: false, compact: false });
  // It reads only refs and the state setter, so one function serves every render, the observer and the listener.
  const [measure] = useState(() => () => {
    const el = pane.current;
    if (el === null) {
      return;
    }
    const footer = form.current?.querySelector<HTMLElement>("[data-slot=dialog-footer]");
    const room = window.innerHeight - 32;
    const chrome = (header.current?.offsetHeight ?? 0) + (footer?.offsetHeight ?? 0);
    const next: Pane = {
      above: el.scrollTop > 1,
      below: el.scrollTop + el.clientHeight < el.scrollHeight - 1,
      compact: chrome > room * 0.45,
    };
    setState((was) =>
      was.above === next.above && was.below === next.below && was.compact === next.compact
        ? was
        : next,
    );
  });
  const [observer] = useState(() =>
    typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure),
  );
  // The pane's own box, and each part in it: a part that grows changes what is hidden, not the capped pane. The
  // dialog's portal mounts the pane after the dialog's own render, so it is watched as it attaches, and after each
  // render (parts come and go).
  const [attach] = useState(() => (el: HTMLDivElement | null) => {
    pane.current = el;
    for (const node of [el, ...(el?.children ?? [])]) {
      if (node instanceof Element) {
        observer?.observe(node);
      }
    }
    measure();
  });
  useLayoutEffect(() => attach(pane.current));
  useEffect(() => {
    window.addEventListener("resize", measure);
    return () => {
      window.removeEventListener("resize", measure);
      observer?.disconnect();
    };
  }, [measure, observer]);
  return { attach, header, measure, state };
}

/**
 * The dialog's heading: the form's own title when it opens with one, else "Answer <session>"; when it was asked, by
 * whom when the title does not say, and while the ask is open, that closing keeps it and how many more wait. The task
 * the session runs follows its name ("Answer Ann (Fix the login redirect)"), since the Tasks table never names sessions.
 */
function AskHeading({
  ask,
  title,
  task,
  open,
  more,
  onNext,
  ref,
}: {
  readonly ask: PendingAsk;
  readonly title: string | null;
  readonly task: string | null;
  readonly open: boolean;
  readonly more: number;
  readonly onNext: (() => void) | undefined;
  readonly ref: RefObject<HTMLDivElement | null>;
}) {
  const { vocab } = usePanel();
  const since = agoPast(ask.created, useNowEvery(AGE_STEP_MS));
  const others =
    open && more > 0 && onNext !== undefined ? (
      <p className="flex flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
        <span className="tabular-nums">{askDialogText("more", { n: more })}</span>
        <Button onClick={onNext} size="xs" type="button" variant="link">
          {askDialogText("openNext")}
        </Button>
      </p>
    ) : null;
  const when = since === "" ? "" : `${since} `;
  let asked: ReactNode = since === "" ? null : askDialogText("asked", { since });
  if (title !== null) {
    asked = askDialogText.rich("askedBy", {
      link: () => (
        <SessionLink session={ask.session} className="pointer-coarse:py-3">
          {ask.session}
        </SessionLink>
      ),
      session: word(vocab, "session"),
      task: task === null ? "" : ` (${task})`,
      when,
    });
  }
  return (
    <DialogHeader className="pointer-coarse:pr-12" ref={ref}>
      <DialogTitle className="min-w-0 text-pretty [overflow-wrap:anywhere]">
        {title ?? (
          <>
            {askDialogText.rich("answer", {
              link: () => (
                <SessionLink session={ask.session} className="underline underline-offset-3">
                  {ask.session}
                </SessionLink>
              ),
            })}
            {task === null ? null : (
              <span className="font-normal text-muted-foreground"> ({task})</span>
            )}
          </>
        )}
      </DialogTitle>
      <DialogDescription className="text-pretty [overflow-wrap:anywhere]">
        {asked}
        {open ? askDialogText("closingKeeps") : null}
      </DialogDescription>
      {others}
    </DialogHeader>
  );
}

/** The control an ask's form focuses first: its first question's, else Send, else the footer's first button. */
function firstFocus(form: HTMLFormElement | null): HTMLElement | null {
  return (
    controlIn(form, "[data-part]") ??
    form?.querySelector<HTMLElement>('button[type="submit"]') ??
    form?.querySelector<HTMLElement>("[data-slot=dialog-footer] button") ??
    null
  );
}

/** The old ask's form as it stood when the next one replaced it, measured in the dialog's box. */
type Leaving = {
  readonly node: HTMLFormElement;
  readonly top: number;
  readonly left: number;
  readonly width: number;
  readonly height: number;
  readonly scroll: number;
  readonly box: number;
  readonly opacity: string;
  readonly transform: string;
};

/** What the dialog's frame lends each ask's form: the form's ref, the dialog's way out, and the form's leaving. */
type Frame = {
  readonly form: RefObject<HTMLFormElement | null>;
  readonly dismiss: RefObject<() => void>;
  readonly height: { current: Animation | null };
  readonly leave: (node: HTMLFormElement) => void;
};

/** The next ask arrives once the old one has mostly gone (DESIGN.md, Motion). */
const ENTER_DELAY_MS = 60;
const EASE_MOVE = `cubic-bezier(${MOTION_EASE_MOVE.join(", ")})`;

/**
 * One step from the old ask to the next in the dialog's `box`: the old form, already out of React's tree, comes back
 * where it stood, inert, and leaves 12 px to the left as it fades; the next arrives from 12 px to the right; the box's
 * height follows. For a reader who asked for less motion, both only fade and the height changes at once.
 */
function step(
  box: HTMLElement,
  from: Leaving,
  next: HTMLFormElement,
  { still, run }: { readonly still: boolean; readonly run: { current: Animation | null } },
): void {
  // A step inside the last one's 240 ms must measure the box at rest, not at the height the last animation reached.
  run.current?.cancel();
  const height = box.offsetHeight;
  const { node } = from;
  node.setAttribute("inert", "");
  node.setAttribute("aria-hidden", "true");
  Object.assign(node.style, {
    height: `${from.height}px`,
    left: `${from.left}px`,
    pointerEvents: "none",
    position: "absolute",
    top: `${from.top}px`,
    width: `${from.width}px`,
  });
  box.prepend(node);
  const pane = node.querySelector("[data-slot=ask-pane]");
  if (pane !== null) {
    pane.scrollTop = from.scroll;
  }
  const gone = node.animate(
    still
      ? [{ opacity: from.opacity }, { opacity: 0 }]
      : [
          { opacity: from.opacity, transform: from.transform },
          { opacity: 0, transform: "translateX(-12px)" },
        ],
    { duration: MOTION_FAST_MS, easing: EASE_MOVE, fill: "forwards" },
  );
  gone.onfinish = () => node.remove();
  gone.oncancel = () => node.remove();
  next.animate(
    still
      ? [{ opacity: 0 }, { opacity: 1 }]
      : [
          { opacity: 0, transform: "translateX(12px)" },
          { opacity: 1, transform: "none" },
        ],
    { delay: ENTER_DELAY_MS, duration: MOTION_SLOW_MS, easing: EASE_MOVE, fill: "backwards" },
  );
  if (!still && height !== from.box) {
    run.current = box.animate([{ height: `${from.box}px` }, { height: `${height}px` }], {
      duration: MOTION_SLOW_MS,
      easing: EASE_MOVE,
    });
  }
}

/**
 * A session's `ask` form, answered from the browser: read as the agent reads it, the session's own text kept around its
 * questions, every constraint checked before anything is sent, since the agent fails the whole ask on a reply it refuses.
 * The dialog stays open until overlordd takes the reply, so a refusal leaves the answers in place, and says the reply
 * was not sent only when overlordd said so. Closing it leaves the ask pending and keeps the draft; declining it ends the
 * ask, and asks first. `settled` is true once the ask left the snapshot without this dialog's reply: nothing can be
 * sent any more. `more` asks wait after this one; `onNext` opens the next, and `onDone` follows a reply overlordd took.
 * `task` is the title of the task the asking session runs, named beside the session in the heading (none: not named).
 * Given another ask, the dialog stays and steps to it: focus goes to its first control and a screen reader hears it.
 */
export function AskDialog(props: {
  readonly ask: PendingAsk;
  readonly settled: boolean;
  readonly more?: number;
  readonly task?: string | null;
  readonly onClose: () => void;
  readonly onDone?: () => void;
  readonly onNext?: () => void;
  readonly act: (a: Act) => void;
}) {
  const { ask, onClose } = props;
  const box = useRef<HTMLDivElement>(null);
  const said = useRef<HTMLParagraphElement>(null);
  const leaving = useRef<Leaving | null>(null);
  const shown = useRef(ask.id);
  const still = useReducedMotion();
  const [frame] = useState<Frame>(() => ({
    dismiss: { current: onClose },
    form: { current: null },
    height: { current: null },
    leave: (node) => {
      const pane = node.querySelector("[data-slot=ask-pane]");
      const seen = getComputedStyle(node);
      leaving.current = {
        box: box.current?.offsetHeight ?? 0,
        height: node.offsetHeight,
        left: node.offsetLeft,
        node,
        opacity: seen.opacity || "1",
        scroll: pane?.scrollTop ?? 0,
        transform: seen.transform || "none",
        top: node.offsetTop,
        width: node.offsetWidth,
      };
    },
  }));
  useLayoutEffect(() => {
    const from = leaving.current;
    leaving.current = null;
    const next = frame.form.current;
    // Only a new ask steps: StrictMode's second run, or a change of motion setting, finds the same one shown.
    if (shown.current === ask.id || from === null || box.current === null || next === null) {
      return;
    }
    shown.current = ask.id;
    step(box.current, from, next, { run: frame.height, still });
    firstFocus(next)?.focus();
    if (said.current !== null) {
      const title = next.querySelector("[data-slot=dialog-title]")?.textContent ?? "";
      const about = next.querySelector("[data-slot=dialog-description]")?.textContent ?? "";
      said.current.textContent = `${title}. ${about}`;
    }
  }, [ask.id, frame, still]);
  return (
    <Dialog onOpenChange={(next) => (next ? undefined : frame.dismiss.current())} open>
      <DialogContent
        className="max-h-[calc(100dvh-2rem)] grid-rows-[minmax(0,1fr)] overflow-hidden pointer-coarse:[&>button:last-child]:size-11"
        initialFocus={() => firstFocus(frame.form.current) ?? true}
        ref={box}
      >
        <p aria-live="polite" className="sr-only" ref={said} />
        <AskForm {...props} frame={frame} key={ask.id} />
      </DialogContent>
    </Dialog>
  );
}

/** One ask's form in the dialog: its draft, its reply and its pane, which start afresh for each ask. */
function AskForm({
  ask,
  settled,
  more = 0,
  task = null,
  onClose,
  onDone,
  onNext,
  act,
  frame,
}: {
  readonly ask: PendingAsk;
  readonly settled: boolean;
  readonly more?: number;
  readonly task?: string | null;
  readonly onClose: () => void;
  readonly onDone?: () => void;
  readonly onNext?: () => void;
  readonly act: (a: Act) => void;
  readonly frame: Frame;
}) {
  const { project } = usePanel();
  const {
    answeredCount,
    close,
    decline,
    lead,
    open,
    parts,
    problemOf,
    problems,
    questionCount,
    sending,
    setPart,
    submit,
    title,
    tried,
    trouble,
  } = useAskForm({ act, ask, onClose, onDone, project, settled });
  const { form } = frame;
  const { attach, header, measure, state } = usePane(form);
  useLayoutEffect(() => {
    frame.dismiss.current = close;
  });
  // A form is keyed to its ask, so its node never changes; React runs this before it takes the node out.
  useLayoutEffect(() => {
    const node = frame.form.current;
    return () => {
      if (node !== null) {
        frame.leave(node);
      }
    };
  }, [frame]);
  const heading = (
    <AskHeading
      ask={ask}
      more={more}
      onNext={onNext}
      open={open}
      ref={header}
      task={task}
      title={title}
    />
  );
  return (
    <form
      className="flex min-h-0 min-w-0 flex-col gap-3"
      noValidate
      onKeyDown={(event) => {
        if (isSendChord(event)) {
          event.preventDefault();
          event.currentTarget.requestSubmit();
        }
      }}
      onSubmit={(event) => {
        event.preventDefault();
        const bad = submit();
        if (bad !== null) {
          controlIn(form.current, `[data-part="${bad}"]`)?.focus();
        }
      }}
      ref={form}
    >
      {state.compact ? null : heading}
      <div
        className="-mx-5 flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-5 py-1"
        data-slot="ask-pane"
        onScroll={measure}
        ref={attach}
        style={{ maskImage: fadeOf(state) }}
      >
        {state.compact ? heading : null}
        {open ? null : (
          <Alert className="text-pretty" variant="warn">
            {closedMessage(trouble, ask.session)}
          </Alert>
        )}
        {parts.map((part, at) =>
          (at === 0 && title !== null) || part.kind === "hidden" ? null : (
            // biome-ignore lint/suspicious/noArrayIndexKey: the form fixes its parts, and two may share a name.
            <div className="min-w-0" data-part={at} key={at}>
              <AskPartView
                session={ask.session}
                disabled={!open}
                lead={at === lead}
                onChange={(next) => setPart(at, next)}
                part={part}
                problem={tried ? (problemOf[at] ?? null) : null}
              />
            </div>
          ),
        )}
      </div>
      {open && trouble !== null ? (
        <Alert
          className="[overflow-wrap:anywhere] *:w-full"
          // i18n-ignore: alert variants
          variant={trouble.sent === "unknown" ? "warn" : "destructive"}
        >
          <AlertTitle>{trouble.title}</AlertTitle>
          <AlertDescription className="text-pretty">{trouble.text}</AlertDescription>
        </Alert>
      ) : null}
      <AskFooter
        session={ask.session}
        onClose={close}
        onDecline={decline}
        open={open}
        progress={
          <Progress
            done={answeredCount}
            problems={open && tried ? problems : 0}
            questions={questionCount}
          />
        }
        sending={sending}
      />
    </form>
  );
}

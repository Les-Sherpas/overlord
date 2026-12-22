import type { ImageContent, PromptBody } from "@overlord/api/client/types.gen";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { SPACER } from "@overlord/core/chat/chips";
import {
  type Citation,
  formatCited,
  type PendingCitation,
  toPending,
  withCited,
} from "@overlord/core/chat/cite";
import { type ChatState, initial } from "@overlord/core/chat/fold";
import type * as Images from "@overlord/core/chat/images";
import type { PredictionView } from "@overlord/core/chat/useComposerPrediction";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { type ComponentProps, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { focusingCite } from "@/lib/cite/composerFocus";
import { Composer } from "./Composer";
import { composerDrafts } from "./drafts";

/** Each image encoding in flight, settled by the test. */
const encodings = vi.hoisted(() => {
  const pending: ((image: ImageContent) => void)[] = [];
  return pending;
});
/** Settles the next encodings as failures instead: the reasons to fail with, in call order. */
const failures = vi.hoisted(() => ({ next: [] as string[] }));

vi.mock("@overlord/core/chat/images", async (importOriginal) => {
  const actual = await importOriginal<typeof Images>();
  return {
    ...actual,
    // The executor form: `web/`'s lib predates `Promise.withResolvers`.
    encodeImage: vi.fn(
      () =>
        new Promise<ImageContent>((resolve, reject) => {
          const failure = failures.next.shift();
          if (failure === undefined) {
            encodings.push(resolve);
          } else {
            reject(new Error(failure));
          }
        }),
    ),
  };
});

vi.mock("@overlord/core/dashboard/useDashboardItems", () => ({
  useDashboardItems: () => [
    { facts: ["2 blocked · 1 running"], kind: "card", ref: "tasks", title: "Tasks" },
    { facts: ["asks since 5m"], kind: "question", ref: "Q7", title: "Ship the toolbar tonight?" },
    { facts: ["bash: rm -rf dist"], kind: "approval", ref: "A2", title: "Run a command" },
  ],
}));

/** The model the session's agent runs on, as `GET /thinking` reports it. */
let liveModel = { name: "Default", ref: "mimic/default" };
/** Set to refuse the next model switch. */
let switchRefusal: string | null = null;
/** What `GET /last-request` answers: the request Mimic logged last for the session; null before any. */
let lastRequest: unknown = null;
/** How many times the chip asked for it. */
let lastRequestReads = 0;
/** What the files route answers for the typed path: the entries, or a refusal to show. */
let files: (q: string) => unknown = () => ({ files: ["package.json"] });
/** The text the agent hands back when the session is rewound to a user message. */
let rewound = "first question";

beforeEach(() => {
  encodings.length = 0;
  failures.next = [];
  let previews = 0;
  URL.createObjectURL = () => `blob:preview-${++previews}`;
  URL.revokeObjectURL = () => undefined;
  liveModel = { name: "Default", ref: "mimic/default" };
  lastRequest = null;
  lastRequestReads = 0;
  rewound = "first question";
  switchRefusal = null;
  files = () => ({ files: ["package.json"] });
  serve({
    "GET /api/sessions/:id/models": () => ({
      recent: 0,
      rows: [
        { id: "m1", name: "M1", provider: "a", thinking: ["off", "high"], thinkingLevel: "off" },
      ],
      total: 1,
    }),
    "POST /api/sessions/:id/model": () =>
      switchRefusal === null
        ? { model: "a/m1", session: "q" }
        : Response.json({ error: switchRefusal }, { status: 409 }),
    "GET /api/sessions/:id/commands": () => ({
      commands: [
        { input: { hint: "[instructions]" }, name: "compact", source: "builtin" },
        { description: "Review the diff", name: "review", source: "custom" },
        {
          description: "Audit the code",
          input: { hint: "arguments" },
          name: "skill:audit",
          source: "skill",
        },
      ],
    }),
    "GET /api/sessions/:id/files": ({ query }) => files(query.q ?? ""),
    "GET /api/sessions/:id/last-request": () => {
      lastRequestReads += 1;
      return { request: lastRequest };
    },
    "GET /api/sessions/:id/thinking": () => ({
      current: "low",
      levels: ["off", "low", "high"],
      model: liveModel,
    }),
    // The workspace default the session runs on unless it was given another.
    "GET /api/settings": () => ({
      rows: [
        {
          applies: "restart",
          changed: false,
          control: { k: "model" },
          id: "workspace.model",
          label: "Lead model",
          note: "",
          section: "Models",
          source: "workspaces.model",
          value: "mimic/default:low",
          visible: true,
        },
      ],
      sections: [{ id: "Models", lead: "l", title: "Models" }],
    }),
    "GET /api/sessions/:id/tree": () => ({
      leafId: "a1",
      nodes: [
        {
          id: "u1",
          message: { content: "first question", role: "user", timestamp: 1 },
          parentId: null,
        },
        {
          id: "a1",
          message: { content: "an answer", role: "assistant", timestamp: 2 },
          parentId: "u1",
        },
      ],
    }),
    // The agent hands the user message's text back.
    "POST /api/sessions/:id/tree/navigate": () => ({ cancelled: false, editorText: rewound }),
    "GET /api/snapshot": () => fixture,
    // overlordd stores the bytes sent under the name made shell-safe, and answers where and how many.
    "POST /api/sessions/:id/uploads": async ({ params, query, request }) => ({
      path: `/${params.id}/uploads/1-${(query.name ?? "").replace(/[^\w.-]/gu, "_")}`,
      size: (await request.blob()).size,
    }),
  });
});

/** A clipboard for a copy or a cut event: jsdom has no `DataTransfer`. */
function clipboard() {
  const data = new Map<string, string>();
  return {
    getData: (type: string) => data.get(type) ?? "",
    setData: (type: string, value: string) => data.set(type, value),
  };
}

/** The composer with the page's citation state around it, as the chat page holds it. */
function Harness(
  props: Omit<ComponentProps<typeof Composer>, "cited" | "setCited"> & {
    readonly initial: readonly Citation[];
  },
) {
  const { initial, ...rest } = props;
  const [cited, setCited] = useState<readonly PendingCitation[]>(() => initial.map(toPending));
  return <Composer {...rest} cited={cited} setCited={setCited} />;
}

/**
 * The composer under a button that cites a fixed answer under one queue key, as an artifact's form does, through
 * `focusingCite` as every cite path of the app is.
 */
function CitingPage() {
  const [cited, setCited] = useState<readonly PendingCitation[]>([]);
  const answer: Citation = { excerpt: "a", source: { at: null, author: "Lead", key: null } };
  const cite = focusingCite((citation, queueKey) =>
    setCited((now) => withCited(now, citation, queueKey)),
  );
  return (
    <>
      <button onClick={() => cite(answer, "k")} type="button">
        Cite
      </button>
      <Composer
        abort={vi.fn(async () => undefined)}
        busy={false}
        chat={null}
        cited={cited}
        compact={vi.fn(async () => undefined)}
        deliver={vi.fn(async () => undefined)}
        disabled={null}
        onRewound={vi.fn()}
        project="/test/workspace"
        prompt={vi.fn(async () => undefined)}
        session="q"
        setCited={setCited}
        startNew={vi.fn(async () => undefined)}
        stopped={false}
        ticket={null}
      />
    </>
  );
}

/** A running turn's chat state: started a minute ago, with the agent's queue as given. */
function running(queue: Partial<ChatState["queue"]> = {}): ChatState {
  return {
    ...initial([]),
    busy: true,
    queue: { followUp: [], steering: [], ...queue },
    startedAt: Date.now() - 60_000,
  };
}

function setup(props: {
  busy: boolean;
  chat?: ChatState | null;
  disabled?: string | null;
  cited?: readonly Citation[];
  session?: string;
  ticket?: string | null;
  prediction?: PredictionView;
}) {
  const prompt = vi.fn(async (_body: PromptBody) => undefined);
  const abort = vi.fn(async () => undefined);
  const compact = vi.fn(async (_instructions: string) => undefined);
  const deliver = vi.fn(async (_message: string, _queue: "steering" | "followUp") => undefined);
  const onRewound = vi.fn<() => void>();
  const startNew = vi.fn(async () => undefined);
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const tree = (busy: boolean) => (
    <QueryClientProvider client={client}>
      <Harness
        abort={abort}
        session={props.session ?? "q"}
        busy={busy}
        chat={props.chat ?? (busy ? running() : null)}
        compact={compact}
        deliver={deliver}
        disabled={props.disabled ?? null}
        initial={props.cited ?? []}
        onRewound={onRewound}
        prediction={props.prediction}
        project="/test/workspace"
        prompt={prompt}
        startNew={startNew}
        stopped={false}
        ticket={props.ticket ?? null}
      />
    </QueryClientProvider>
  );
  const view = render(tree(props.busy));
  /** The turn starts or ends: the same composer drawn again with `busy`. */
  const setBusy = (busy: boolean) => view.rerender(tree(busy));
  const input = screen.getByRole("combobox", { name: "Message" });
  if (!(input instanceof HTMLTextAreaElement)) {
    throw new Error("the composer has no textarea");
  }
  return {
    abort,
    compact,
    deliver,
    input,
    onRewound,
    prompt,
    setBusy,
    startNew,
    user: userEvent.setup(),
  };
}

describe("Composer", () => {
  it("sends the cited excerpts with the message, and clears them once sent", async () => {
    const cited = {
      excerpt: "Approve as is?",
      source: { at: 1_764_223_920_000, author: "Lead", key: "assistant:1764223920000" },
    };
    const { input, prompt, user } = setup({ busy: false, cited: [cited] });
    expect(screen.getByRole("list", { name: "Cited in the next message" }).textContent).toContain(
      "Approve as is?",
    );
    await user.type(input, "yes{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: formatCited([cited], "yes") });
    expect(screen.queryByRole("list", { name: "Cited in the next message" })).toBeNull();
  });

  it("takes a citation back out before sending", async () => {
    const cited = { excerpt: "drop me", source: { at: null, author: "Lead", key: null } };
    const { input, prompt, user } = setup({ busy: false, cited: [cited] });
    await user.click(screen.getByRole("button", { name: "Remove the citation of Lead" }));
    await user.type(input, "plain{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: "plain" });
  });

  it("puts the focus in the note of a citation added, or of one that replaced its unsent answer, and not for a removal", async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={client}>
        <CitingPage />
      </QueryClientProvider>,
    );
    vi.useFakeTimers({ toFake: ["setTimeout"] });
    try {
      const box = screen.getByRole("combobox", { name: "Message" });
      fireEvent.click(screen.getByRole("button", { name: "Cite" }));
      await act(() => vi.advanceTimersByTimeAsync(1));
      const note = screen.getByRole("textbox", { name: /Your note on the citation of Lead/u });
      expect(document.activeElement).toBe(note);
      (screen.getByRole("button", { name: "Cite" }) as HTMLElement).focus();
      fireEvent.click(screen.getByRole("button", { name: "Cite" }));
      await act(() => vi.advanceTimersByTimeAsync(1));
      expect(document.activeElement).toBe(
        screen.getByRole("textbox", { name: /Your note on the citation of Lead/u }),
      );
      expect(document.activeElement).not.toBe(box);
      fireEvent.click(screen.getByRole("button", { name: "Remove the citation of Lead" }));
      await act(() => vi.advanceTimersByTimeAsync(1));
      expect(document.activeElement).not.toBe(box);
    } finally {
      vi.useRealTimers();
    }
  });

  it("sends each citation with its own note, one without, and the box's words after them", async () => {
    const a = { excerpt: "first", source: { at: null, author: "Lead", key: null } };
    const b = { excerpt: "second", source: { at: null, author: "w1", key: null } };
    const { input, prompt, user } = setup({ busy: false, cited: [a, b] });
    await user.type(
      screen.getByRole("textbox", { name: /Your note on the citation of Lead/u }),
      "about first",
    );
    await user.type(input, "free{Enter}");
    expect(prompt).toHaveBeenCalledWith({
      message: formatCited([{ ...a, comment: "about first" }, b], "free"),
    });
  });

  it("keeps each remaining citation's own expanded state when an earlier one is taken out", async () => {
    // jsdom does not wrap or measure the quotes, so supply their collapsed and content heights.
    const originalClientHeight = Object.getOwnPropertyDescriptor(
      Element.prototype,
      "clientHeight",
    )?.get;
    const originalScrollHeight = Object.getOwnPropertyDescriptor(
      Element.prototype,
      "scrollHeight",
    )?.get;
    vi.spyOn(Element.prototype, "clientHeight", "get").mockImplementation(function (this: Element) {
      return this.matches("blockquote.line-clamp-2") ? 32 : (originalClientHeight?.call(this) ?? 0);
    });
    vi.spyOn(Element.prototype, "scrollHeight", "get").mockImplementation(function (this: Element) {
      return this.matches("blockquote") ? 48 : (originalScrollHeight?.call(this) ?? 0);
    });
    const main = {
      excerpt: "Lead's first\nsecond\nthird line",
      source: { at: null, author: "Lead", key: null },
    };
    const worker = {
      excerpt: "Worker's first\nsecond\nthird line",
      source: { at: null, author: "w1", key: null },
    };
    const { user } = setup({ busy: false, cited: [main, worker] });
    const [, workerMore] = screen.getAllByRole("button", { name: "More" });
    if (workerMore === undefined) {
      throw new Error("the second citation has no More");
    }
    await user.click(workerMore);
    await user.click(screen.getByRole("button", { name: "Remove the citation of Lead" }));
    const list = screen.getByRole("list", { name: "Cited in the next message" });
    expect(within(list).getByRole("button", { name: "Remove the citation of w1" })).toBeTruthy();
    expect(within(list).getByRole("button", { name: "Less" })).toBeTruthy();
    expect(within(list).queryByRole("button", { name: "More" })).toBeNull();
  });

  it("needs words to send citations: neither Enter nor Send sends them alone", async () => {
    const cited = { excerpt: "this", source: { at: null, author: "Lead", key: null } };
    const { input, prompt, user } = setup({ busy: false, cited: [cited] });
    await user.type(input, "   {Enter}");
    expect(prompt).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Send" })).toHaveProperty("disabled", true);
  });

  it("keeps the citations for the next message across a local command and an agent one", async () => {
    const cited = { excerpt: "this", source: { at: null, author: "Lead", key: null } };
    const { input, prompt, user } = setup({ busy: false, cited: [cited] });
    await user.type(input, "/tree{Enter}");
    expect(await screen.findByRole("dialog")).toBeTruthy();
    expect(prompt).not.toHaveBeenCalled();
    await user.keyboard("{Escape}");
    await user.type(input, "/skill:review now{Enter}");
    await waitFor(() => expect(prompt).toHaveBeenCalledWith({ message: "/skill:review now" }));
    expect(screen.getByRole("list", { name: "Cited in the next message" }).textContent).toContain(
      "this",
    );
  });

  it("sends nothing on the Enter that ends an IME composition", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "konnichiwa");
    fireEvent.keyDown(input, { isComposing: true, key: "Enter" });
    await act(() => new Promise((done) => setTimeout(done, 30)));
    expect(prompt).not.toHaveBeenCalled();
    await user.keyboard("{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: "konnichiwa" });
  });

  it("sends a prompt on Enter while idle", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "hello{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: "hello" });
    expect(input.value).toBe("");
  });

  it("sends an agent command as typed, with nothing added", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "/skill:research x{Enter}");
    await waitFor(() => expect(prompt).toHaveBeenLastCalledWith({ message: "/skill:research x" }));
  });

  it("empties the box when a message is sent, before the prompt lands, and keeps what is typed after", async () => {
    const { input, prompt, user } = setup({ busy: false });
    prompt.mockImplementationOnce(() => new Promise<undefined>(() => undefined));
    await user.type(input, "first{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: "first" });
    expect(input.value).toBe("");
    await user.type(input, "more");
    expect(input.value).toBe("more");
  });

  it("steers a message sent while the one before it is still in flight, which started a turn", async () => {
    const { input, prompt, user } = setup({ busy: false });
    prompt.mockImplementationOnce(() => new Promise<undefined>(() => undefined));
    await user.type(input, "first{Enter}");
    await user.type(input, "second{Enter}");
    expect(prompt).toHaveBeenLastCalledWith({ message: "second", streamingBehavior: "steer" });
  });

  it("keeps what was typed while an agent command was in flight once it lands", async () => {
    const { input, prompt, user } = setup({ busy: false });
    let land: () => void = () => undefined;
    prompt.mockImplementationOnce(
      () =>
        new Promise<undefined>((resolve) => {
          land = () => resolve(undefined);
        }),
    );
    await user.type(input, "/handoff{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: "/handoff" });
    await user.type(input, " more");
    await act(async () => land());
    expect(input.value).toBe("/handoff more");
  });

  it("never lets a dropped file open in the tab: a file attaches, or while the session is not ready says why", () => {
    const drop = (file: File) =>
      fireEvent.drop(screen.getByRole("combobox", { name: "Message" }), {
        dataTransfer: { files: [file], types: ["Files"] },
      });
    setup({ busy: false });
    expect(drop(new File(["%PDF"], "a.pdf", { type: "application/pdf" }))).toBe(false);
    expect(screen.getByRole("list", { name: "Attached files" }).textContent).toContain("a.pdf");
    cleanup();
    setup({ busy: false, disabled: "q is not running" });
    expect(drop(new File(["shot"], "shot.png", { type: "image/png" }))).toBe(false);
    expect(screen.getByText("Not attached: q is not running")).toBeTruthy();
  });

  it("queues on Enter while busy, and the line under the bar says so", async () => {
    const { input, prompt, user } = setup({ busy: true });
    expect(screen.getByText(/queues after this turn/)).toBeTruthy();
    expect(screen.getByText(/steers instead/)).toBeTruthy();
    await user.type(input, "go left{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: "go left", streamingBehavior: "followUp" });
  });

  it("steers on Ctrl+Enter or ⌘Enter while busy, and queues on Ctrl+Q, as the agent binds it", async () => {
    const { input, prompt, user } = setup({ busy: true });
    await user.type(input, "then this{Control>}{Enter}{/Control}");
    expect(prompt).toHaveBeenLastCalledWith({ message: "then this", streamingBehavior: "steer" });
    await waitFor(() => expect(input.value).toBe(""));
    await user.type(input, "and this{Meta>}{Enter}{/Meta}");
    expect(prompt).toHaveBeenLastCalledWith({ message: "and this", streamingBehavior: "steer" });
    await waitFor(() => expect(input.value).toBe(""));
    await user.type(input, "and that{Control>}q{/Control}");
    expect(prompt).toHaveBeenLastCalledWith({ message: "and that", streamingBehavior: "followUp" });
    expect(prompt).toHaveBeenCalledTimes(3);
  });

  it("sends Ctrl+Enter or ⌘Enter as a plain message while idle, as Enter does", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "hello{Control>}{Enter}{/Control}");
    expect(prompt).toHaveBeenLastCalledWith({ message: "hello" });
    await waitFor(() => expect(input.value).toBe(""));
    await user.type(input, "again{Meta>}{Enter}{/Meta}");
    expect(prompt).toHaveBeenLastCalledWith({ message: "again" });
  });

  it("steers through the Steer destination and queues through the default one, the action naming each", async () => {
    const { input, prompt, user } = setup({ busy: true });
    await user.type(input, "now");
    await user.click(screen.getByRole("radio", { name: /^Steer:/u }));
    expect(screen.getByRole("radio", { name: /^Steer:/u }).getAttribute("aria-checked")).toBe(
      "true",
    );
    expect(screen.getByText(/steers the running turn at its next step/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Steer" }));
    expect(prompt).toHaveBeenLastCalledWith({ message: "now", streamingBehavior: "steer" });
    await waitFor(() => expect(input.value).toBe(""));
    // A destination holds for one message: the next goes back to Queue.
    expect(screen.getByRole("radio", { name: /^Queue:/u }).getAttribute("aria-checked")).toBe(
      "true",
    );
    await user.type(input, "after");
    await user.click(screen.getByRole("button", { name: "Queue" }));
    expect(prompt).toHaveBeenLastCalledWith({ message: "after", streamingBehavior: "followUp" });
  });

  describe("omp's proposed next message", () => {
    const offer = (choices: readonly string[] | null = ["run the tests"]): PredictionView => ({
      accepted: vi.fn(),
      choices,
      shown: vi.fn(),
    });

    it("is ghost text in the empty box, which says so to a screen reader and tells omp it was shown", () => {
      const prediction = offer();
      const { input } = setup({ busy: false, prediction });
      expect(screen.getByText("run the tests")).toBeTruthy();
      expect(screen.getByText("Tab")).toBeTruthy();
      expect(input.placeholder).toBe("");
      expect(input.getAttribute("aria-describedby")).toContain(
        screen.getByText(/Suggested next message: run the tests/u).id,
      );
      expect(prediction.shown).toHaveBeenCalledTimes(1);
    });

    it("is inserted by Tab, unsent, and omp hears the rank", async () => {
      const prediction = offer();
      const { input, prompt, user } = setup({ busy: false, prediction });
      input.focus();
      await user.keyboard("{Tab}");
      expect(input.value).toBe("run the tests");
      expect(document.activeElement).toBe(input);
      expect(prompt).not.toHaveBeenCalled();
      expect(prediction.accepted).toHaveBeenCalledWith(0);
      expect(screen.queryByText("Tab")).toBeNull();
    });

    it("is inserted by Right as well", async () => {
      const { input, user } = setup({ busy: false, prediction: offer() });
      input.focus();
      await user.keyboard("{ArrowRight}");
      expect(input.value).toBe("run the tests");
    });

    it("on a touch screen, a tap on the box focuses it and only the Use button inserts", async () => {
      const prediction = offer(["show the diff"]);
      const { input, prompt, user } = setup({ busy: false, prediction });
      await user.click(input);
      expect(document.activeElement).toBe(input);
      expect(input.value).toBe("");
      expect(prediction.accepted).not.toHaveBeenCalled();
      // The words are not a target: the ghost layer is pointer-events-none and its text carries no handler.
      expect(screen.getByText("show the diff").closest("button")).toBeNull();
      expect(screen.getByText("show the diff").closest("[aria-hidden='true']")).not.toBeNull();
      input.blur();
      const use = screen.getByRole("button", { name: "Use suggested message: show the diff" });
      expect(use.closest("[aria-hidden='true']")).toBeNull();
      await user.click(use);
      expect(input.value).toBe("show the diff");
      expect(document.activeElement).toBe(input);
      expect(prompt).not.toHaveBeenCalled();
      expect(prediction.accepted).toHaveBeenCalledWith(0);
    });

    it("goes with Esc, and the box is then an ordinary one", async () => {
      const { input, user } = setup({ busy: false, prediction: offer() });
      input.focus();
      await user.keyboard("{Escape}");
      expect(screen.queryByText("run the tests")).toBeNull();
      expect(input.placeholder).toBe("Message q…");
      await user.keyboard("{Tab}");
      expect(input.value).toBe("");
    });

    it("goes with the first key typed and does not come back when the box is emptied", async () => {
      const { input, user } = setup({ busy: false, prediction: offer() });
      await user.type(input, "n");
      expect(screen.queryByText("run the tests")).toBeNull();
      await user.keyboard("{Backspace}");
      expect(input.value).toBe("");
      expect(screen.queryByText("run the tests")).toBeNull();
    });

    it("is not offered while a turn runs, nor when omp holds none, and Enter never sends it", async () => {
      const running_ = setup({ busy: true, prediction: offer() });
      expect(screen.queryByText("run the tests")).toBeNull();
      cleanup();
      const none = setup({ busy: false, prediction: offer(null) });
      expect(none.input.placeholder).toBe("Message q…");
      cleanup();
      const idle = setup({ busy: false, prediction: offer() });
      idle.input.focus();
      await idle.user.keyboard("{Enter}");
      expect(idle.prompt).not.toHaveBeenCalled();
      expect(running_.prompt).not.toHaveBeenCalled();
    });

    it("leaves Tab and Escape to the page and the turn when no offer shows", async () => {
      const { abort, input, user } = setup({ busy: true });
      input.focus();
      await user.keyboard("{Escape}");
      expect(abort).not.toHaveBeenCalled();
      expect(screen.getByText("Press Esc again to stop the turn")).toBeTruthy();
    });
  });

  describe("the destination of a message while a turn runs", () => {
    it("is always on screen as three glyphs, each named by its destination and sentence, none carrying words or counts", () => {
      setup({
        busy: true,
        chat: running({ followUp: ["one", "two"], steering: ["now"] }),
      });
      const route = screen.getByRole("radiogroup", { name: "Where this message goes" });
      const radios = within(route).getAllByRole("radio");
      expect(radios.map((radio) => radio.getAttribute("aria-label"))).toEqual([
        "Steer: steers the running turn at its next step",
        "Queue: queues after this turn",
        "Stop & send: stops this turn, and starts the next with your message",
      ]);
      expect(route.textContent).toBe("");
      expect(radios[1]?.getAttribute("aria-checked")).toBe("true");
    });

    it.each([
      ["Steer", /^Steer:/u],
      ["Queue", null],
      ["Stop & send", /^Stop & send:/u],
    ] as const)(
      "names the %s route once among the composer's buttons: the action",
      async (word, radio) => {
        const { user } = setup({ busy: true });
        if (radio !== null) {
          await user.click(screen.getByRole("radio", { name: radio }));
        }
        const group = screen.getByRole("group", { name: /^Message / });
        const names = within(group)
          .getAllByRole("button")
          .map((button) => button.getAttribute("aria-label") ?? button.textContent ?? "");
        expect(names.filter((name) => name.startsWith(word))).toEqual([word]);
        expect(
          within(group)
            .getAllByRole("radio")
            .filter((r) => (r.getAttribute("aria-label") ?? "").startsWith(word)),
        ).toHaveLength(1);
        expect(within(group).getAllByText(word)).toHaveLength(1);
      },
    );

    it("draws no routing control when nothing runs: the line says a new turn, and the action says Send", () => {
      setup({ busy: false });
      expect(screen.queryByRole("radiogroup", { name: "Where this message goes" })).toBeNull();
      expect(screen.getByRole("button", { name: "Send" })).toBeTruthy();
      expect(screen.getByText("a new turn")).toBeTruthy();
    });

    it("moves with the arrow keys, Home and End, the focus following the checked segment, and never stops the turn", async () => {
      const { abort, user } = setup({ busy: true });
      screen.getByRole("radio", { name: /^Queue:/u }).focus();
      await user.keyboard("{ArrowLeft}");
      expect(screen.getByRole("radio", { name: /^Steer:/u }).getAttribute("aria-checked")).toBe(
        "true",
      );
      expect(document.activeElement).toBe(screen.getByRole("radio", { name: /^Steer:/u }));
      await user.keyboard("{ArrowRight}{ArrowRight}");
      expect(
        screen.getByRole("radio", { name: /^Stop & send:/u }).getAttribute("aria-checked"),
      ).toBe("true");
      expect(screen.getByRole("button", { name: "Stop & send" })).toBeTruthy();
      // Round the group and onto Stop & send again: choosing is only a choice.
      await user.keyboard("{ArrowRight}{ArrowLeft}{ArrowRight}{Home}{End}");
      expect(document.activeElement).toBe(screen.getByRole("radio", { name: /^Stop & send:/u }));
      expect(abort).not.toHaveBeenCalled();
    });

    it("sends on Enter to the destination chosen: Steer steers, Stop & send stops once the message was taken", async () => {
      const { abort, deliver, input, prompt, user } = setup({ busy: true });
      await user.type(input, "now");
      await user.click(screen.getByRole("radio", { name: /^Steer:/u }));
      input.focus();
      await user.keyboard("{Enter}");
      expect(prompt).toHaveBeenLastCalledWith({ message: "now", streamingBehavior: "steer" });
      await waitFor(() => expect(input.value).toBe(""));
      await user.type(input, "drop that");
      await user.click(screen.getByRole("radio", { name: /^Stop & send:/u }));
      input.focus();
      await user.keyboard("{Enter}");
      expect(prompt).toHaveBeenLastCalledWith({ message: "drop that", streamingBehavior: "steer" });
      await waitFor(() => expect(deliver).toHaveBeenCalledWith("drop that", "steering"));
      expect(abort).not.toHaveBeenCalled();
    });

    it("sends the inversion of the destination on Ctrl+Enter: Queue steers, Steer queues", async () => {
      const { input, prompt, user } = setup({ busy: true });
      await user.type(input, "one{Control>}{Enter}{/Control}");
      expect(prompt).toHaveBeenLastCalledWith({ message: "one", streamingBehavior: "steer" });
      await waitFor(() => expect(input.value).toBe(""));
      await user.click(screen.getByRole("radio", { name: /^Steer:/u }));
      await user.type(input, "two{Control>}{Enter}{/Control}");
      expect(prompt).toHaveBeenLastCalledWith({ message: "two", streamingBehavior: "followUp" });
    });

    it("keeps the chosen destination when the send was refused, and goes back to Queue once it went", async () => {
      const { input, user } = setup({ busy: true });
      await user.click(screen.getByRole("radio", { name: /^Steer:/u }));
      await user.click(input);
      await user.paste("x".repeat(1024 * 1024));
      await user.keyboard("{Enter}");
      expect((await screen.findByRole("alert")).textContent).toContain("over 960 KiB");
      expect(screen.getByRole("radio", { name: /^Steer:/u }).getAttribute("aria-checked")).toBe(
        "true",
      );
    });

    it("does not stop the turn when Stop & send had nothing to send: an over-cap prompt, a command, a held image", async () => {
      const { abort, deliver, input, user } = setup({ busy: true });
      await user.click(screen.getByRole("radio", { name: /^Stop & send:/u }));
      await user.click(input);
      await user.paste("x".repeat(1024 * 1024));
      await user.keyboard("{Enter}");
      expect((await screen.findByRole("alert")).textContent).toContain("over 960 KiB");
      await user.clear(input);
      await user.type(input, "/tree{Enter}");
      expect(await screen.findByRole("dialog")).toBeTruthy();
      await user.keyboard("{Escape}");
      expect(abort).not.toHaveBeenCalled();
      expect(deliver).not.toHaveBeenCalled();
    });

    it("shows why the stop did not go when the agent no longer holds the message", async () => {
      const { deliver, input, user } = setup({ busy: true });
      deliver.mockRejectedValueOnce(new Error("no queued steering message reads it"));
      await user.type(input, "drop that");
      await user.click(screen.getByRole("radio", { name: /^Stop & send:/u }));
      input.focus();
      await user.keyboard("{Enter}");
      expect((await screen.findByRole("alert")).textContent).toContain(
        "no queued steering message",
      );
    });

    it("lets go of an armed stop when the choice leaves Stop & send or the turn ends", async () => {
      const { abort, user } = setup({ busy: true });
      await user.click(screen.getByRole("radio", { name: /^Stop & send:/u }));
      await user.click(screen.getByRole("button", { name: "Stop & send" }));
      expect(screen.getByRole("button", { name: "Stop now?" })).toBeTruthy();
      await user.click(screen.getByRole("radio", { name: /^Queue:/u }));
      expect(screen.queryByRole("button", { name: "Stop now?" })).toBeNull();
      await user.click(screen.getByRole("radio", { name: /^Stop & send:/u }));
      await user.click(screen.getByRole("button", { name: "Stop & send" }));
      await user.click(screen.getByRole("button", { name: "Stop now?" }));
      await waitFor(() => expect(abort).toHaveBeenCalledOnce());
    });

    it("lets go of an armed stop and of the chosen destination once the turn ends", async () => {
      const { abort, input, setBusy, user } = setup({ busy: true });
      await user.click(screen.getByRole("radio", { name: /^Steer:/u }));
      input.focus();
      await user.keyboard("{Escape}");
      expect(screen.getByText("Press Esc again to stop the turn")).toBeTruthy();
      setBusy(false);
      expect(screen.queryByText("Press Esc again to stop the turn")).toBeNull();
      setBusy(true);
      expect(screen.getByRole("radio", { name: /^Queue:/u }).getAttribute("aria-checked")).toBe(
        "true",
      );
      input.focus();
      await user.keyboard("{Escape}");
      expect(abort).not.toHaveBeenCalled();
      expect(screen.getByText("Press Esc again to stop the turn")).toBeTruthy();
    });

    it("takes no choice while the session is not ready", () => {
      setup({ busy: true, disabled: "q is starting" });
      expect(screen.getByRole("radio", { name: /^Queue:/u }).hasAttribute("disabled")).toBe(true);
    });
  });

  describe("the controls' accessible names, at 28px", () => {
    it("names every control of the bar and draws the compact ones at 28px", async () => {
      setup({ busy: true });
      await screen.findByRole("button", { name: /^Model: Default/u });
      for (const name of ["Attach a file", "More conversation actions", "Queue"]) {
        expect(screen.getAllByRole("button", { name }).length).toBeGreaterThan(0);
      }
      for (const name of ["Attach a file", "More conversation actions"]) {
        const button = screen.getByRole("button", { name });
        expect(button.className).toContain("size-7");
        expect(button.className).toContain("pointer-coarse:size-11");
      }
      expect(screen.getByRole("button", { name: "Queue" }).className).toContain("h-7");
      expect(screen.getByRole("button", { name: "Queue" }).className).toContain(
        "pointer-coarse:h-11",
      );
    });
  });

  describe("the target line", () => {
    it("names who the message goes to and that the agent is working, and between turns when idle", () => {
      setup({ busy: true });
      expect(screen.getByText("working")).toBeTruthy();
      expect(screen.getByText("1m")).toBeTruthy();
      cleanup();
      setup({ busy: false });
      expect(screen.getByText("between turns")).toBeTruthy();
    });
  });

  it("adds a new line on Shift+Enter", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "one{Shift>}{Enter}{/Shift}two");
    expect(prompt).not.toHaveBeenCalled();
    expect(input.value).toBe("one\ntwo");
  });

  it("stops the turn on a second Esc while busy, never on the first", async () => {
    const { abort, input, user } = setup({ busy: true });
    // The hint's live region is in place before the hint, so a screen reader announces it.
    const regions = screen.getAllByRole("status");
    await user.type(input, "{Escape}");
    expect(abort).not.toHaveBeenCalled();
    const hint = screen.getByText("Press Esc again to stop the turn");
    expect(regions).toContain(hint.closest('[role="status"]'));
    await user.type(input, "{Escape}");
    expect(abort).toHaveBeenCalledOnce();
  });

  it("takes a draft but sends nothing, with its reason, when the session is not ready", async () => {
    const { input, prompt, user } = setup({ busy: false, disabled: "q is not running" });
    expect(screen.getByText("q is not running")).toBeTruthy();
    await user.type(input, "draft{Enter}");
    expect(input.value).toBe("draft");
    expect(prompt).not.toHaveBeenCalled();
    expect(screen.getByRole("alert").textContent).toBe("Not sent: q is not running");
    expect(screen.getByRole("button", { name: "Send" }).hasAttribute("disabled")).toBe(true);
  });

  it("attaches an image chosen through the attach button, which waits while the session is not ready", async () => {
    const { user } = setup({ busy: false });
    await user.upload(
      screen.getByLabelText("Files to attach"),
      new File(["shot"], "shot.png", { type: "image/png" }),
    );
    await act(async () => {
      encodings.at(-1)?.({ data: "c2hvdA==", mimeType: "image/png", type: "image" });
    });
    const chip = screen.getByRole("button", { name: "Open attached image 1 of 1 full size" });
    // The picture opens the viewer and the chip stays; the × takes it back out.
    await user.click(chip);
    expect(await screen.findByRole("dialog", { name: "Attached image 1 of 1" })).toBeTruthy();
    // The viewer focuses its Close, which shows its tooltip; one Escape still reaches the dialog.
    expect((await screen.findByRole("tooltip")).textContent).toMatch(/^Close/u);
    await user.keyboard("{Escape}");
    expect(
      screen.getByRole("button", { name: "Open attached image 1 of 1 full size" }),
    ).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Remove image 1" }));
    expect(screen.queryByRole("button", { name: /^Open attached image/u })).toBeNull();
    cleanup();
    setup({ busy: false, disabled: "q is not running" });
    expect(screen.getByRole("button", { name: "Attach a file" }).hasAttribute("disabled")).toBe(
      true,
    );
  });

  it("runs /compact itself once confirmed, with its instructions", async () => {
    const { compact, input, prompt, user } = setup({ busy: false });
    await user.type(input, "/compact keep tests{Enter}");
    expect(compact).not.toHaveBeenCalled();
    await user.click(await screen.findByRole("button", { name: "Summarise" }));
    await waitFor(() => expect(compact).toHaveBeenCalledWith("keep tests"));
    expect(prompt).not.toHaveBeenCalled();
    expect(input.value).toBe("");
  });

  it("lists /new first in the slash menu, and Enter on it starts a new conversation at once", async () => {
    const { input, prompt, startNew, user } = setup({ busy: false });
    await user.type(input, "/");
    const [first] = await screen.findAllByRole("option");
    expect(first?.textContent).toContain("/new");
    expect(first?.textContent).toContain("Start a new conversation");
    await user.type(input, "{Enter}");
    await waitFor(() => expect(startNew).toHaveBeenCalledTimes(1));
    expect(prompt).not.toHaveBeenCalled();
    expect(input.value).toBe("");
  });

  it("runs a typed /new, whatever follows it, without sending a prompt", async () => {
    const { input, prompt, startNew, user } = setup({ busy: false });
    await user.type(input, "/new{Enter}");
    await waitFor(() => expect(startNew).toHaveBeenCalledTimes(1));
    expect(prompt).not.toHaveBeenCalled();
  });

  it("refuses /new while a turn runs, in plain words, and calls nothing", async () => {
    const { input, prompt, startNew, user } = setup({ busy: true });
    await user.type(input, "/new{Enter}");
    expect((await screen.findByRole("alert")).textContent).toBe(
      "A turn is running: stop it first, then start a new conversation.",
    );
    expect(startNew).not.toHaveBeenCalled();
    expect(prompt).not.toHaveBeenCalled();
  });

  it("asks before /new on a session holding a ticket, naming what its agent loses", async () => {
    const { input, startNew, user } = setup({ busy: false, ticket: "chat-slash-new" });
    await user.type(input, "/new{Enter}");
    expect(startNew).not.toHaveBeenCalled();
    expect(
      (await screen.findByText(/loses its context for chat-slash-new: it starts over/u))
        .textContent,
    ).toContain("q loses its context");
    await user.click(screen.getByRole("button", { name: "Start new" }));
    await waitFor(() => expect(startNew).toHaveBeenCalledTimes(1));
  });

  it("shows why a refused /new failed under the box", async () => {
    const { input, startNew, user } = setup({ busy: false });
    startNew.mockRejectedValueOnce(new Error("rpc q: mid-turn"));
    await user.type(input, "/new{Enter}");
    expect((await screen.findByRole("alert")).textContent).toContain("rpc q: mid-turn");
  });

  it("always draws the model and the thinking level as one chip, glyph and values, whatever the session runs on", async () => {
    setup({ busy: false });
    const chip = await screen.findByRole("button", {
      name: /^Model: Default\. Thinking: low\. Change model and thinking/u,
    });
    expect(chip.textContent).toBe("Default·low");
    expect(screen.queryByRole("button", { name: /^Thinking:/u })).toBeNull();
    expect(screen.queryByText("Model")).toBeNull();
    expect(screen.queryByText("Thinking")).toBeNull();
    cleanup();
    liveModel = { name: "Other", ref: "mimic/other" };
    setup({ busy: false });
    expect(await screen.findByRole("button", { name: /^Model: Other\./u })).toBeTruthy();
  });

  it("asks Mimic what served the last request only for an auto model, and shows it on the chip", async () => {
    setup({ busy: false });
    await screen.findByRole("button", { name: /^Model: Default\./u });
    expect(lastRequestReads).toBe(0);
    cleanup();
    liveModel = { name: "auto", ref: "mimic/auto" };
    lastRequest = {
      at: "2026-12-13T16:40:00.000Z",
      callerModel: "auto",
      cohort: null,
      provider: "Anthropic",
      targetEffort: "medium",
      targetModel: "claude-sonnet-5-5",
    };
    setup({ busy: false });
    const chip = await screen.findByRole("button", {
      name: /^Model: auto, Mimic auto routing\. Last request served on sonnet-5-5 at medium\./u,
    });
    expect(chip.textContent).toBe("sonnet-5-5·medium");
    expect(chip.dataset.tone).toBe("auto");
    expect(lastRequestReads).toBe(1);
  });

  it("keeps the conversation's actions in the … menu, and the model and thinking out of it", async () => {
    const { user } = setup({ busy: false });
    await user.click(screen.getByRole("button", { name: "More conversation actions" }));
    expect(
      await screen.findByRole("menuitem", { name: /Rewind to an earlier message/u }),
    ).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: /Summarise to make room/u })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "Start a new conversation" })).toBeTruthy();
    expect(screen.queryByRole("menuitem", { name: /^Model:/u })).toBeNull();
  });

  it("sends any other command to the agent as the prompt", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "/review the diff");
    await user.type(input, "{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: "/review the diff" });
  });

  it("offers the agent's commands after a leading /, Tab completing the highlighted one", async () => {
    const { input, user } = setup({ busy: false });
    await user.type(input, "/rev");
    expect((await screen.findByRole("option", { name: /\/review/u })).textContent).toContain(
      "Review the diff",
    );
    await user.type(input, "{Tab}");
    // A chip, sent as `/review`.
    expect(input.value).toBe(`${SPACER}review `);
  });

  it("runs a command that takes no input on Enter", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "/rev");
    await screen.findByRole("option", { name: /\/review/u });
    await user.type(input, "{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: "/review" });
  });

  it("offers the agent's skills mid-sentence in the form the agent expands there, replacing only the word", async () => {
    const { input, user } = setup({ busy: false });
    await user.type(input, "please run /au for this");
    input.setSelectionRange(14, 14);
    await user.type(input, "{ArrowLeft}{ArrowRight}", { skipClick: true });
    const options = await screen.findAllByRole("option");
    // Built-ins and other commands only run at the start of a message: mid-sentence they would go as plain text.
    expect(options.map((o) => o.textContent)).toEqual([expect.stringContaining("/skill:audit")]);
    await user.keyboard("{Tab}");
    expect(input.value).toBe(`please run ${SPACER}audit for this`);
    expect(input.selectionStart).toBe(19);
  });

  it("offers skills after a new line, and Esc closes them", async () => {
    const { input, user } = setup({ busy: false });
    await user.type(input, "hello{Shift>}{Enter}{/Shift}/");
    await screen.findByRole("option", { name: /\/skill:audit/u });
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("listbox", { name: "Commands" })).toBeNull();
    expect(input.value).toBe("hello\n/");
  });

  it("offers nothing for a `/` inside a path or a link", async () => {
    const { input, user } = setup({ busy: false });
    await user.type(input, "see src/ and https://x.dev/");
    expect(screen.queryByRole("listbox", { name: "Commands" })).toBeNull();
  });

  it("completes a file after @", async () => {
    const { input, user } = setup({ busy: false });
    await user.type(input, "read @pa");
    await screen.findByRole("option", { name: "@package.json" });
    await user.type(input, "{Tab}");
    expect(input.value).toBe(`read ${SPACER}package.json `);
  });

  it("completes a folder after @ as a chip, and a nested path of the folder typed so far", async () => {
    files = (q) => ({ files: q === "src/" ? ["src/app/", "src/main.ts"] : ["src/", "Makefile"] });
    const { input, user } = setup({ busy: false });
    await user.type(input, "see @");
    await screen.findByRole("option", { name: /^@src\/\s*Folder$/ });
    await user.type(input, "src/");
    await screen.findByRole("option", { name: /^@src\/app\/\s*Folder$/ });
    await user.keyboard("{ArrowDown}{Tab}");
    expect(input.value).toBe(`see ${SPACER}src/main.ts `);
  });

  it("completes an extensionless file after @ as a chip", async () => {
    files = () => ({ files: ["Makefile"] });
    const { input, user } = setup({ busy: false });
    await user.type(input, "run @Make");
    await user.click(await screen.findByRole("option", { name: "@Makefile" }));
    expect(input.value).toBe(`run ${SPACER}Makefile `);
  });

  it("sends a chosen folder and file as `@` path references", async () => {
    files = (q) => ({ files: q.startsWith("Mak") ? ["Makefile"] : ["src/"] });
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "check @sr");
    await user.type(input, "{Tab}and @Mak");
    await user.type(input, "{Tab}{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: "check @src/ and @Makefile" });
  });

  it("says when no file or folder matches the path typed", async () => {
    files = () => ({ files: [] });
    const { input, user } = setup({ busy: false });
    await user.type(input, "read @zzz");
    await screen.findByText("No file or folder matches @zzz");
    expect(screen.queryByRole("listbox", { name: "Files" })).toBeNull();
  });

  it("shows overlordd's refusal when the files cannot be listed", async () => {
    files = () => Response.json({ error: "the session host is unreachable" }, { status: 503 });
    const { input, user } = setup({ busy: false });
    await user.type(input, "read @pa");
    await screen.findByText("Can't list files: the session host is unreachable");
  });

  it("keeps every image of two pastes whose encodings overlap", async () => {
    const { input } = setup({ busy: false });
    const paste = (name: string) =>
      fireEvent.paste(input, {
        clipboardData: { files: [new File([name], `${name}.png`, { type: "image/png" })] },
      });
    paste("one");
    paste("two");
    expect(encodings).toHaveLength(2);
    await act(async () => {
      encodings[1]?.({ data: "dHdv", mimeType: "image/png", type: "image" });
      encodings[0]?.({ data: "b25l", mimeType: "image/png", type: "image" });
    });
    expect(
      screen
        .getAllByRole("button", { name: /^Open attached image/u })
        .map((chip) => chip.querySelector("img")?.getAttribute("src")),
    ).toEqual(["blob:preview-1", "blob:preview-2"]);
    expect((await screen.findAllByRole("button", { name: /^Open attached image/u })).length).toBe(
      2,
    );
  });

  it("shows a pasted image at once while it is prepared, and holds Send with the reason until it is ready", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "look");
    fireEvent.paste(input, {
      clipboardData: { files: [new File(["shot"], "shot.png", { type: "image/png" })] },
    });
    // Same turn, nothing awaited: the chip is there, preparing.
    expect(
      screen.getByRole("button", { name: "Open attached image 1 of 1 full size" }),
    ).toBeTruthy();
    expect(screen.getByLabelText("Preparing image 1")).toBeTruthy();
    const send = screen.getByRole("button", { name: "Send" });
    expect(send.hasAttribute("disabled")).toBe(true);
    // A disabled Send takes no pointer, so its tooltip never opens: the line under the box says why it is held.
    expect(screen.getByText("An image is still being prepared.")).toBeTruthy();
    await user.type(input, "{Enter}");
    expect(prompt).not.toHaveBeenCalled();
    expect(screen.getByRole("alert").textContent).toBe(
      "Not sent: An image is still being prepared. Send once it is ready.",
    );
    const image = { data: "c2hvdA==", mimeType: "image/png", type: "image" } as const;
    await act(async () => {
      encodings.at(-1)?.(image);
    });
    expect(screen.queryByLabelText("Preparing image 1")).toBeNull();
    await user.type(input, "{Enter}");
    expect(prompt).toHaveBeenCalledWith({ images: [image], message: "look" });
  });

  it("keeps one chip when the same image is pasted twice, and both when two differ", async () => {
    const { input } = setup({ busy: false });
    const paste = (bytes: string) =>
      fireEvent.paste(input, {
        clipboardData: { files: [new File([bytes], "image.png", { type: "image/png" })] },
      });
    paste("same");
    paste("same");
    await waitFor(() =>
      expect(screen.getAllByRole("button", { name: /^Open attached image/u })).toHaveLength(1),
    );
    expect(screen.getByText("That image is already attached.")).toBeTruthy();
    paste("other");
    expect(screen.getAllByRole("button", { name: /^Open attached image/u })).toHaveLength(2);
  });

  it("marks an image that failed to prepare with a retry, and keeps Send held", async () => {
    const { input, user } = setup({ busy: false });
    failures.next = ["this browser cannot draw the image"];
    fireEvent.paste(input, {
      clipboardData: { files: [new File(["bad"], "bad.png", { type: "image/png" })] },
    });
    const retry = await screen.findByRole("button", { name: /^Retry image 1/u });
    expect(screen.getByRole("button", { name: "Send" }).hasAttribute("disabled")).toBe(true);
    await user.click(retry);
    expect(screen.getByLabelText("Preparing image 1")).toBeTruthy();
  });

  it("sends an image with no text, and nothing from an empty box with no image", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "{Enter}");
    expect(prompt).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Send" }).hasAttribute("disabled")).toBe(true);
    fireEvent.paste(input, {
      clipboardData: { files: [new File(["shot"], "shot.png", { type: "image/png" })] },
    });
    const image = { data: "c2hvdA==", mimeType: "image/png", type: "image" } as const;
    await act(async () => {
      encodings.at(-1)?.(image);
    });
    expect(screen.getByRole("button", { name: "Send" }).hasAttribute("disabled")).toBe(false);
    await user.type(input, "{Enter}");
    expect(prompt).toHaveBeenCalledWith({ images: [image], message: "" });
  });

  it("puts a `$` ticket in the box as one card, and sends it as the reference the session reads", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "why is $C");
    const list = await screen.findByRole("listbox", { name: "Tasks" });
    expect(list.textContent).toContain("Sweep the README");
    await user.keyboard("{Enter}");
    expect(input.value).toBe(`why is ${SPACER}Sweep the README #C `);
    await user.type(input, "late?{Enter}");
    expect(prompt).toHaveBeenCalledWith({
      message: "why is [task C · docs-sweep · Sweep the README] late?",
    });
  });

  it("takes a card out whole on a Backspace at its end", async () => {
    const { input, user } = setup({ busy: false });
    await user.type(input, "$C");
    await screen.findByRole("listbox", { name: "Tasks" });
    await user.keyboard("{Enter}{Backspace}{Backspace}");
    expect(input.value).toBe("");
    expect(screen.queryByTestId("ref-cards")).toBeNull();
  });

  it("lists the dashboard on `%`, and choosing a row cites it, never a chip in the text", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "why is %ta");
    const list = await screen.findByRole("listbox", { name: "Dashboard" });
    expect(
      within(list)
        .getAllByRole("option")
        .map((o) => o.textContent),
    ).toEqual(["%tasksTasks · 2 blocked · 1 running"]);
    await user.keyboard("{Enter}");
    expect(input.value).toBe("why is ");
    expect(screen.queryByRole("listbox", { name: "Dashboard" })).toBeNull();
    expect(screen.getByText("Card %tasks")).toBeTruthy();
    await user.type(input, "late?{Enter}");
    const message = prompt.mock.calls[0]?.[0].message ?? "";
    expect(message).toContain("[cite · %tasks · card] ");
    expect(message).toContain("> Tasks\n> 2 blocked · 1 running");
    expect(message.endsWith("\n\nwhy is late?")).toBe(true);
  });

  it("groups the `%` rows as questions, approvals, then cards", async () => {
    const { input, user } = setup({ busy: false });
    await user.type(input, "%");
    const list = await screen.findByRole("listbox", { name: "Dashboard" });
    expect(
      within(list)
        .getAllByRole("option")
        .map((o) => o.textContent?.slice(0, 3)),
    ).toEqual(["%Q7", "%A2", "%ta"]);
    expect(list.textContent).toMatch(/Questions.*Approvals.*Cards/u);
  });

  it("offers nothing for `%` inside a word or code, and Esc closes the list", async () => {
    const { input, user } = setup({ busy: false });
    await user.type(input, "50%");
    expect(screen.queryByRole("listbox", { name: "Dashboard" })).toBeNull();
    await user.clear(input);
    await user.type(input, "run `echo %t");
    expect(screen.queryByRole("listbox", { name: "Dashboard" })).toBeNull();
    await user.clear(input);
    await user.type(input, "%t");
    await screen.findByRole("listbox", { name: "Dashboard" });
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("listbox", { name: "Dashboard" })).toBeNull();
  });

  it("sends on Enter after a lone `%`, citing nothing", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "up 5 %");
    await screen.findByRole("listbox", { name: "Dashboard" });
    await user.keyboard("{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: "up 5 %" });
  });

  it("offers no ticket for a `$` inside code", async () => {
    const { input, user } = setup({ busy: false });
    await user.type(input, "run `echo $C");
    expect(screen.queryByRole("listbox", { name: "Tasks" })).toBeNull();
  });

  it("sends on Enter after a lone `$`, choosing no ticket", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "costs $");
    await screen.findByRole("listbox", { name: "Tasks" });
    await user.keyboard("{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: "costs $" });
  });

  it("makes a skill typed in full a chip, sent exactly as typed", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "Test /skill:audit ");
    expect(input.value).toBe(`Test ${SPACER}audit `);
    expect(await screen.findByText("Chips: skill audit")).toBeTruthy();
    await user.type(input, "babiou{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: "Test /skill:audit babiou" });
  });

  it("draws a skill the session does not have as a warning chip", async () => {
    const { input, user } = setup({ busy: false });
    // The session's commands are read once the menu asks for them.
    await user.type(input, "/");
    await screen.findByRole("option", { name: /\/skill:audit/u });
    await user.type(input, "{Backspace}see /skill:nope ");
    expect(await screen.findByText("Chips: no such skill nope")).toBeTruthy();
  });

  it("deletes a chip whole on one Backspace, and steps the caret over it", async () => {
    const { input, user } = setup({ busy: false });
    await user.type(input, "a /skill:audit b");
    const end = `a ${SPACER}audit`.length;
    input.setSelectionRange(end - 2, end - 2);
    fireEvent.select(input);
    // Coming from the end, the caret lands at the chip's start.
    expect(input.selectionStart).toBe(2);
    input.setSelectionRange(end, end);
    fireEvent.select(input);
    await user.keyboard("{Backspace}");
    expect(input.value).toBe("a  b");
  });

  it("puts a chip in place of the word a completion chose", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "please /au");
    await screen.findByRole("option", { name: /\/skill:audit/u });
    await user.keyboard("{Tab}now{Enter}");
    expect(prompt).toHaveBeenCalledWith({ message: "please /skill:audit now" });
  });

  it("copies and cuts a chip as the text the agent reads", async () => {
    const { input, user } = setup({ busy: false });
    await user.type(input, "run /skill:audit now");
    input.setSelectionRange(0, input.value.length);
    const copied = clipboard();
    fireEvent.copy(input, { clipboardData: copied });
    expect(copied.getData("text/plain")).toBe("run /skill:audit now");
    // A selection reaching only into the chip cuts it whole.
    input.setSelectionRange(5, input.value.length);
    const cut = clipboard();
    fireEvent.cut(input, { clipboardData: cut });
    expect(cut.getData("text/plain")).toBe("/skill:audit now");
    expect(input.value).toBe("run ");
  });

  it("makes pasted ticket wire a chip", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.click(input);
    await user.paste("why is [task C · docs-sweep · Sweep the README] late");
    expect(input.value).toBe(`why is ${SPACER}Sweep the README #C late`);
    await user.keyboard("{Enter}");
    expect(prompt).toHaveBeenCalledWith({
      message: "why is [task C · docs-sweep · Sweep the README] late",
    });
  });

  describe("a chip's hint", () => {
    const rect = (left: number, top: number, width: number) =>
      ({ bottom: top + 20, height: 20, left, right: left + width, top, width }) as DOMRect;

    /** jsdom lays nothing out: the chip's mark gets one line box, the box's frame an origin. */
    function layOut() {
      vi.spyOn(HTMLElement.prototype, "getClientRects").mockImplementation(function (
        this: HTMLElement,
      ) {
        return (this.tagName === "MARK" ? [rect(110, 140, 60)] : []) as unknown as DOMRectList;
      });
      vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(rect(100, 100, 400));
    }
    afterEach(() => vi.restoreAllMocks());

    it("shows over the chip under the pointer, placed from the box's corner, and goes when the pointer leaves", async () => {
      const { input, user } = setup({ busy: false });
      await user.type(input, "run /skill:audit now");
      await screen.findByText("Chips: skill audit");
      layOut();
      fireEvent.pointerMove(input, { clientX: 120, clientY: 150 });
      const tip = await screen.findByRole("tooltip");
      expect(tip.textContent).toBe("Audit the code");
      // At the chip's top-left corner in the box's frame; the bubble's own CSS lifts it above that point.
      expect(tip.style.left).toBe("10px");
      expect(tip.style.top).toBe("40px");
      fireEvent.pointerMove(input, { clientX: 400, clientY: 150 });
      await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull());
      fireEvent.pointerMove(input, { clientX: 120, clientY: 150 });
      await screen.findByRole("tooltip");
      fireEvent.pointerLeave(input);
      await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull());
    });

    it("shows while the box has the focus and the caret sits against the chip, and goes on blur", async () => {
      const { input, user } = setup({ busy: false });
      await user.type(input, "run /skill:audit now");
      layOut();
      const end = `run ${SPACER}audit`.length;
      input.setSelectionRange(end, end);
      fireEvent.select(input);
      fireEvent.focus(input);
      expect((await screen.findByRole("tooltip")).textContent).toBe("Audit the code");
      fireEvent.blur(input);
      await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull());
    });
  });

  it("refuses a prompt over the body cap, with why, and sends nothing", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.click(input);
    await user.paste("x".repeat(1024 * 1024));
    await user.keyboard("{Enter}");
    expect((await screen.findByRole("alert")).textContent).toContain("over 960 KiB");
    expect(prompt).not.toHaveBeenCalled();
  });

  it("opens /model with its query and returns to the composer after Enter switches", async () => {
    const { input, prompt, user } = setup({ busy: false });
    await user.type(input, "/model M1{Enter}");

    const search = await screen.findByRole<HTMLInputElement>("combobox", { name: "Search models" });
    expect(search.value).toBe("M1");
    await screen.findByRole("option", { name: /^M1/u });
    await user.keyboard("{Enter}");

    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name: "Model and thinking" })).toBeNull(),
    );
    expect(document.activeElement).toBe(input);
    expect(prompt).not.toHaveBeenCalled();
  });

  it("says why OMP refused a model switch", async () => {
    liveModel = { name: "Other", ref: "mimic/other" };
    switchRefusal = "model not found";
    const { user } = setup({ busy: false });
    await user.click(await screen.findByRole("button", { name: /^Model: Other\./u }));
    await user.click(await screen.findByRole("combobox", { name: "Effort" }));
    await user.click(await screen.findByRole("option", { name: "high" }));
    await user.click(screen.getByRole("button", { name: "Switch model" }));
    expect(await screen.findByText("model not found")).toBeTruthy();
  });

  it("opens the model picker from its chip; Escape closes it back to the chip, a click outside closes it", async () => {
    const { input, user } = setup({ busy: false });
    const chip = await screen.findByRole("button", { name: /^Model: Default\./u });
    await user.click(chip);
    const search = await screen.findByRole("combobox", { name: "Search models" });
    expect(screen.getByRole("dialog", { name: "Model and thinking" })).toBeTruthy();
    expect(await screen.findByRole("combobox", { name: "Effort" })).toBeTruthy();
    await waitFor(() => expect(document.activeElement).toBe(search));
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(document.activeElement).toBe(chip);
    await user.click(chip);
    await screen.findByRole("dialog", { name: "Model and thinking" });
    await user.click(input);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("stops through Stop & send with an empty box: the first press arms, the second stops; Queue waits for words", async () => {
    const { abort, input, user } = setup({ busy: true });
    const action = screen.getByRole("button", { name: "Queue" });
    expect(action.hasAttribute("disabled")).toBe(true);
    await user.type(input, "next");
    expect(action.hasAttribute("disabled")).toBe(false);
    await user.clear(input);
    await user.click(screen.getByRole("radio", { name: /^Stop & send:/u }));
    expect(abort).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Stop & send" }));
    expect(abort).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Stop now?" }));
    await waitFor(() => expect(abort).toHaveBeenCalledOnce());
  });

  it("walks the suggestions with the arrows, wrapping, and takes the highlighted one", async () => {
    const { input, user } = setup({ busy: false });
    await user.type(input, "/");
    await screen.findByRole("option", { name: /\/review/u });
    const names = () => screen.getAllByRole("option").map((o) => o.getAttribute("aria-selected"));
    expect(names()[0]).toBe("true");
    await user.keyboard("{ArrowUp}");
    expect(names().at(-1)).toBe("true");
    await user.keyboard("{ArrowDown}");
    expect(names()[0]).toBe("true");
    await user.keyboard("{ArrowDown}{Tab}");
    expect(input.value).not.toBe("/");
  });

  it("keeps the chips drawn behind the box scrolled with it", async () => {
    const { input, user } = setup({ busy: false });
    await user.type(input, "run /skill:audit now");
    input.scrollTop = 30;
    fireEvent.scroll(input);
    expect(screen.getByTestId("ref-cards").scrollTop).toBe(30);
  });

  describe("rewinding to an earlier message", () => {
    /** The browser's own editing, which jsdom has none of: each call is kept with the range it replaced. */
    function browserEditing(box: HTMLTextAreaElement) {
      const edits: { command: string; range: [number, number]; value: string }[] = [];
      Object.defineProperty(document, "execCommand", {
        configurable: true,
        value: (command: string, _ui: boolean, value: string) => {
          const range: [number, number] = [box.selectionStart, box.selectionEnd];
          edits.push({ command, range, value });
          box.setRangeText(value, range[0], range[1], "end");
          box.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertText" }));
          return true;
        },
      });
      return edits;
    }

    afterEach(() => {
      Reflect.deleteProperty(document, "execCommand");
    });

    async function rewind(user: ReturnType<typeof userEvent.setup>) {
      await user.click(screen.getByRole("button", { name: "More conversation actions" }));
      await user.click(
        await screen.findByRole("menuitem", { name: /Rewind to an earlier message/u }),
      );
      await user.click(await screen.findByRole("button", { name: /first question/u }));
    }

    it("replaces a draft through the browser's editing, so Ctrl+Z gives it back", async () => {
      const { input, onRewound, user } = setup({ busy: false });
      const edits = browserEditing(input);
      await user.type(input, "my draft");
      edits.length = 0;
      await rewind(user);
      await waitFor(() => expect(input.value).toBe("first question"));
      expect(edits).toEqual([{ command: "insertText", range: [0, 8], value: "first question" }]);
      expect(onRewound).toHaveBeenCalledTimes(1);
    });

    it("puts the message in an empty box, its chips made chips again", async () => {
      const { input, user } = setup({ busy: false });
      rewound = "run /skill:audit now";
      await user.type(input, "/");
      await screen.findByRole("option", { name: /\/skill:audit/u });
      await user.type(input, "{Backspace}");
      await rewind(user);
      await waitFor(() => expect(input.value).toBe(`run ${SPACER}audit now`));
      expect(await screen.findByText("Chips: skill audit")).toBeTruthy();
    });
  });

  it("attaches a large video by storing it, names its path in the prompt, and says why one over 100 MB is refused", async () => {
    const { input, prompt, user } = setup({ busy: false });
    const video = new File(["v"], "clip 720p.mp4", { type: "video/mp4" });
    await user.upload(screen.getByLabelText("Files to attach"), video);
    expect(await screen.findByText("1 B")).toBeTruthy();
    await user.type(input, "what happens at 0:12?{Enter}");
    expect(prompt).toHaveBeenCalledWith({
      message:
        "what happens at 0:12?\n\nAttached file: /q/uploads/1-clip_720p.mp4 (video/mp4, 1 B)",
    });
    const huge = new File(["v"], "talk.mov", { type: "video/quicktime" });
    Object.defineProperty(huge, "size", { value: 140 * 1024 * 1024 });
    await user.upload(screen.getByLabelText("Files to attach"), huge);
    expect(
      screen.getByText(
        "talk.mov is 140.0 MB: a prompt attaches files up to 100.0 MB. Cut or compress it, or give the agent its path on the host.",
      ),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Remove talk.mov" })).toBeNull();
  });
});

describe("the composer's draft", () => {
  it("is as it was left, attachments and excerpts included, when the chat opens again, until it is sent", async () => {
    const excerpt = { excerpt: "Approve as is?", source: { at: null, author: "Lead", key: null } };
    const first = setup({ busy: false, cited: [excerpt] });
    await first.user.type(first.input, "half a thought");
    await first.user.upload(
      screen.getByLabelText("Files to attach"),
      new File(["shot"], "shot.png", { type: "image/png" }),
    );
    await first.user.upload(
      screen.getByLabelText("Files to attach"),
      new File(["v"], "clip.mp4", { type: "video/mp4" }),
    );
    expect(await screen.findByText("1 B")).toBeTruthy();
    cleanup();

    const { input, prompt, user } = setup({ busy: false });
    expect(input.value).toBe("half a thought");
    expect(screen.getByRole("list", { name: "Cited in the next message" }).textContent).toContain(
      "Approve as is?",
    );
    expect(screen.getByRole("button", { name: "Remove clip.mp4" })).toBeTruthy();
    await act(async () => {
      encodings.at(-1)?.({ data: "c2hvdA==", mimeType: "image/png", type: "image" });
    });
    expect(
      screen.getByRole("button", { name: "Open attached image 1 of 1 full size" }),
    ).toBeTruthy();
    await user.type(input, "{Enter}");
    expect(prompt).toHaveBeenCalledWith({
      images: [{ data: "c2hvdA==", mimeType: "image/png", type: "image" }],
      message: `${formatCited([excerpt], "half a thought")}\n\nAttached file: /q/uploads/1-clip.mp4 (video/mp4, 1 B)`,
    });
    cleanup();

    setup({ busy: false });
    expect(screen.getByRole<HTMLTextAreaElement>("combobox", { name: "Message" }).value).toBe("");
    expect(screen.queryByRole("list", { name: "Cited in the next message" })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Remove/u })).toBeNull();
  });

  it("is each chat's own: one chat's draft never shows in another", async () => {
    const alpha = setup({ busy: false, session: "alpha" });
    await alpha.user.type(alpha.input, "to alpha");
    cleanup();
    const beta = setup({ busy: false, session: "beta" });
    expect(beta.input.value).toBe("");
    await beta.user.type(beta.input, "to beta");
    cleanup();
    expect(setup({ busy: false, session: "alpha" }).input.value).toBe("to alpha");
    cleanup();
    expect(setup({ busy: false, session: "beta" }).input.value).toBe("to beta");
  });

  it("comes back after a reload with its text and caret", async () => {
    const first = setup({ busy: false });
    await first.user.type(first.input, "hello world{ArrowLeft}{ArrowLeft}");
    cleanup();
    // A reload: this visit's drafts are gone, the browser's store keeps the text.
    composerDrafts.clearVisit();
    const { input } = setup({ busy: false });
    expect(input.value).toBe("hello world");
    expect(input.selectionStart).toBe(9);
  });

  it("leaves the draft written after coming back alone when the prompt of the earlier visit lands", async () => {
    const first = setup({ busy: false });
    let landed: () => void = () => undefined;
    first.prompt.mockImplementationOnce(
      () =>
        new Promise<undefined>((resolve) => {
          landed = () => resolve(undefined);
        }),
    );
    // An agent command is not drawn before it is answered: its box clears only when the prompt lands.
    await first.user.type(first.input, "/review x{Enter}");
    cleanup();
    const back = setup({ busy: false });
    await back.user.type(back.input, "new thought");
    await act(async () => landed());
    cleanup();
    // The earlier visit's unsent command is still in the box it came back to; its late landing wiped nothing.
    expect(setup({ busy: false }).input.value).toContain("new thought");
  });
});

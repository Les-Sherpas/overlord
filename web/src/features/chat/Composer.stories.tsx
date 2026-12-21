import { SPACER } from "@overlord/core/chat/chips";
import type { PendingCitation } from "@overlord/core/chat/cite";
import { type ChatState, initial } from "@overlord/core/chat/fold";
import type { Sent } from "@overlord/core/chat/outbox";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { type ComponentProps, useState } from "react";
import { expect, fn, userEvent, waitFor, within } from "storybook/test";
import { NEVER_ANSWERED, NOW } from "../../../.storybook/app";
import { withReading } from "../../../.storybook/frame";
import { Composer } from "./Composer";
import { Queued } from "./Queued";

const SESSION = "LumpyLavoisier";

/** The composer with the page's citation state around it, as the chat page holds it: `cited` is where it starts. */
function WithCitations({
  cited: initialCited,
  setCited: _,
  ...props
}: ComponentProps<typeof Composer>) {
  const [cited, setCited] = useState<readonly PendingCitation[]>(initialCited);
  return <Composer {...props} cited={cited} setCited={setCited} />;
}

/** The chat state of a turn running since two minutes: its queue as given, what it is reading now. */
function running(queue: Partial<ChatState["queue"]> = {}): ChatState {
  return {
    ...initial([
      {
        at: NOW - 120_000,
        call: { id: "c1", name: "read" },
        id: "tool-1",
        key: "tool:1",
        role: "tool",
        text: "read: Composer.test.tsx",
        ts: null,
      },
    ]),
    busy: true,
    queue: { followUp: [], steering: [], ...queue },
    startedAt: Date.now() - 134_000,
  };
}

const meta = {
  args: {
    abort: fn(async () => undefined),
    session: SESSION,
    busy: false,
    chat: null,
    cited: [],
    compact: fn(async () => undefined),
    deliver: fn(async () => undefined),
    onRewound: fn(),
    disabled: null,
    project: "/p",
    prompt: fn(async () => undefined),
    startNew: fn(async () => undefined),
    stopped: false,
    setCited: fn(),
    ticket: null,
  },
  component: Composer,
  decorators: [withReading("wide")],
  parameters: {
    // The box is a combobox over its completions, as ARIA 1.2 allows a textarea to be; axe 4 still flags the role.
    a11y: {
      config: { rules: [{ enabled: false, id: "aria-allowed-role", selector: "textarea" }] },
    },
    api: {
      [`GET /api/sessions/${SESSION}/commands`]: {
        commands: [
          { name: "compact", source: "builtin" },
          {
            description: "Minecraft or Create mod questions",
            name: "skill:answer-minecraft",
            source: "skill",
          },
          { description: "Ship a feature end to end", name: "skill:feature", source: "skill" },
        ],
      },
      [`GET /api/sessions/${SESSION}/thinking`]: {
        current: "low",
        levels: ["off", "low", "high"],
        model: { name: "Default", ref: "mimic/default" },
      },
      "GET /api/settings": { rows: [], sections: [] },
    },
  },
  title: "Organisms/Chat/Composer",
  render: (args) => <WithCitations {...args} />,
} satisfies Meta<typeof Composer>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The box, typed into as the browser types: Testing Library's typing patches the box in ways the browser's own does not. */
async function box(canvas: {
  findByRole: (role: string, options: { name: string }) => Promise<HTMLElement>;
}) {
  // The story's world mounts its router before the composer: the box is awaited, as play runs on the first paint.
  const found = await canvas.findByRole("combobox", { name: "Message" });
  if (!(found instanceof HTMLTextAreaElement)) {
    throw new Error("the composer has no textarea");
  }
  found.focus();
  return {
    found,
    type: (words: string) => document.execCommand("insertText", false, words),
  };
}

/** The resting bar: a new turn is the one destination, Enter says so, the model and thinking chips are on screen. */
export const Idle: Story = {};

/** Two cited passages, each with its own note field; the first already holds a note. */
export const CitedWithNotes: Story = {
  args: {
    cited: [
      {
        comment: "Why this approach and not a queue?",
        excerpt: "I moved the retry into the land step so a red check requeues the slot.",
        id: "c1",
        source: { at: NOW - 60_000, author: "FizzyMeitner", key: "assistant:1" },
      },
      {
        excerpt: "The orchestrator calls the oldest ready slot first.",
        id: "c2",
        source: { at: NOW - 30_000, author: "FizzyMeitner", key: "assistant:2" },
      },
    ],
  },
};

/** omp's proposed next message as grey text in the empty box: Tab or Right inserts it, Esc or typing dismisses it. */
export const ProposedNextMessage: Story = {
  args: {
    prediction: { accepted: fn(), choices: ["run the tests and show me the diff"], shown: fn() },
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await box(canvas);
    await expect(canvas.getByText("run the tests and show me the diff")).toBeTruthy();
  },
};

/** Typing: Send takes the primary fill the moment there are words. */
export const Typing: Story = {
  play: async ({ canvas }) => {
    (await box(canvas)).type("Rebase #588 on main and run the web gate");
    await waitFor(() => expect(canvas.getByRole("button", { name: "Send" })).toBeEnabled());
  },
};

/** A long message grows the box to its cap and scrolls inside it; the bar under it does not move. */
export const LongText: Story = {
  play: async ({ canvas }) => {
    (await box(canvas)).type(
      Array.from(
        { length: 14 },
        (_, i) => `Line ${i + 1}: the queue must show what it holds.`,
      ).join("\n"),
    );
    await waitFor(() => expect(canvas.getByRole("button", { name: "Send" })).toBeEnabled());
  },
};

/** While a turn runs: the target line says what it is reading, Queue is checked, Enter queues after it, ⌘/Ctrl+Enter steers. */
export const Busy: Story = { args: { busy: true, chat: running() } };

/** A turn with one steering message and two queued, as the agent reports them: the counts sit on the destinations. */
export const RunningWithQueue: Story = {
  args: {
    busy: true,
    chat: running({
      followUp: ["And then rebase #588.", "Tell me when it is live."],
      steering: ["Use the https remote instead."],
    }),
  },
  render: (args) => (
    <>
      <Queued
        deliver={fn()}
        dismiss={fn()}
        listed={[]}
        queue={args.chat?.queue ?? { followUp: [], steering: [] }}
        remove={fn()}
        resend={fn()}
        unsent={[]}
      />
      <WithCitations {...args} />
    </>
  ),
};

/** Steer chosen for the next message: the glyph switch checks the arrow, the action becomes Steer (the row's one word). */
export const SteerSelected: Story = {
  args: { busy: true, chat: running({ followUp: ["And then rebase #588."] }) },
  play: async ({ canvas }) => {
    (await box(canvas)).type("use the https remote instead");
    await userEvent.click(await canvas.findByRole("radio", { name: /^Steer/u }));
    await expect(canvas.getByRole("button", { name: "Steer" })).toBeEnabled();
    await expect(canvas.getAllByText("Steer")).toHaveLength(1);
  },
};

/** Stop & send chosen: the one destination drawn in the danger triplet, because it stops the turn. */
export const StopAndSendSelected: Story = {
  args: { busy: true, chat: running() },
  play: async ({ canvas }) => {
    (await box(canvas)).type("drop that, do this instead");
    await userEvent.click(await canvas.findByRole("radio", { name: /^Stop & send:/u }));
    await expect(canvas.getAllByText("Stop & send")).toHaveLength(1);
  },
};

const SENDING: Sent = {
  body: { message: "And then rebase #588.", streamingBehavior: "followUp" },
  cid: "s1",
  entry: { at: NOW, id: "u", key: "user:1", role: "user", text: "And then rebase #588.", ts: null },
  error: null,
  queue: "followUp",
  status: "sending",
};

/** A message sent into a running turn and not yet listed by the agent: its row says sending, with a spinner. */
export const Sending: Story = {
  args: { busy: true, chat: running() },
  render: (args) => (
    <>
      <Queued
        deliver={fn()}
        dismiss={fn()}
        listed={[]}
        queue={{ followUp: [], steering: [] }}
        remove={fn()}
        resend={fn()}
        unsent={[SENDING]}
      />
      <WithCitations {...args} />
    </>
  ),
};

/** The same send refused: why, and Retry or Dismiss on the row. */
export const FailedSend: Story = {
  args: { busy: true, chat: running() },
  render: (args) => (
    <>
      <Queued
        deliver={fn()}
        dismiss={fn()}
        listed={[]}
        queue={{ followUp: [], steering: [] }}
        remove={fn()}
        resend={fn()}
        unsent={[{ ...SENDING, error: "overlordd refused the prompt", status: "failed" }]}
      />
      <WithCitations {...args} />
    </>
  ),
};

/** A message that did not go (an agent command refused): the reason under the bar, the text still in the box. */
export const NotSent: Story = {
  args: { prompt: fn(async () => Promise.reject(new Error("overlordd refused the prompt"))) },
  play: async ({ canvas }) => {
    (await box(canvas)).type("/handoff");
    await userEvent.keyboard("{Enter}");
    await canvas.findByText("overlordd refused the prompt");
  },
};

const IMAGE =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

/** An image attached (thumbnail, remove) and a video still uploading (name, size, spinner). */
export const ImageAndUpload: Story = {
  parameters: {
    api: { ...meta.parameters.api, [`POST /api/sessions/${SESSION}/uploads`]: NEVER_ANSWERED },
  },
  play: async ({ canvas }) => {
    const { found } = await box(canvas);
    const bytes = Uint8Array.from(atob(IMAGE), (c) => c.charCodeAt(0));
    const paste = (file: File) => {
      const data = new DataTransfer();
      data.items.add(file);
      found.dispatchEvent(
        new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: data }),
      );
    };
    paste(new File([bytes], "shot.png", { type: "image/png" }));
    paste(new File(["v".repeat(2_400_000)], "clip 720p.mp4", { type: "video/mp4" }));
    await canvas.findByRole("list", { name: "Attached files" });
  },
};

/** Over the 960 KiB cap: refused with the fix, nothing sent. */
export const OverBodyCap: Story = {
  play: async ({ canvas }) => {
    const { type } = await box(canvas);
    type("x".repeat(1024 * 1024));
    await waitFor(() => expect(canvas.getByRole("button", { name: "Send" })).toBeEnabled());
    await userEvent.keyboard("{Enter}");
    await canvas.findByText(/over 960 KiB/u);
  },
};

/**
 * The model and thinking chip's popover, the bar at the bottom of the window as on the chat page: anchored above the
 * chip, the recent models, the current one marked, a long name cut, every thinking level inside the panel.
 */
export const ModelPicker: Story = {
  decorators: [
    (Story) => (
      <div className="flex h-[calc(100dvh-2rem)] flex-col justify-end">
        <Story />
      </div>
    ),
  ],
  parameters: {
    api: {
      ...meta.parameters.api,
      [`GET /api/sessions/${SESSION}/thinking`]: {
        current: "high",
        levels: ["off", "minimal", "low", "medium", "high", "xhigh"],
        model: { name: "auto", ref: "mimic/auto" },
      },
      [`GET /api/sessions/${SESSION}/last-request`]: { request: null },
      [`GET /api/sessions/${SESSION}/models`]: {
        recent: 2,
        rows: [
          {
            current: true,
            id: "auto",
            name: "auto",
            provider: "mimic",
            thinking: ["low", "medium", "high"],
            thinkingLevel: "high",
          },
          { id: "default", name: "Default", provider: "mimic" },
          { id: "opus-4-5", name: "Claude Opus 4.5", provider: "anthropic" },
          {
            id: "qwen3-coder-480b-a35b-instruct-turbo-preview-2026-11",
            name: "Qwen3 Coder 480B A35B Instruct Turbo Preview (November 2026 build)",
            provider: "openrouter",
            roles: [
              { role: "plan", label: "plan" },
              { role: "task", label: "task" },
            ],
            thinking: ["medium", "high", "xhigh"],
            thinkingLevel: "xhigh",
          },
          { id: "gpt-6-sol", name: "GPT-6 Sol", provider: "openai" },
        ],
        total: 5,
      },
    },
  },
  play: async ({ canvas }) => {
    await userEvent.click(await canvas.findByRole("button", { name: /^Model: auto\./u }));
    await within(document.body).findByRole("combobox", { name: "Search models" });
  },
};

/** The reads of a session on `mimic/auto`. */
const AUTO_API = {
  ...meta.parameters.api,
  [`GET /api/sessions/${SESSION}/thinking`]: {
    current: "high",
    levels: ["off", "low", "high"],
    model: { name: "auto", ref: "mimic/auto" },
  },
};

/** On `mimic/auto` the chip shows what Mimic served the last request with, on the accent fill: Mimic chose it. */
export const AutoRouted: Story = {
  parameters: {
    api: {
      ...AUTO_API,
      [`GET /api/sessions/${SESSION}/last-request`]: {
        request: {
          at: "2026-12-13T16:40:00.000Z",
          callerModel: "auto",
          cohort: "routed",
          provider: "Anthropic",
          targetEffort: "medium",
          targetModel: "claude-sonnet-5-5",
        },
      },
    },
  },
};

/** A fallback provider served the last request: the info fill, the provider named, no level for a model with none. */
export const AutoFallback: Story = {
  parameters: {
    api: {
      ...AUTO_API,
      [`GET /api/sessions/${SESSION}/last-request`]: {
        request: {
          at: "2026-12-13T16:41:00.000Z",
          callerModel: "auto",
          cohort: null,
          provider: "OpenRouter",
          targetEffort: null,
          targetModel: "deepseek/deepseek-v4.1-flash",
        },
      },
    },
  },
};

/** `/` at the start: the agent's commands, the first one chosen, its keys in the heading. */
export const SlashMenu: Story = {
  play: async ({ canvas }) => {
    (await box(canvas)).type("/");
    await canvas.findByRole("listbox", { name: "Commands" });
  },
};

/** The attach door's menu: an image, any file, a folder; paste and drop work anywhere on the bar. */
export const AttachMenu: Story = {
  play: async ({ canvas }) => {
    await userEvent.click(await canvas.findByRole("button", { name: "Attach a file" }));
    await within(document.body).findByRole("menu");
  },
};

/** The session is not ready: the reason under the bar, the draft still taken, nothing sendable. */
export const NotReady: Story = {
  args: { disabled: `${SESSION} is starting; it takes messages once it is ready.` },
};

/** A stopped session: a draft box only, no chips, no doors. */
export const Stopped: Story = {
  args: {
    disabled: `${SESSION} stopped, so nothing can be sent. You can still write a draft.`,
    stopped: true,
  },
};

/** A phone's bar (288px, under the 470px container line): words drop to icons, the action keeps its word's icon. */
export const Narrow: Story = {
  args: { busy: true, chat: running({ followUp: ["one"], steering: ["two"] }) },
  decorators: [
    (Story) => (
      <div className="w-72">
        <Story />
      </div>
    ),
  ],
};

/**
 * A skill typed in full becomes its chip; the browser's own undo takes the chip back to the words typed, redo makes
 * it again, and the message goes out as the agent reads it.
 */
export const SkillChip: Story = {
  play: async ({ args, canvas }) => {
    const { found, type } = await box(canvas);
    type("Test /skill:answer-minecraft ");
    await waitFor(() => expect(found.value).toBe(`Test ${SPACER}answer-minecraft `));
    await expect(canvas.getByText("Chips: skill answer-minecraft")).toBeInTheDocument();
    document.execCommand("undo");
    await waitFor(() => expect(found.value).toBe("Test /skill:answer-minecraft "));
    await expect(canvas.queryByText("Chips: skill answer-minecraft")).toBeNull();
    document.execCommand("redo");
    await waitFor(() =>
      expect(canvas.getByText("Chips: skill answer-minecraft")).toBeInTheDocument(),
    );
    found.setSelectionRange(found.value.length, found.value.length);
    type("babiou");
    canvas.getByRole("button", { name: "Send" }).click();
    await waitFor(() =>
      expect(args.prompt).toHaveBeenCalledWith({
        message: "Test /skill:answer-minecraft babiou",
      }),
    );
  },
};

/** Every kind of chip at rest, pasted at once: a leading command, a skill, one the session lacks, a ticket. */
export const EveryKind: Story = {
  play: async ({ canvas }) => {
    const { type } = await box(canvas);
    type(
      "/compact keep /skill:feature and /skill:nope for [task C · docs-sweep · Sweep the README] ",
    );
    await waitFor(() =>
      expect(
        canvas.getByText(
          "Chips: command compact, skill feature, no such skill nope, ticket Sweep the README",
        ),
      ).toBeInTheDocument(),
    );
  },
};

/** A completion chosen with Tab puts its chip in place of the word typed. */
export const ChosenSkill: Story = {
  play: async ({ canvas }) => {
    const { found, type } = await box(canvas);
    type("please /answ");
    await canvas.findByRole("option", { name: /answer-minecraft/u });
    found.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key: "Tab" }));
    await waitFor(() => expect(found.value).toBe(`please ${SPACER}answer-minecraft `));
    await expect(canvas.getByText("Chips: skill answer-minecraft")).toBeInTheDocument();
  },
};

const FILES = `GET /api/sessions/${SESSION}/files`;

/** `@` at the start of a word: the session's folders (marked) and files, a folder chosen becoming its chip. */
export const FileMention: Story = {
  parameters: {
    api: {
      ...meta.parameters.api,
      [FILES]: { files: ["docs/", "src/", "src/app/", "Makefile", "README.md", "src/main.ts"] },
    },
  },
  play: async ({ canvas }) => {
    const { type } = await box(canvas);
    type("look at @");
    await canvas.findByRole("option", { name: /^@src\/\s*Folder$/u });
  },
};

/** An `@` path nothing matches: the popup says so instead of vanishing. */
export const FileMentionNoMatch: Story = {
  parameters: { api: { ...meta.parameters.api, [FILES]: { files: [] } } },
  play: async ({ canvas }) => {
    (await box(canvas)).type("look at @zzz");
    await canvas.findByText("No file or folder matches @zzz");
  },
};

/** The files could not be listed: overlordd's reason shows where the list would be. */
export const FileMentionError: Story = {
  parameters: {
    api: {
      ...meta.parameters.api,
      [FILES]: { body: { error: "the session host is unreachable" }, status: 503 },
    },
  },
  play: async ({ canvas }) => {
    (await box(canvas)).type("look at @src");
    await canvas.findByText("Can't list files: the session host is unreachable");
  },
};

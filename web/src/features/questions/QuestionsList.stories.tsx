import { NO_VOCAB } from "@overlord/api/vocab";
import type { QuestionsWaiting } from "@overlord/core/questions/waiting";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { withPanel } from "../../../.storybook/app";
import { withDock } from "../../../.storybook/dock";
import { ASKS, CARD_ASK, MERGE } from "./fixtures";
import { QuestionsList } from "./QuestionsList";

const WAITING: QuestionsWaiting = {
  asks: [...ASKS, CARD_ASK],
  count: ASKS.length + 2,
  label: "items",
  nodes: [],
  requested: new Map(),
  users: [],
};

const meta = {
  args: {
    main: "Lead",
    now: Date.now(),
    pointed: null,
    project: "/test/workspace",
    sessions: ["Lead", "Ann"],
    vocab: NO_VOCAB,
    waiting: WAITING,
  },
  component: QuestionsList,
  decorators: [
    withPanel,
    withDock,
    (Story) => (
      <div className="flex max-h-[32rem] w-96 flex-col overflow-y-auto rounded-lg bg-popover text-sm ring-1 ring-foreground/10">
        <Story />
      </div>
    ),
  ],
  parameters: {
    api: {
      "GET /api/approvals": { approvals: [MERGE] },
      "GET /api/node-approvals": { approvals: [] },
    },
  },
  title: "Organisms/Questions/QuestionsList",
} satisfies Meta<typeof QuestionsList>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The asks, the main session's first, then the approvals, each oldest first. */
export const Waiting: Story = {};

/** The same in the dark. */
export const WaitingDark: Story = { globals: { theme: "dark" } };

/** Opened at an ask: it scrolls into view. */
export const Pointed: Story = { args: { pointed: CARD_ASK.id } };

/** Nothing waits: one line. */
export const Nothing: Story = { args: { waiting: { ...WAITING, asks: [], count: 0 } } };

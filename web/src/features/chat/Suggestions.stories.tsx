import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { Suggestions } from "./Suggestions";

/** The completions at the caret, drawn in a box the size of a composer. */
const meta = {
  args: {
    anchor: { left: 16, top: 40 },
    choose: fn(),
    highlight: 0,
    id: "suggestions",
    items: [
      {
        detail: "Summarise the conversation so far",
        insert: "/compact",
        key: "compact",
        label: "/compact",
        runs: true,
      },
      { detail: "Switch this agent's model", insert: "/model ", key: "model", label: "/model" },
      {
        detail: "Jump to an earlier point and branch",
        insert: "/tree",
        key: "tree",
        label: "/tree",
        runs: true,
      },
      {
        detail: "Run the review skill",
        insert: "/skill:review ",
        key: "skill:review",
        label: "/skill:review",
      },
    ],
    label: "Commands",
  },
  component: Suggestions,
  decorators: [
    (Story) => (
      <div className="relative h-72 w-[min(40rem,90vw)] rounded-xl border bg-card">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Chat/Suggestions",
} satisfies Meta<typeof Suggestions>;

export default meta;
type Story = StoryObj<typeof meta>;

/** `/`: the agent's commands and the session's skills. */
export const Commands: Story = {};

/** `/` mid-sentence (`please run /`): the session's skills alone, in the `/skill:<name>` form the agent expands there. */
export const InlineSkills: Story = {
  args: {
    anchor: { left: 96, top: 40 },
    items: [
      {
        detail: "Take a request to its end through the right pipeline",
        insert: "/skill:do ",
        key: "skill:do",
        label: "/skill:do",
      },
      {
        detail: "Run the review skill",
        insert: "/skill:review ",
        key: "skill:review",
        label: "/skill:review",
      },
      {
        detail: "Audit the code",
        insert: "/skill:audit ",
        key: "skill:audit",
        label: "/skill:audit",
      },
    ],
  },
};

/** `@`: the session's files. */
export const Files: Story = {
  args: {
    items: [
      {
        detail: "web/src/features/chat",
        insert: "@web/src/features/chat/InlineAsk.tsx ",
        key: "a",
        label: "InlineAsk.tsx",
      },
      {
        detail: "web/src/features/chat",
        insert: "@web/src/features/chat/fold.ts ",
        key: "b",
        label: "fold.ts",
      },
      { detail: "src/api", insert: "@src/api/transcript.ts ", key: "c", label: "transcript.ts" },
    ],
    label: "Files",
  },
};

/** `$`: the workspace's tickets, each becoming a reference. */
export const Tasks: Story = {
  args: {
    items: [
      {
        detail: "inline-ask",
        insert: "",
        key: "9",
        label: "#9",
        chip: {
          kind: "task",
          task: { id: "9", slug: "inline-ask", title: "inline_ask: YES/NO/REFINE buttons" },
        },
      },
      {
        detail: "storybook-refresh",
        insert: "",
        key: "Q",
        label: "#Q",
        chip: {
          kind: "task",
          task: {
            id: "Q",
            slug: "storybook-refresh",
            title: "Bring Overlord's Storybook up to date",
          },
        },
      },
      {
        detail: "file-side-panel",
        insert: "",
        key: "R",
        label: "#R",
        chip: {
          kind: "task",
          task: {
            id: "R",
            slug: "file-side-panel",
            title: "Chat: file paths open a right side panel",
          },
        },
      },
    ],
    label: "Tickets",
  },
};

/** The third one highlighted, as the arrow keys move it. */
export const Highlighted: Story = { args: { highlight: 2 } };

/** Above the line being typed, when the page has no room below it. */
export const Above: Story = { args: { anchor: { bottom: 40, left: 16 } } };

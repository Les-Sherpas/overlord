import type { Meta, StoryObj } from "@storybook/react-vite";
import { SETTINGS_API } from "../fixtures";
import { PartEditor } from "./PartEditor";

const TITLES = { lead: "Main session", orchestrator: "Orchestrator", worker: "Worker" };

const meta = {
  title: "Organisms/Settings/PartEditor",
  component: PartEditor,
  args: {
    id: "worker",
    off: [],
    project: "/test/workspace",
    readers: { fork: null, roles: ["worker"], sessions: 3, shared: false, titles: TITLES },
  },
  decorators: [(Story) => <div className="w-[min(52rem,95vw)]">{Story()}</div>],
  parameters: { api: SETTINGS_API },
} satisfies Meta<typeof PartEditor>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A role's own part: its blocks, its rules and its history bar. */
export const OwnPart: Story = {};

/** A shared part: the panel saying who else reads it. */
export const Shared: Story = {
  args: {
    id: "common",
    readers: {
      fork: null,
      roles: ["lead", "worker", "orchestrator"],
      sessions: 5,
      shared: true,
      titles: TITLES,
    },
  },
};

/** A part with one rule turned off here. */
export const RuleOff: Story = { args: { off: ["gate"] } };

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

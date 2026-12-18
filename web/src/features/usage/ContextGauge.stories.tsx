import type { SessionStatus } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { ContextGauge } from "./ContextGauge";

const PROJECT = "/test/workspace";

const status = (percent: number): SessionStatus => ({
  asks: [],
  compacting: false,
  context: { percent, tokens: Math.round(percent * 2000), window: 200_000 },
  main: false,
  profile: "worker",
  ready: true,
  running: true,
  session: "LumpyLavoisier",
  session_file: "s",
  workspace: PROJECT,
  working: false,
});

const at = (percent: number): Story => ({
  parameters: { api: { "GET /api/sessions/LumpyLavoisier/status": status(percent) } },
});

const meta = {
  title: "Molecules/Usage/ContextGauge",
  component: ContextGauge,
  args: { project: PROJECT, session: "LumpyLavoisier" },
  decorators: [(Story) => <div className="@container flex w-96 justify-end">{Story()}</div>],
} satisfies Meta<typeof ContextGauge>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Under half: ok. */
export const Roomy: Story = at(31);

/** From half to 80: warn. */
export const Filling: Story = at(72);

/** Past 80: destructive. */
export const Full: Story = at(93);

/** In a narrow composer row the word is only spoken. */
export const Narrow: Story = {
  ...at(72),
  decorators: [(Story) => <div className="@container flex w-72 justify-end">{Story()}</div>],
};

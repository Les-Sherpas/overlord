import type { SessionStatus } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, within } from "storybook/test";
import { ContextMeter } from "./ContextMeter";

const PROJECT = "/test/workspace";

const status = (percent: number, over: Partial<SessionStatus> = {}): SessionStatus => ({
  asks: [],
  compacting: false,
  context: { percent, tokens: Math.round(percent * 2000), window: 200_000 },
  ready: true,
  main: false,
  session_file: "s",
  profile: "worker",
  running: true,
  session: "LumpyLavoisier",
  workspace: PROJECT,
  working: false,
  ...over,
});

const meta = {
  args: { session: "LumpyLavoisier", project: PROJECT },
  component: ContextMeter,
  decorators: [
    (Story) => (
      <div className="flex h-9 w-[min(40rem,100vw)] items-stretch border-t bg-sidebar text-(length:--text-sm) leading-5">
        <Story />
      </div>
    ),
  ],
  parameters: { docs: { story: { inline: false } }, layout: "padded" },
  title: "Organisms/Usage/ContextMeter",
} satisfies Meta<typeof ContextMeter>;

export default meta;
type Story = StoryObj<typeof meta>;

const at = (percent: number, over?: Partial<SessionStatus>): Story => ({
  parameters: { api: { "GET /api/sessions/LumpyLavoisier/status": status(percent, over) } },
  play: async ({ canvasElement }) => {
    await expect(await within(canvasElement).findByRole("status")).toBeVisible();
  },
});

/** Under half: ok. */
export const Roomy: Story = at(31);
/** From half to 80: warn. */
export const Filling: Story = at(72);
/** Above 80: destructive. */
export const Nearly: Story = at(91);
/** A turn is running: the button waits. */
export const Working: Story = at(72, { working: true });
/** A compaction is running: the button shows it. */
export const Summarising: Story = at(88, { compacting: true });

import { explained, SCHEDULE_ROLES, userSchedule } from "@overlord/api/testing/schedules";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, within } from "storybook/test";
import { NEVER_ANSWERED, withPanel } from "../../../.storybook/app";
import { ScheduleForm } from "./ScheduleForm";

const MODELS = { models: ["mimic/claude-haiku-5-5", "mimic/claude-opus-5-5"], no_tool_choice: [] };
const EXPLAIN = "POST /api/schedules/explain";

const meta = {
  args: {
    onCancel: fn(),
    onSaved: fn(),
    project: "/test/workspace",
    roles: [...SCHEDULE_ROLES],
    schedule: null,
  },
  component: ScheduleForm,
  decorators: [
    withPanel,
    (Story) => (
      <div className="flex h-[46rem] w-96 flex-col border border-border bg-sidebar">
        <Story />
      </div>
    ),
  ],
  parameters: { api: { "GET /api/models": MODELS } },
  title: "Organisms/Schedules/ScheduleForm",
} satisfies Meta<typeof ScheduleForm>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Add: blank, Save off until the When text is read. */
export const Blank: Story = {};

/** The same in the dark. */
export const BlankDark: Story = { globals: { theme: "dark" } };

/** Edit: the schedule's fields filled in. */
export const Editing: Story = {
  args: {
    schedule: userSchedule({
      model: "mimic/claude-opus-5-5",
      name: "morning-digest",
      prompt: "Summarise yesterday's merged pull requests.",
      schedule: "0 8 * * 1-5",
      title: "Morning digest",
    }),
  },
};

/** The When text explained: the sentence, the cron and the next five runs; Save on. */
export const Explained: Story = {
  parameters: {
    api: {
      "GET /api/models": MODELS,
      [EXPLAIN]: explained("0 9 * * 1-5", "at 09:00, Monday to Friday"),
    },
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.type(canvas.getByRole("textbox", { name: /When/u }), "weekdays at 9{Enter}");
    await expect(await canvas.findByText(/Monday to Friday/u)).toBeVisible();
  },
};

/** While overlordd reads the When text. */
export const Explaining: Story = {
  ...Explained,
  parameters: { api: { "GET /api/models": MODELS, [EXPLAIN]: NEVER_ANSWERED } },
  play: async ({ canvasElement }) => {
    await userEvent.type(
      within(canvasElement).getByRole("textbox", { name: /When/u }),
      "weekdays at 9{Enter}",
    );
  },
};

/** On a phone. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };

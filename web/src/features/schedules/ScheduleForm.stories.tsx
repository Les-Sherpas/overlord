import { explained, SCHEDULE_ROLES, userSchedule } from "@overlord/api/testing/schedules";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, waitFor, within } from "storybook/test";
import { NEVER_ANSWERED, withPanel } from "../../../.storybook/app";
import { ScheduleForm } from "./ScheduleForm";

const MODELS = {
  efforts: { "mimic/claude-opus-5-5": ["steady", "deliberate"] },
  models: ["mimic/claude-haiku-5-5", "mimic/claude-opus-5-5"],
  no_tool_choice: [],
};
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
      <div className="flex h-[46rem] w-full max-w-96 flex-col border border-border bg-sidebar">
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
      model: "mimic/claude-opus-5-5:deliberate",
      name: "morning-digest",
      prompt: "Summarise yesterday's merged pull requests.",
      schedule: "0 8 * * 1-5",
      title: "Morning digest",
    }),
  },
};

/** Edit: the role's override remains visible after a catalog update removed its effort. */
export const RemovedEffort: Story = {
  ...Editing,
  parameters: {
    api: {
      "GET /api/models": {
        ...MODELS,
        efforts: { "mimic/claude-opus-5-5": ["steady"] },
      },
    },
  },
};

/** Edit: a worker schedule that works in a named clone, shown as its stored path. */
export const EditingWithRepository: Story = {
  args: {
    schedule: userSchedule({
      name: "weekly-rebase",
      profile: "worker",
      prompt: "Rebase the fork on upstream and open a pull request.",
      repo: "/home/loup/code/work/oh-my-pi",
      schedule: "0 4 * * 1",
      title: "Weekly fork rebase",
    }),
  },
};

/** Save refused for a worker with no repository where the workspace names none: overlordd's words, before any run. */
export const RepositoryRefused: Story = {
  parameters: {
    api: {
      "GET /api/models": MODELS,
      [EXPLAIN]: explained("0 9 * * 1-5", "at 09:00, Monday to Friday"),
      "POST /api/schedules": {
        body: {
          error:
            "workspace /perso/overlord names no repository: pass --repo <path|owner/name|name> for the clone this ticket works in",
        },
        status: 409,
      },
    },
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.type(canvas.getByRole("textbox", { name: /Title/u }), "Weekly fork rebase");
    await userEvent.type(canvas.getByRole("textbox", { name: /Prompt/u }), "Rebase the fork.");
    await userEvent.type(canvas.getByRole("textbox", { name: /When/u }), "weekdays at 9{Enter}");
    const save = canvas.getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toBeEnabled());
    await userEvent.click(save);
    await expect(await canvas.findByText(/names no repository/u)).toBeVisible();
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

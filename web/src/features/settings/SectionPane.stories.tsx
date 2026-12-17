import { settingsQuery } from "@overlord/api/settings/query";
import type { Group } from "@overlord/core/settings/rows";
import { settingsSections } from "@overlord/core/settings/sections";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fn, userEvent, within } from "storybook/test";
import { SectionPane } from "./SectionPane";

const PROJECT = "/story/workspace";
const sections = settingsSections(STORY_SETTINGS);

function group(id: string): Group {
  const found = sections.find((s) => s.id === id)?.group;
  if (found === undefined) {
    throw new Error(`no section ${id} in the story fixture`);
  }
  return found;
}

/** Every state of a row on one list: changed, default, asks to confirm, on restart, a sealed secret needed, a missing key. */
const ROW_STATES: Group = {
  allAsk: false,
  note: null,
  parts: [
    {
      fold: false,
      shown: [...group("models").parts, ...group("security").parts].flatMap((p) => p.shown),
      title: null,
    },
  ],
  section: "Models",
};

const meta = {
  title: "Settings/SectionPane",
  component: SectionPane,
  args: { group: group("merge"), onSection: fn(), project: PROJECT, reveal: null },
  decorators: [
    (Story) => {
      // Rows read the payload under its key (a sealed secret asks whether the key opens it); nothing is fetched.
      const queryClient = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity } } });
      queryClient.setQueryData(settingsQuery(PROJECT).queryKey, STORY_SETTINGS);
      return (
        <QueryClientProvider client={queryClient}>
          <div className="w-full max-w-[52rem] bg-popover p-6 max-md:p-4">
            <Story />
          </div>
        </QueryClientProvider>
      );
    },
  ],
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof SectionPane>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The Merge section: the auto-merge option first, then the admin merge ladder and the other merge rows. */
export const Merge: Story = {};

/** A row in each state the page draws. */
export const RowStates: Story = { args: { group: ROW_STATES } };

/** The schedules, one line each: name and what it queues, the schedule in words and as written, next runs, switch, Edit. */
export const Schedules: Story = { args: { group: group("automation") } };

/** Edit open on a daily schedule: the builder, what it means and the next runs. */
export const ScheduleEditorBuilder: Story = {
  args: { group: group("automation") },
  play: async ({ canvasElement }) => {
    await userEvent.click(
      await within(canvasElement).findByRole("button", { name: "Edit schedule artifacts-clean" }),
    );
  },
};

/** Edit open on a schedule the builder cannot show: it opens on the raw expression. */
export const ScheduleEditorAdvanced: Story = {
  args: { group: group("automation") },
  play: async ({ canvasElement }) => {
    await userEvent.click(
      await within(canvasElement).findByRole("button", { name: "Edit schedule quarter-report" }),
    );
  },
};

/** Edit open on a weekly schedule: the days as toggles, the time beside them. */
export const ScheduleEditorWeekly: Story = {
  args: { group: group("automation") },
  play: async ({ canvasElement }) => {
    await userEvent.click(
      await within(canvasElement).findByRole("button", { name: "Edit schedule digest" }),
    );
  },
};

/** Edit open on a schedule no preset says whole: a picker for each of the five fields. */
export const ScheduleEditorCustom: Story = {
  args: { group: group("automation") },
  play: async ({ canvasElement }) => {
    await userEvent.click(
      await within(canvasElement).findByRole("button", {
        name: "Edit schedule working-hours-scan",
      }),
    );
  },
};

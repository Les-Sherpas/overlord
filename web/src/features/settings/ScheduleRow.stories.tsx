import type { SettingRow } from "@overlord/api/client/types.gen";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { userEvent, within } from "storybook/test";
import { ROW_LIST } from "./Row";
import { ScheduleRow } from "./ScheduleRow";

const PROJECT = "/story/workspace";

/** The fixture's crontab row for schedule `name`. */
function cronRow(name: string): SettingRow {
  const found = STORY_SETTINGS.rows.find((r) => r.id === `cron.${name}`);
  if (found === undefined) {
    throw new Error(`no schedule ${name} in the story fixture`);
  }
  return found;
}

/** Opens the schedule's editor. */
function edit(name: string): NonNullable<Story["play"]> {
  return async ({ canvasElement }) => {
    await userEvent.click(
      await within(canvasElement).findByRole("button", { name: `Edit schedule ${name}` }),
    );
  };
}

const meta = {
  title: "Organisms/Settings/ScheduleRow",
  component: ScheduleRow,
  args: { project: PROJECT, row: cronRow("artifacts-clean") },
  decorators: [
    (Story) => (
      <ul className={`${ROW_LIST} w-[min(56rem,90vw)]`}>
        <Story />
      </ul>
    ),
  ],
  parameters: { api: { "GET /api/settings": STORY_SETTINGS } },
} satisfies Meta<typeof ScheduleRow>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A daily schedule: its name and what it queues, the schedule in words and as written, next runs, switch, Edit. */
export const Daily: Story = {};

/** A schedule that is off. */
export const Off: Story = { args: { row: cronRow("upgrade-advise") } };

/** Several expressions at once. */
export const Several: Story = { args: { row: cronRow("quarter-report") } };

/** Edit open on a daily schedule: the builder, what it means and the next runs. */
export const EditorBuilder: Story = { play: edit("artifacts-clean") };

/** Edit open on a schedule the builder cannot show: it opens on the raw expression. */
export const EditorAdvanced: Story = {
  args: { row: cronRow("quarter-report") },
  play: edit("quarter-report"),
};

/** Edit open on a weekly schedule: the days as toggles, the time beside them. */
export const EditorWeekly: Story = { args: { row: cronRow("digest") }, play: edit("digest") };

/** Edit open on a schedule no preset says whole: a picker for each of the five fields. */
export const EditorCustom: Story = {
  args: { row: cronRow("working-hours-scan") },
  play: edit("working-hours-scan"),
};

/** The editor in the dark. */
export const EditorDark: Story = { ...EditorBuilder, globals: { theme: "dark" } };

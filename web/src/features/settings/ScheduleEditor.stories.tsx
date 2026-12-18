import type { SettingRow } from "@overlord/api/client/types.gen";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { ScheduleEditor } from "./ScheduleEditor";

/** The fixture's crontab row for schedule `name`. */
function cronRow(name: string): SettingRow {
  const found = STORY_SETTINGS.rows.find((r) => r.id === `cron.${name}`);
  if (found === undefined) {
    throw new Error(`no schedule ${name} in the story fixture`);
  }
  return found;
}

const meta = {
  title: "Organisms/Settings/ScheduleEditor",
  component: ScheduleEditor,
  args: {
    onOpenChange: fn(),
    open: true,
    project: "/story/workspace",
    row: cronRow("artifacts-clean"),
  },
} satisfies Meta<typeof ScheduleEditor>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A daily schedule in the builder (`ScheduleBuilder`): the preset, the time, what it means and the next runs. */
export const Builder: Story = {};

/** A weekly schedule: the days as toggles. */
export const Weekly: Story = { args: { row: cronRow("digest") } };

/** Several expressions: the raw text. */
export const Advanced: Story = { args: { row: cronRow("quarter-report") } };

/** On a phone. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };

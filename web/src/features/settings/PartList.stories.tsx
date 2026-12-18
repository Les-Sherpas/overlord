import type { Group } from "@overlord/core/settings/rows";
import { settingsSections } from "@overlord/core/settings/sections";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { PartList } from "./PartList";

/** The rows of section `id`'s parts, as the page shows them. */
function rowsOf(id: string): Group["parts"][number]["shown"] {
  const group = settingsSections(STORY_SETTINGS).find((s) => s.id === id)?.group;
  if (group === undefined) {
    throw new Error(`no section ${id} in the story fixture`);
  }
  return group.parts.flatMap((p) => p.shown);
}

const meta = {
  title: "Organisms/Settings/PartList",
  component: PartList,
  args: { project: "/story/workspace", quietAsk: false, shown: rowsOf("merge") },
  decorators: [(Story) => <div className="w-[min(56rem,95vw)]">{Story()}</div>],
  parameters: { api: { "GET /api/settings": STORY_SETTINGS } },
} satisfies Meta<typeof PartList>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The Merge rows in one card. */
export const Merge: Story = {};

/** Schedules: each one line, its switch folded in. */
export const Schedules: Story = { args: { shown: rowsOf("automation") } };

/** A list whose rows all ask to confirm: they say so once, above, instead. */
export const QuietAsk: Story = { args: { quietAsk: true } };

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

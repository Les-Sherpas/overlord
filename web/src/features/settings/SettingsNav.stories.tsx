import { changedRows, settingsSections } from "@overlord/core/settings/sections";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { SettingsNav } from "./SettingsNav";

const sections = settingsSections(STORY_SETTINGS);

const meta = {
  title: "Organisms/Settings/SettingsNav",
  component: SettingsNav,
  args: {
    changed: 0,
    current: "merge",
    onPick: fn(),
    onQuery: fn(),
    query: "",
    sections: sections.map((s) => ({ ...s, alert: undefined, changed: 0 })),
  },
  decorators: [
    (Story) => (
      <div className="w-60 bg-sidebar p-3">
        <Story />
      </div>
    ),
  ],
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof SettingsNav>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The sections grouped under their tab, Merge open. */
export const Default: Story = {};

/** Changed counts on their sections, the Changed entry on top, and Secrets' warn dot while its key is missing. */
export const WithChangesAndAlert: Story = {
  args: { changed: changedRows(STORY_SETTINGS).length, sections },
};

/** While a search runs no section is current. */
export const Searching: Story = { args: { current: null, query: "token", sections } };

/** A phone's first screen: every entry a 44 px target with a chevron. */
export const Phone: Story = { args: { current: null, phone: true, sections } };

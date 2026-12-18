import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { MARKETPLACES, SKILLS } from "./fixtures";
import { Skills } from "./Skills";

const meta = {
  title: "Organisms/Settings/Skills",
  component: Skills,
  args: { onSection: fn() },
  decorators: [(Story) => <div className="w-[min(52rem,95vw)]">{Story()}</div>],
  parameters: {
    api: {
      "GET /api/plugins/marketplaces": MARKETPLACES,
      "GET /api/skills": { skills: SKILLS },
      "GET /api/skills/dropped-entries": { entries: [] },
    },
  },
} satisfies Meta<typeof Skills>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Every skill the agents load, by source, each with its switch. */
export const Listed: Story = {};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

/** No skill yet. */
export const Empty: Story = {
  parameters: {
    api: {
      "GET /api/plugins/marketplaces": MARKETPLACES,
      "GET /api/skills": { skills: [] },
      "GET /api/skills/dropped-entries": { entries: [] },
    },
  },
};

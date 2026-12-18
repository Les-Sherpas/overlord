import { REFERENCE_VIEW, REVIEW_VIEW } from "@overlord/api/testing/plugins";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { ConsentDialog } from "./ConsentDialog";

const [REFERENCE] = REFERENCE_VIEW.plugins;
const [REVIEW] = REVIEW_VIEW.plugins;
if (REFERENCE === undefined || REVIEW === undefined) {
  throw new Error("the plugin fixtures each hold a plugin");
}

const meta = {
  title: "Organisms/Plugins/ConsentDialog",
  component: ConsentDialog,
  args: { onOpenChange: fn(), open: true, plugin: REFERENCE },
} satisfies Meta<typeof ConsentDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

/** What a plugin asks before its screens run: its screens, every permission, what it gives the sessions. */
export const Reference: Story = {};

/** A plugin waiting for review. */
export const Review: Story = { args: { plugin: REVIEW } };

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

/** On a phone. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };

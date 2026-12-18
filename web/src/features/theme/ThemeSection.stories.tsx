import { builtinTheme } from "@overlord/core/theme/builtins";
import type { Theme } from "@overlord/core/theme/themeTokens";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import {
  keepColourTheme,
  removeColourTheme,
  selectColourTheme,
  startColourTheme,
} from "./colourTheme";
import { ThemeSection } from "./ThemeSection";

/** The pane saves to this browser and draws on the page at once: each story starts on the default. */
const meta = {
  beforeEach: () => {
    startColourTheme();
    selectColourTheme("blue");
    return () => selectColourTheme("blue");
  },
  component: ThemeSection,
  decorators: [
    (Story) => (
      <div className="w-[min(40rem,90vw)]">
        <Story />
      </div>
    ),
  ],
  title: "Organisms/Theme/ThemeSection",
} satisfies Meta<typeof ThemeSection>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Blue is the default and cannot be removed. */
export const Default: Story = {
  play: async ({ canvasElement }) => {
    const pane = within(canvasElement);
    await expect(pane.getByRole("button", { name: "Remove" })).toBeDisabled();
  },
};

/** A built-in is chosen from the select and drawn at once. */
export const SoftGreen: Story = {
  play: async ({ canvasElement }) => {
    const pane = within(canvasElement);
    await userEvent.click(pane.getByRole("combobox"));
    await userEvent.click(await within(document.body).findByRole("option", { name: "Soft green" }));
    await expect(document.documentElement.style.getPropertyValue("--primary")).not.toBe("");
  },
};

const DUSK: Theme = { ...(builtinTheme("monochrome") as Theme), id: "dusk", name: "Dusk" };

/** An imported theme can be removed. */
export const Imported: Story = {
  beforeEach: () => {
    keepColourTheme(DUSK);
    return () => removeColourTheme("dusk");
  },
  play: async ({ canvasElement }) => {
    const pane = within(canvasElement);
    await expect(pane.getByRole("button", { name: "Remove" })).toBeEnabled();
  },
};

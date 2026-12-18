import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { HeaderCell } from "./HeaderCell";
import { type StoryRow, StoryTable } from "./storyTable";

/** A header cell needs its table's live header: every story draws it in the table `useDataTable` builds. */
const meta = {
  component: HeaderCell<StoryRow>,
  parameters: { layout: "fullscreen" },
  render: () => <StoryTable name="story" />,
  title: "Molecules/Table/HeaderCell",
} satisfies Meta;

export default meta;
/** The table builds the props: no story passes args. */
type Story = StoryObj;

/** Hover the header row for the handles; drag one, or focus it and use the arrows. */
export const Resizable: Story = {};

/** The same table in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

/** The keyboard widens Owner by one step, and Reset column widths puts it back. */
export const KeyboardResize: Story = {
  render: () => <StoryTable name="story-keyboard" />,
  play: async ({ canvasElement }) => {
    localStorage.removeItem("workspace.table.story-keyboard.widths");
    const canvas = within(canvasElement);
    const handle = canvas.getByRole("separator", { name: "Resize Owner" });
    handle.focus();
    await userEvent.keyboard("{ArrowRight}");
    await expect(handle).toHaveAttribute("aria-valuenow", "148");
    await userEvent.click(canvas.getByRole("button", { name: "Columns" }));
    await userEvent.click(
      await within(document.body).findByRole("menuitem", { name: "Reset column widths" }),
    );
    await expect(handle).toHaveAttribute("aria-valuenow", "140");
    // The menu is gone, its focus guards with it.
    await waitFor(() => expect(document.querySelector("[data-base-ui-focus-guard]")).toBeNull());
  },
};

/** Sorted by a header's menu. */
export const Sorted: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: /^Owner/u }));
    await expect(await within(document.body).findByRole("menu")).toBeTruthy();
  },
};

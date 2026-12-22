import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { type StoryRow, StoryTable } from "./storyTable";
import { Toolbar } from "./Toolbar";

/** The toolbar reads its table's live state: every story draws it above the table `useDataTable` builds. */
const meta = {
  component: Toolbar<StoryRow>,
  parameters: { layout: "fullscreen" },
  render: () => <StoryTable name="story-toolbar" />,
  title: "Organisms/Table/Toolbar",
} satisfies Meta;

export default meta;
/** The table builds the props: no story passes args. */
type Story = StoryObj;

/** Search, Filter, View and Columns over three rows. */
export const Default: Story = {};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

/** A search that matches one row: its count and the chip that clears it. */
export const Searched: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.type(canvas.getByRole("textbox", { name: "Search" }), "cache");
    const table = within(canvas.getByRole("table", { name: "Tickets" }));
    await expect(table.getByText("Bust the asset cache")).toBeVisible();
    await expect(table.queryByText("Fix the login redirect")).not.toBeInTheDocument();
    await expect(
      table.queryByText("Write the release notes for the next version"),
    ).not.toBeInTheDocument();
  },
};

/** The View menu open: group, sort, columns. */
export const ViewMenu: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: /^View/u }));
    await expect(await within(document.body).findByRole("menu")).toBeTruthy();
  },
};

/** On a phone: Filter folds into View. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };

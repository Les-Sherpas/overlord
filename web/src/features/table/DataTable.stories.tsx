import type { View } from "@overlord/core/table/view";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import type { Col } from "./features";
import { useDataTable } from "./useDataTable";

type Row = {
  readonly id: string;
  readonly title: string;
  readonly owner: string;
  readonly age: string;
};

const ROWS: readonly Row[] = [
  { age: "2m", id: "t1", owner: "Ann", title: "Fix the login redirect" },
  { age: "1h", id: "t2", owner: "Bo", title: "Write the release notes for the next version" },
  { age: "3d", id: "t3", owner: "Cy", title: "Bust the asset cache" },
];

/** ID and Owner and Age have widths the reader can drag; Title takes the rest. */
const COLUMNS: readonly Col<Row>[] = [
  { accessorFn: (r) => r.id, id: "id", meta: { from: "sm", label: "ID" }, minSize: 48, size: 64 },
  {
    accessorFn: (r) => r.title,
    id: "title",
    meta: { label: "Title", primary: true },
    minSize: 200,
  },
  {
    accessorFn: (r) => r.owner,
    id: "owner",
    maxSize: 320,
    meta: { aside: true, label: "Owner" },
    minSize: 80,
    size: 140,
  },
  {
    accessorFn: (r) => r.age,
    id: "age",
    meta: { aside: true, className: "text-right", label: "Age" },
    minSize: 56,
    size: 80,
  },
];

const VIEW: View = { filters: {}, group: null, q: "", sort: [] };

/** A list page's two parts as a page draws them, its widths kept under the story's own name. */
function Table({ name }: { readonly name: string }) {
  const [view, setView] = useState(VIEW);
  const { toolbar, body } = useDataTable({
    columns: COLUMNS,
    empty: { description: "Add one.", icon: null, title: "No tickets yet" },
    groups: [],
    label: "Tickets",
    name,
    noun: (n) => (n === 1 ? "ticket" : "tickets"),
    onView: setView,
    rowId: (r) => r.id,
    rowOptions: {
      link: () => ({ follow: () => undefined, href: "#" }),
    },
    rows: ROWS,
    toolbarOptions: {
      searchLabel: "/ search tickets",
    },
    view,
  });
  return (
    <div className="flex flex-col gap-3 p-4">
      {toolbar}
      {body}
    </div>
  );
}

const meta = {
  args: { name: "story" },
  component: Table,
  parameters: { layout: "fullscreen" },
  title: "Features/Table/DataTable",
} satisfies Meta<typeof Table>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Hover the header row for the handles; drag one, or focus it and use the arrows. */
export const Resizable: Story = {};

/** The same table in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

/** The keyboard widens Owner by one step, and Reset column widths puts it back. */
export const KeyboardResize: Story = {
  args: { name: "story-keyboard" },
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

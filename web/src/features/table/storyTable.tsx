import type { View } from "@overlord/core/table/view";
import { useState } from "react";
import { Button } from "@/components/atoms/Button";
import type { Col } from "./features";
import { useDataTable } from "./useDataTable";

export type StoryRow = {
  readonly id: string;
  readonly title: string;
  readonly owner: string;
  readonly age: string;
};

const ROWS: readonly StoryRow[] = [
  { age: "2m", id: "t1", owner: "Ann", title: "Fix the login redirect" },
  { age: "1h", id: "t2", owner: "Bo", title: "Write the release notes for the next version" },
  { age: "3d", id: "t3", owner: "Cy", title: "Bust the asset cache" },
];

/** ID and Owner and Age have widths the reader can drag; Title takes the rest. */
const COLUMNS: readonly Col<StoryRow>[] = [
  { accessorFn: (r) => r.id, id: "id", meta: { from: "sm", label: "ID" }, minSize: 48, size: 64 },
  {
    accessorFn: (r) => r.title,
    id: "title",
    meta: { label: "Title", primary: true, search: true },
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

/** A list page's two parts as a page draws them, its widths kept under `name`: the stage the table stories share. */
export function StoryTable({
  name,
  rows = ROWS,
  selectable = false,
}: {
  readonly name: string;
  readonly rows?: readonly StoryRow[];
  /** Checkboxes on the rows, and the selection bar with a Close action while any is checked. */
  readonly selectable?: boolean;
}) {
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
    selectable,
    bulk: (chosen, clear) => (
      <Button onClick={clear} size="dense" variant="outline">
        Close {chosen.length}
      </Button>
    ),
    rowOptions: {
      link: () => ({ follow: () => undefined, href: "#" }),
    },
    rows,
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

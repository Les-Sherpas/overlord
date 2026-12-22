import { SETTLE_MS } from "@overlord/core/announce";
import type { View } from "@overlord/core/table/view";
import {
  act,
  cleanup,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { InAppLink } from "@/lib/links";
import { stubMatchMedia } from "@/test/matchMedia";
import { type Col, oneOf } from "./features";
import { useColumnVisibility } from "./state";
import { useDataTable } from "./useDataTable";

type Row = {
  readonly id: string;
  readonly title: string;
  readonly status: string;
  readonly progress?: number;
};

/** A list page's two parts as the page draws them: the toolbar, then the table. */
function DataTable(props: Parameters<typeof useDataTable<Row>>[0]) {
  const { toolbar, body } = useDataTable(props);
  return (
    <>
      {toolbar}
      {body}
    </>
  );
}

const ROWS: readonly Row[] = [
  { id: "a", progress: 40, status: "working", title: "Fix the login" },
  { id: "b", status: "queued", title: "Write the docs" },
];

const COLUMNS: readonly Col<Row>[] = [
  {
    accessorFn: (r) => r.id,
    id: "id",
    meta: { from: "sm", label: "ID" },
  },
  {
    accessorFn: (r) => r.title,
    id: "title",
    meta: { label: "Title", primary: true },
  },
  {
    accessorFn: (r) => r.status,
    filterFn: oneOf,
    id: "status",
    meta: { aside: true, filter: true, label: "Status" },
  },
  {
    accessorFn: (r) => r.progress,
    cell: ({ getValue }) => `${String(getValue())}%`,
    id: "progress",
    meta: { aside: true, label: "Progress" },
  },
];

const VIEW: View = { filters: {}, group: null, q: "", sort: [] };
const EMPTY = { description: "Add one.", icon: null, title: "No things yet" };

function renderTable({
  rows = ROWS,
  columns = COLUMNS,
  rowLink = (r) => ({ follow: () => undefined, href: `/things/${r.id}` }),
}: {
  readonly rows?: readonly Row[];
  readonly columns?: readonly Col<Row>[];
  readonly rowLink?: (row: Row) => InAppLink | null;
} = {}): void {
  render(
    <DataTable
      columns={columns}
      empty={EMPTY}
      groups={[]}
      label="Things"
      name="things"
      noun={(n) => (n === 1 ? "thing" : "things")}
      onView={() => undefined}
      rowId={(r) => r.id}
      rowOptions={{
        link: rowLink,
      }}
      rows={rows}
      toolbarOptions={{
        searchLabel: "/ search things",
      }}
      view={VIEW}
    />,
  );
}

function headers(): string[] {
  return within(screen.getByRole("table", { name: "Things" }))
    .getAllByRole("columnheader")
    .map((h) => h.textContent ?? "");
}

/** The table with its view held in state, as a page holds it in the URL: a search filters the rows. */
function Searchable({
  initial = VIEW,
  filterInView = false,
}: {
  readonly initial?: View;
  readonly filterInView?: boolean;
}) {
  const [view, setView] = useState(initial);
  return (
    <DataTable
      columns={COLUMNS.map((c) =>
        c.id === "title" ? { ...c, meta: { ...c.meta, search: true } } : c,
      )}
      empty={EMPTY}
      groups={[]}
      label="Things"
      name="things"
      noun={(n) => (n === 1 ? "thing" : "things")}
      onView={setView}
      rowId={(r) => r.id}
      rows={ROWS}
      toolbarOptions={{
        filterInView: filterInView,
        searchLabel: "/ search things",
      }}
      view={view}
    />
  );
}

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

/** The toolbar's count, whose digits sit in elements of their own. */
const counted = (text: string) =>
  screen.getAllByText((_, el) => el?.textContent === text).at(-1) as HTMLElement;

describe("DataTable", () => {
  it("on a phone reads as a list: an aside column's cell moves under the title, a blank one is left out", () => {
    vi.stubGlobal("innerWidth", 390);
    renderTable();
    expect(headers()).toEqual(["Title"]);
    const [first, second] = screen.getAllByRole("link", { name: /^(Fix|Write)/u });
    if (first === undefined || second === undefined) throw new Error("no row controls");
    const firstCell = first.closest("td");
    const secondCell = second.closest("td");
    expect(firstCell?.textContent).toBe("Fix the loginStatus: workingProgress: 40%");
    // The row's control is still named by its title alone; the second line sits beside it, not inside.
    expect(first.textContent).toBe("Fix the login");
    expect(secondCell?.textContent).toBe("Write the docsStatus: queued");
  });

  it("from `sm` up draws the aside columns as columns again", () => {
    vi.stubGlobal("innerWidth", 1024);
    renderTable();
    expect(headers()).toEqual(["ID", "Title", "Status", "Progress"]);
    expect(screen.getByRole("link", { name: "Fix the login" }).closest("td")?.textContent).toBe(
      "Fix the login",
    );
  });

  it("on a touch screen offers the toolbar's + Filter, and the search names no `/`", () => {
    vi.stubGlobal("innerWidth", 1024);
    stubMatchMedia(true);
    renderTable();
    expect(screen.getByRole("button", { name: "Filter" })).toBeTruthy();
    expect(screen.getByRole("textbox", { name: "Search" }).getAttribute("placeholder")).toBe(
      "search things",
    );
  });

  it("on a phone leaves out of the second line an aside cell its column draws as nothing", () => {
    vi.stubGlobal("innerWidth", 390);
    const columns = COLUMNS.map(
      (c): Col<Row> =>
        c.id === "status"
          ? {
              ...c,
              cell: ({ row }) => (row.original.status === "queued" ? null : row.original.status),
            }
          : c,
    );
    renderTable({ columns });
    const second = screen.getByRole("link", { name: /^Write/u }).closest("td");
    // Neither an empty slot nor a label with nothing after it.
    expect(second?.textContent).toBe("Write the docs");
    const first = screen.getByRole("link", { name: /^Fix/u }).closest("td");
    expect(first?.textContent).toBe("Fix the loginStatus: workingProgress: 40%");
  });

  it("hides a column empty in every row, and offers it in the columns menu as empty, disabled", async () => {
    vi.stubGlobal("innerWidth", 1024);
    renderTable({ rows: ROWS.map(({ progress: _, ...r }) => r) });
    expect(headers()).toEqual(["ID", "Title", "Status"]);
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    const progress = await screen.findByRole("menuitemcheckbox", { name: /^Progress/u });
    expect(progress.textContent).toBe("Progressempty");
    expect(progress.getAttribute("aria-disabled")).toBe("true");
    expect(progress.getAttribute("aria-checked")).toBe("false");
  });

  it("draws a `rowLink` column's cell as the row's link again, out of the tab order", async () => {
    vi.stubGlobal("innerWidth", 1024);
    const followed: string[] = [];
    const columns = COLUMNS.map((c) =>
      c.id === "status" ? { ...c, meta: { ...c.meta, rowLink: true as const } } : c,
    );
    renderTable({
      columns,
      rowLink: (r) => ({ follow: () => followed.push(r.id), href: `/things/${r.id}` }),
    });
    const cell = screen.getByText("working").closest("a");
    expect(cell?.getAttribute("href")).toBe("/things/a");
    expect(cell?.tabIndex).toBe(-1);
    if (cell === null || cell === undefined) throw new Error("no link in the cell");
    await userEvent.click(cell);
    // The cell's link is followed once, not again through the row's primary control.
    expect(followed).toEqual(["a"]);
    // The row's one control in the tab order is its primary cell's.
    const row = cell.closest("tr");
    expect(
      [...(row?.querySelectorAll<HTMLElement>("a, button") ?? [])].filter((e) => e.tabIndex >= 0),
    ).toHaveLength(1);
  });

  it("says the count in a status of its own once typing rests, not on every key", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("innerWidth", 1024);
    render(<Searchable />);
    // The visible count is no live region: every keystroke would queue it.
    expect(counted("2 things").closest("[aria-live]")).toBeNull();
    const status = screen.getByRole("status");
    const said: string[] = [];
    const watch = new MutationObserver(() => {
      if (status.textContent !== "") {
        said.push(status.textContent ?? "");
      }
    });
    watch.observe(status, { characterData: true, childList: true, subtree: true });
    const search = screen.getByRole("textbox", { name: "Search" });
    // "x" leaves one row, "xz" none: two counts while typing, a key apart.
    fireEvent.change(search, { target: { value: "x" } });
    expect(counted("1 of 2 things")).toBeTruthy();
    await act(() => vi.advanceTimersByTimeAsync(100));
    fireEvent.change(search, { target: { value: "xz" } });
    expect(counted("0 of 2 things")).toBeTruthy();
    await act(() => vi.advanceTimersByTimeAsync(SETTLE_MS - 50));
    expect(said).toEqual([]);
    await act(() => vi.advanceTimersByTimeAsync(100));
    watch.disconnect();
    expect(said).toEqual(["0 of 2 things"]);
  });

  it("with no row at all draws the page's empty state in place of the table", () => {
    renderTable({ rows: [] });
    expect(screen.queryByRole("table")).toBeNull();
    expect(screen.getByText("No things yet")).toBeTruthy();
    expect(screen.getByText("Add one.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Clear filters" })).toBeNull();
  });

  it("says how many rows a search hides, and Clear filters draws them again", async () => {
    vi.stubGlobal("innerWidth", 1024);
    render(<Searchable />);
    fireEvent.change(screen.getByRole("textbox", { name: "Search" }), {
      target: { value: "nothing like it" },
    });
    expect(screen.queryByRole("table")).toBeNull();
    expect(screen.queryByText("No things yet")).toBeNull();
    expect(screen.getByText("No things match “nothing like it”")).toBeTruthy();
    expect(screen.getByText("2 things are hidden by the search.")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(
      within(screen.getByRole("table", { name: "Things" })).getByText("Fix the login"),
    ).toBeTruthy();
  });
});

/** The test columns with widths: ID, Status and Progress resize, Title takes the rest. */
const SIZED: readonly Col<Row>[] = COLUMNS.map((c) => {
  if (c.id === "id" || c.id === "progress") {
    return { ...c, size: 64 };
  }
  return c.id === "status" ? { ...c, maxSize: 200, minSize: 80, size: 120 } : c;
});

const WIDTHS_KEY = "workspace.table.things.widths";

/** A column's drawn width, from the table's `col`. */
function width(id: string): string {
  return document.querySelector<HTMLElement>(`col[data-column="${id}"]`)?.style.width ?? "missing";
}

describe("DataTable column widths", () => {
  it("draws a sized column at its width, and the flexible one with none", () => {
    vi.stubGlobal("innerWidth", 1280);
    renderTable({ columns: SIZED });
    expect(width("id")).toBe("64px");
    expect(width("status")).toBe("120px");
    expect(width("title")).toBe("");
  });

  it("resizes from the keyboard, its value the width whichever edge the handle sits on, and remembers it", async () => {
    vi.stubGlobal("innerWidth", 1280);
    renderTable({ columns: SIZED });
    // Status lies after the flexible Title, its handle on its left edge: Right still widens it.
    const status = screen.getByRole("separator", { name: "Resize Status" });
    status.focus();
    await userEvent.keyboard("{ArrowRight}");
    expect(width("status")).toBe("128px");
    expect(status.getAttribute("aria-valuenow")).toBe("128");
    await userEvent.keyboard("{Shift>}{ArrowLeft}{/Shift}");
    expect(width("status")).toBe("96px");
    await userEvent.keyboard("{End}");
    expect(width("status")).toBe("200px");
    await userEvent.keyboard("{Home}");
    expect(width("status")).toBe("80px");
    // ID lies before it, its handle on its right edge.
    screen.getByRole("separator", { name: "Resize ID" }).focus();
    await userEvent.keyboard("{ArrowRight}");
    expect(width("id")).toBe("72px");
    expect(JSON.parse(localStorage.getItem(WIDTHS_KEY) ?? "null")).toEqual({ id: 72, status: 80 });
  });

  it("keeps a resize within the column's bounds", async () => {
    vi.stubGlobal("innerWidth", 1280);
    renderTable({ columns: SIZED });
    screen.getByRole("separator", { name: "Resize Status" }).focus();
    await userEvent.keyboard("{Shift>}{ArrowRight}{ArrowRight}{ArrowRight}{/Shift}");
    expect(width("status")).toBe("200px");
    await userEvent.keyboard("{Shift>}{ArrowLeft}{ArrowLeft}{ArrowLeft}{ArrowLeft}{/Shift}");
    expect(width("status")).toBe("80px");
  });

  it("follows a drag, a finger's as a mouse's", () => {
    vi.stubGlobal("innerWidth", 1280);
    renderTable({ columns: SIZED });
    const handle = screen.getByRole("separator", { name: "Resize ID" });
    // jsdom captures no pointer; only this rendered handle needs the shim.
    handle.setPointerCapture = () => undefined;
    fireEvent.pointerDown(handle, { button: 0, clientX: 100, pointerType: "touch" });
    fireEvent.pointerMove(handle, { clientX: 130, pointerType: "touch" });
    expect(width("id")).toBe("94px");
    // Kept once the finger lifts, not on every move.
    expect(localStorage.getItem(WIDTHS_KEY)).toBeNull();
    fireEvent.pointerUp(handle, { clientX: 130, pointerType: "touch" });
    expect(JSON.parse(localStorage.getItem(WIDTHS_KEY) ?? "null")).toEqual({ id: 94 });
    // Once let go, the pointer moves the edge no more.
    fireEvent.pointerMove(handle, { clientX: 200 });
    expect(width("id")).toBe("94px");
  });

  it("restores and remembers the starting width when a drag returns to its origin", () => {
    vi.stubGlobal("innerWidth", 1280);
    renderTable({ columns: SIZED });
    const handle = screen.getByRole("separator", { name: "Resize ID" });
    handle.setPointerCapture = () => undefined;
    fireEvent.pointerDown(handle, { button: 0, clientX: 100 });
    fireEvent.pointerMove(handle, { clientX: 130 });
    expect(width("id")).toBe("94px");
    fireEvent.pointerMove(handle, { clientX: 100 });
    fireEvent.pointerUp(handle, { clientX: 100 });
    expect(width("id")).toBe("64px");
    expect(JSON.parse(localStorage.getItem(WIDTHS_KEY) ?? "null")).toEqual({ id: 64 });
  });

  it("draws the widths remembered from a last visit", () => {
    vi.stubGlobal("innerWidth", 1280);
    localStorage.setItem(WIDTHS_KEY, JSON.stringify({ status: 150 }));
    renderTable({ columns: SIZED });
    expect(width("status")).toBe("150px");
    expect(width("id")).toBe("64px");
  });

  it("puts one column back on a double-click, and every one from the columns menu", async () => {
    vi.stubGlobal("innerWidth", 1280);
    localStorage.setItem(WIDTHS_KEY, JSON.stringify({ id: 90, status: 150 }));
    renderTable({ columns: SIZED });
    fireEvent.doubleClick(screen.getByRole("separator", { name: "Resize Status" }));
    expect(width("status")).toBe("120px");
    expect(JSON.parse(localStorage.getItem(WIDTHS_KEY) ?? "null")).toEqual({ id: 90 });
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Reset column widths" }));
    expect(width("id")).toBe("64px");
    expect(localStorage.getItem(WIDTHS_KEY)).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    const reset = await screen.findByRole("menuitem", { name: "Reset column widths" });
    expect(reset.getAttribute("aria-disabled")).toBe("true");
  });

  it("keeps the drawn layout when a resize happens in a table too narrow for its columns", async () => {
    vi.stubGlobal("innerWidth", 1280);
    vi.stubGlobal(
      "ResizeObserver",
      class {
        // Called as the browser does, with its entries (none here): the resize handle's tooltip observes too.
        constructor(private readonly cb: (entries: ResizeObserverEntry[]) => void) {}
        observe() {
          this.cb([]);
        }
        unobserve() {}
        disconnect() {}
      },
    );
    // Title's floor (160) leaves 240 px for 64 + 120 + 64 held: drawn narrower, never saved narrower than drawn.
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(400);
    renderTable({ columns: SIZED });
    const before = Number.parseInt(width("status"), 10);
    expect(before).toBeLessThan(120);
    screen.getByRole("separator", { name: "Resize Status" }).focus();
    await userEvent.keyboard("{ArrowRight}");
    const after = Number.parseInt(width("status"), 10);
    expect(after).toBeGreaterThanOrEqual(before);
    expect(JSON.parse(localStorage.getItem(WIDTHS_KEY) ?? "null").status).toBe(after);
  });

  it("on a phone offers no resizing and leaves the widths to the cells", () => {
    vi.stubGlobal("innerWidth", 390);
    localStorage.setItem(WIDTHS_KEY, JSON.stringify({ status: 150 }));
    renderTable({ columns: SIZED });
    expect(screen.queryAllByRole("separator")).toEqual([]);
    expect(width("title")).toBe("");
  });
});

describe("DataTable on a phone, and View's Sort", () => {
  /** The row ids in the order drawn. */
  const order = () =>
    [...document.querySelectorAll("tbody tr[data-row]")].map((r) => r.getAttribute("data-row"));

  it("on a phone says the header row to screen readers only, with no control in it", () => {
    vi.stubGlobal("innerWidth", 390);
    renderTable();
    expect(headers()).toEqual(["Title"]);
    const table = screen.getByRole("table", { name: "Things" });
    expect(table.querySelector("thead")?.className).toBe("sr-only");
    expect(within(table).queryByRole("button")).toBeNull();
  });

  it("at the desk keeps the header row and its sort buttons", () => {
    vi.stubGlobal("innerWidth", 1024);
    renderTable();
    const table = screen.getByRole("table", { name: "Things" });
    expect(table.querySelector("thead")?.className).not.toContain("sr-only");
    expect(within(table).getByRole("button", { name: "Title" })).toBeTruthy();
  });

  it("sorts by a column from the View menu, the second line's ones too, and Default puts the page's order back", async () => {
    vi.stubGlobal("innerWidth", 390);
    render(<Searchable />);
    expect(order()).toEqual(["a", "b"]);
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    expect((await screen.findAllByRole("menuitemradio")).map((r) => r.textContent)).toEqual([
      "Default",
      "Title ascending",
      "Title descending",
      "Status ascending",
      "Status descending",
      "Progress ascending",
      "Progress descending",
    ]);
    expect(
      screen.getByRole("menuitemradio", { name: "Default" }).getAttribute("aria-checked"),
    ).toBe("true");
    await userEvent.click(screen.getByRole("menuitemradio", { name: "Title descending" }));
    expect(order()).toEqual(["b", "a"]);
    // A sort closes the menu, so the list it ordered is in view; the trigger says the order holds.
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    await userEvent.click(screen.getByRole("button", { name: "View, sorted by Title" }));
    await userEvent.click(await screen.findByRole("menuitemradio", { name: "Default" }));
    await waitFor(() => expect(order()).toEqual(["a", "b"]));
    expect(screen.getByRole("button", { name: "View" })).toBeTruthy();
  });

  it("says in a column's own words what its two orders mean, and leaves out a column that sorts from its header only", async () => {
    vi.stubGlobal("innerWidth", 390);
    renderTable({
      columns: COLUMNS.map((c) => {
        if (c.id === "progress") {
          return { ...c, meta: { ...c.meta, sortWords: ["least done first", "most done first"] } };
        }
        return c.id === "status" ? { ...c, meta: { ...c.meta, headerSortOnly: true } } : c;
      }),
    });
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    expect((await screen.findAllByRole("menuitemradio")).map((r) => r.textContent)).toEqual([
      "Default",
      "Title ascending",
      "Title descending",
      "Progress least done first",
      "Progress most done first",
    ]);
  });

  it("leaves out of Sort a column that does not sort", async () => {
    vi.stubGlobal("innerWidth", 390);
    renderTable({
      columns: COLUMNS.map((c) => (c.id === "status" ? { ...c, enableSorting: false } : c)),
    });
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    expect((await screen.findAllByRole("menuitemradio")).map((r) => r.textContent)).toEqual([
      "Default",
      "Title ascending",
      "Title descending",
      "Progress ascending",
      "Progress descending",
    ]);
  });

  it("shows a column's `foldLabel` before its value on the second line, said by the row when it is a function", () => {
    vi.stubGlobal("innerWidth", 390);
    renderTable({
      columns: COLUMNS.map((c) =>
        c.id === "progress"
          ? { ...c, meta: { ...c.meta, foldLabel: (r: Row) => `${r.id} done` } }
          : c,
      ),
    });
    expect(screen.getByRole("link", { name: "Fix the login" }).closest("td")?.textContent).toBe(
      "Fix the loginStatus: workinga done 40%",
    );
  });
});

describe("DataTable's columns menu", () => {
  /** The row's own column and one other: one column to hide at most. */
  function renderTwo(defaultHidden: readonly string[] = []) {
    render(
      <DataTable
        columns={COLUMNS.filter((c) => c.id === "title" || c.id === "status")}
        defaults={{
          hidden: defaultHidden,
        }}
        empty={EMPTY}
        groups={[]}
        label="Things"
        name="things"
        noun={(n) => (n === 1 ? "thing" : "things")}
        onView={() => undefined}
        rowId={(r) => r.id}
        rows={ROWS}
        toolbarOptions={{
          searchLabel: "/ search things",
        }}
        view={VIEW}
      />,
    );
  }

  it("leaves the section out when it would offer one column besides the row's own", async () => {
    vi.stubGlobal("innerWidth", 1024);
    renderTwo();
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    await screen.findAllByRole("menuitemradio");
    expect(screen.queryByRole("menuitemcheckbox")).toBeNull();
    expect(screen.queryByText("Columns")).toBeNull();
  });

  it("offers a lone column the reader cannot see, and keeps it while the menu is open", async () => {
    vi.stubGlobal("innerWidth", 1024);
    renderTwo(["status"]);
    expect(headers()).toEqual(["Title"]);
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    const status = await screen.findByRole("menuitemcheckbox", { name: "Status" });
    expect(status.getAttribute("aria-checked")).toBe("false");
    await userEvent.click(status);
    expect(headers()).toEqual(["Title", "Status"]);
    expect(
      screen.getByRole("menuitemcheckbox", { name: "Status" }).getAttribute("aria-checked"),
    ).toBe("true");
    // Shown again, it is no choice worth the section the next time the menu opens.
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    await screen.findAllByRole("menuitemradio");
    expect(screen.queryByRole("menuitemcheckbox")).toBeNull();
  });
});

describe("useColumnVisibility", () => {
  it("draws again on a resize only when it crosses a breakpoint", () => {
    vi.stubGlobal("innerWidth", 700);
    let draws = 0;
    const { result } = renderHook(() => {
      draws += 1;
      return useColumnVisibility("things", COLUMNS, ROWS);
    });
    const resize = (width: number) =>
      act(() => {
        vi.stubGlobal("innerWidth", width);
        window.dispatchEvent(new Event("resize"));
      });
    const before = draws;
    resize(760);
    expect(draws).toBe(before);
    expect(result.current.narrow).toEqual([]);
    resize(600);
    expect(draws).toBe(before + 1);
    expect(result.current.narrow.map((c) => c.id)).toEqual(["id", "status", "progress"]);
  });
});

/** The test columns with a page's own filter (a tab): `tab` filters the rows but has no filter menu. */
const TABBED: readonly Col<Row>[] = [
  ...COLUMNS,
  { accessorFn: (r) => r.status, filterFn: oneOf, id: "tab", meta: { label: "Tab" } },
];

describe("DataTable filters", () => {
  it("Clear filters from the toolbar keeps a page's own filter on a column with no menu", async () => {
    const onView = vi.fn();
    render(
      <DataTable
        columns={TABBED}
        empty={EMPTY}
        groups={[]}
        label="Things"
        name="things"
        noun={(n) => (n === 1 ? "thing" : "things")}
        onView={onView}
        rowId={(r) => r.id}
        rows={ROWS}
        toolbarOptions={{
          searchLabel: "/ search things",
        }}
        view={{ ...VIEW, filters: { status: ["working"], tab: ["working", "queued"] } }}
      />,
    );
    await userEvent.click(screen.getByRole("button", { name: "Filter, 1 applied" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Clear filters" }));
    expect(onView).toHaveBeenCalledWith({
      ...VIEW,
      filters: { tab: ["working", "queued"] },
    });
  });

  it("says how many rows the filters hide, and Clear filters draws them again", async () => {
    vi.stubGlobal("innerWidth", 1024);
    render(<Searchable initial={{ ...VIEW, filters: { status: ["done"] } }} />);
    expect(screen.queryByRole("table")).toBeNull();
    expect(screen.getByText("2 things are hidden by the filters.")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(
      within(screen.getByRole("table", { name: "Things" })).getByText("Write the docs"),
    ).toBeTruthy();
  });
});

describe("DataTable server search", () => {
  function renderRemote(onView: (view: View) => void) {
    render(
      <DataTable
        columns={COLUMNS.map((c) =>
          c.id === "title" ? { ...c, meta: { ...c.meta, search: true } } : c,
        )}
        empty={EMPTY}
        groups={[]}
        label="Things"
        name="things"
        noun={(n) => (n === 1 ? "thing" : "things")}
        onView={onView}
        remote={{ total: 2 }}
        rowId={(r) => r.id}
        rows={ROWS}
        toolbarOptions={{
          searchLabel: "/ search things",
        }}
        view={VIEW}
      />,
    );
    return screen.getByRole<HTMLInputElement>("textbox", { name: "Search" });
  }

  it("asks the server once typing rests, keeping every key in the field meanwhile", async () => {
    vi.useFakeTimers();
    const onView = vi.fn();
    const search = renderRemote(onView);
    for (const typed of ["a", "ab", "abc"]) {
      fireEvent.change(search, { target: { value: typed } });
      await act(() => vi.advanceTimersByTimeAsync(50));
    }
    expect(search.value).toBe("abc");
    expect(onView).not.toHaveBeenCalled();
    await act(() => vi.advanceTimersByTimeAsync(SETTLE_MS));
    expect(onView).toHaveBeenCalledOnce();
    expect(onView).toHaveBeenCalledWith({ ...VIEW, q: "abc" });
  });

  it("clears on Escape at once, and sends nothing typed before it", async () => {
    vi.useFakeTimers();
    const onView = vi.fn();
    const search = renderRemote(onView);
    fireEvent.change(search, { target: { value: "ab" } });
    fireEvent.keyDown(search, { key: "Escape" });
    expect(search.value).toBe("");
    expect(onView).toHaveBeenCalledWith({ ...VIEW, q: "" });
    await act(() => vi.advanceTimersByTimeAsync(SETTLE_MS * 2));
    expect(onView).toHaveBeenCalledOnce();
  });
});

describe("DataTable search buttons", () => {
  const bar = () => document.querySelector<HTMLElement>("[data-search]");

  it("opens the bar and focuses the field from the magnifier, and closes, empties and lets go from Close search", async () => {
    render(<Searchable />);
    const field = screen.getByRole<HTMLInputElement>("textbox", { name: "Search" });
    // The keyboard's way in as much as the pointer's: a folded field is not drawn, so the magnifier is a tab stop.
    const magnifier = within(bar() as HTMLElement).getByRole("button", { name: "Search" });
    expect(magnifier.tabIndex).toBe(0);
    expect(bar()?.dataset["search"]).toBe("closed");
    fireEvent.click(magnifier);
    expect(bar()?.dataset["search"]).toBe("open");
    expect(document.activeElement).toBe(field);
    fireEvent.change(field, { target: { value: "docs" } });
    expect(screen.queryByText("Fix the login")).toBeNull();
    const close = screen.getByRole("button", { hidden: true, name: "Close search" });
    // Pressing it keeps the field's focus, so the field's blur does not fold the bar under the pointer.
    expect(fireEvent.pointerDown(close)).toBe(false);
    fireEvent.click(close);
    expect(field.value).toBe("");
    expect(bar()?.dataset["search"]).toBe("closed");
    expect(document.activeElement).not.toBe(field);
    expect(screen.getByText("Fix the login")).toBeTruthy();
  });

  it("keeps the bar open on a blur while a search is typed, and folds it on an empty one", () => {
    render(<Searchable />);
    const field = screen.getByRole<HTMLInputElement>("textbox", { name: "Search" });
    fireEvent.focus(field);
    fireEvent.change(field, { target: { value: "docs" } });
    fireEvent.blur(field);
    expect(bar()?.dataset["search"]).toBe("open");
    fireEvent.change(field, { target: { value: "" } });
    fireEvent.blur(field);
    expect(bar()?.dataset["search"]).toBe("closed");
  });

  it("folds an empty search on Escape and hands the focus back to the magnifier", () => {
    render(<Searchable />);
    const magnifier = within(bar() as HTMLElement).getByRole("button", { name: "Search" });
    fireEvent.click(magnifier);
    const field = screen.getByRole<HTMLInputElement>("textbox", { name: "Search" });
    expect(document.activeElement).toBe(field);
    fireEvent.keyDown(field, { key: "Escape" });
    expect(bar()?.dataset["search"]).toBe("closed");
    expect(document.activeElement).toBe(magnifier);
  });
});

describe("DataTable on a phone, selecting", () => {
  /** A selectable table with a bulk bar, and a page tool that steps aside on a phone. */
  function renderSelectable(follow: () => void = () => undefined) {
    const seen = vi.fn();
    render(
      <DataTable
        bulk={(rows) => <span>{rows.length} chosen</span>}
        columns={COLUMNS}
        empty={EMPTY}
        groups={[]}
        label="Things"
        name="things"
        noun={(n) => (n === 1 ? "thing" : "things")}
        onView={() => undefined}
        rowId={(r) => r.id}
        rowOptions={{
          link: (r) => ({ follow, href: `/things/${r.id}` }),
          name: (r) => r.title,
        }}
        rows={ROWS}
        selectable
        toolbarOptions={{
          searchLabel: "/ search things",
          secondaryTools: () => [
            { icon: <svg aria-hidden="true" />, id: "seen", label: "Mark 2 seen", onSelect: seen },
          ],
        }}
        view={VIEW}
      />,
    );
    return seen;
  }

  it("says the header row to screen readers only, selection included, and starts selecting from View", async () => {
    vi.stubGlobal("innerWidth", 390);
    renderSelectable();
    const table = screen.getByRole("table", { name: "Things" });
    expect(table.querySelector("thead")?.className).toBe("sr-only");
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Select all 2" }));
    expect(screen.getByRole("toolbar", { name: "Selection" }).textContent).toContain("2 chosen");
  });

  it("tabs directly to the first row checkbox, never to the clipped phone header", async () => {
    vi.stubGlobal("innerWidth", 390);
    renderSelectable();
    const table = screen.getByRole("table", { name: "Things" });
    table.tabIndex = -1;
    table.focus();
    await userEvent.tab();
    expect(document.activeElement).toBe(
      within(table).getByRole("checkbox", { name: "Select Fix the login" }),
    );
  });

  it("offers Select all N in the selection bar once a row is chosen, until every row is", async () => {
    vi.stubGlobal("innerWidth", 390);
    renderSelectable();
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Fix the login" }));
    const bar = screen.getByRole("toolbar", { name: "Selection" });
    expect(bar.textContent).toContain("1 chosen");
    await userEvent.click(within(bar).getByRole("button", { name: "Select all 2" }));
    expect(bar.textContent).toContain("2 chosen");
    expect(within(bar).queryByRole("button", { name: "Select all 2" })).toBeNull();
  });

  it("ticks the row from a tap anywhere in its checkbox cell, without following the row's link", async () => {
    vi.stubGlobal("innerWidth", 390);
    const follow = vi.fn();
    renderSelectable(follow);
    const cell = screen.getByRole("checkbox", { name: "Select Write the docs" }).closest("td");
    if (cell === null) throw new Error("no selection cell");
    await userEvent.click(cell);
    expect(
      screen.getByRole("checkbox", { name: "Select Write the docs" }).getAttribute("aria-checked"),
    ).toBe("true");
    expect(follow).not.toHaveBeenCalled();
    await userEvent.click(cell);
    expect(
      screen.getByRole("checkbox", { name: "Select Write the docs" }).getAttribute("aria-checked"),
    ).toBe("false");
  });

  it("moves a secondary tool into View on a phone, and draws it as a button at the desk", async () => {
    vi.stubGlobal("innerWidth", 390);
    stubMatchMedia(true);
    const seen = renderSelectable();
    expect(screen.queryByRole("button", { name: "Mark 2 seen" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: /Mark 2 seen/u }));
    expect(seen).toHaveBeenCalledTimes(1);
    cleanup();
    vi.stubGlobal("innerWidth", 1280);
    stubMatchMedia(false);
    const deskSeen = renderSelectable();
    await userEvent.click(screen.getByRole("button", { name: "Mark 2 seen" }));
    expect(deskSeen).toHaveBeenCalledTimes(1);
  });
});

describe("DataTable grouped by a column", () => {
  const statusCells = () =>
    [...document.querySelectorAll("tbody tr[data-row] td:nth-child(3)")].map(
      (td) => td.textContent,
    );

  function renderGrouped(keep: boolean) {
    render(
      <DataTable
        columns={COLUMNS.map((c) =>
          c.id === "status" && keep ? { ...c, meta: { ...c.meta, keepWhenGrouped: true } } : c,
        )}
        empty={EMPTY}
        groups={[{ id: "status", label: "Status" }]}
        label="Things"
        name="things"
        noun={(n) => (n === 1 ? "thing" : "things")}
        onView={() => undefined}
        rowId={(r) => r.id}
        rows={ROWS}
        toolbarOptions={{
          searchLabel: "/ search things",
        }}
        view={{ ...VIEW, group: "status" }}
      />,
    );
  }

  it("draws nothing in the grouped column's cells, the group row saying the value", () => {
    vi.stubGlobal("innerWidth", 1024);
    renderGrouped(false);
    expect(statusCells()).toEqual(["", ""]);
    expect(screen.getByRole("button", { name: /working/u })).toBeTruthy();
  });

  it("keeps a grouped column's cell when its column says more than the group's value", () => {
    vi.stubGlobal("innerWidth", 1024);
    renderGrouped(true);
    expect(statusCells()).toEqual(["working", "queued"]);
  });

  it("leaves a grouped column out of a phone's second line", () => {
    vi.stubGlobal("innerWidth", 390);
    renderGrouped(false);
    expect(document.querySelector("tbody tr[data-row] td")?.textContent).toBe(
      "Fix the loginProgress: 40%",
    );
  });
});

describe("DataTable's fold label", () => {
  it("names the column to a screen reader only when a label function answers empty", () => {
    vi.stubGlobal("innerWidth", 390);
    render(
      <DataTable
        columns={COLUMNS.map((c) =>
          c.id === "progress"
            ? { ...c, meta: { ...c.meta, foldLabel: (r: Row) => (r.id === "a" ? "" : "so far") } }
            : c,
        )}
        empty={EMPTY}
        groups={[]}
        label="Things"
        name="things"
        noun={(n) => (n === 1 ? "thing" : "things")}
        onView={() => undefined}
        rowId={(r) => r.id}
        rowOptions={{
          link: (r) => ({ follow: () => undefined, href: `/things/${r.id}` }),
        }}
        rows={[{ ...ROWS[0], progress: 40 } as Row]}
        toolbarOptions={{
          searchLabel: "/ search things",
        }}
        view={VIEW}
      />,
    );
    expect(screen.getByRole("link", { name: "Fix the login" }).closest("td")?.textContent).toBe(
      "Fix the loginStatus: workingProgress: 40%",
    );
  });
});

describe("DataTable's `filterInView`", () => {
  function renderFiltering(filterInView: boolean) {
    render(
      <DataTable
        columns={COLUMNS}
        empty={EMPTY}
        groups={[]}
        label="Things"
        name="things"
        noun={(n) => (n === 1 ? "thing" : "things")}
        onView={() => undefined}
        rowId={(r) => r.id}
        rows={ROWS}
        toolbarOptions={{
          filterInView: filterInView,
          searchLabel: "/ search things",
        }}
        view={VIEW}
      />,
    );
  }

  it("moves a phone's Filter button into a submenu of View", async () => {
    vi.stubGlobal("innerWidth", 390);
    stubMatchMedia(true);
    renderFiltering(true);
    expect(screen.queryByRole("button", { name: "Filter" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: /Filter/u }));
    expect(await screen.findByRole("menuitemcheckbox", { name: /working/u })).toBeTruthy();
  });

  it("keeps the Filter button at the desk, and on a phone when the page does not ask", () => {
    vi.stubGlobal("innerWidth", 1280);
    stubMatchMedia(false);
    renderFiltering(true);
    expect(screen.getByRole("button", { name: "Filter" })).toBeTruthy();
    cleanup();
    vi.stubGlobal("innerWidth", 390);
    stubMatchMedia(true);
    renderFiltering(false);
    expect(screen.getByRole("button", { name: "Filter" })).toBeTruthy();
  });

  it("on a phone says over the rows which filters hold and how many rows they leave, and clears them in one tap", async () => {
    vi.stubGlobal("innerWidth", 390);
    stubMatchMedia(true);
    render(<Searchable filterInView initial={{ ...VIEW, filters: { status: ["working"] } }} />);
    expect(document.querySelectorAll("tbody tr[data-row]")).toHaveLength(1);
    const line = screen.getByRole("button", { name: "Clear filters" }).parentElement;
    expect(line?.textContent).toBe("Filtered: working· 1 of 2");
    await userEvent.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(document.querySelectorAll("tbody tr[data-row]")).toHaveLength(2);
    expect(screen.queryByRole("button", { name: "Clear filters" })).toBeNull();
  });

  it("draws no filtered line at the desk, where the filter's chip says it", () => {
    vi.stubGlobal("innerWidth", 1280);
    stubMatchMedia(false);
    render(<Searchable filterInView initial={{ ...VIEW, filters: { status: ["working"] } }} />);
    expect(screen.getByRole("button", { name: "Remove the Status filter" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Clear filters" })).toBeNull();
  });
});

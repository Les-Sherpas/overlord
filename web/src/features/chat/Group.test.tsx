import type { ToolGroup } from "@overlord/core/chat/fold";
import { IrcNamesContext } from "@overlord/core/chat/ircNames";
import { OpenRowsContext, openRows } from "@overlord/core/chat/openRows";
import { render, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { Group } from "./Group";

/** Every thinking row drawn, in order: a redraw of the group draws its rows again. */
const drawn = vi.hoisted((): string[] => []);

vi.mock("./Thinking", () => ({
  Thinking: ({ text }: { readonly text: string }) => {
    drawn.push(text);
    return <p>{text}</p>;
  },
}));

const AT = 1_700_000_000_000;
const ROWS: ToolGroup["rows"] = [
  { at: AT, key: "t1", kind: "thinking", text: "first" },
  { at: AT + 1_000, key: "t2", kind: "thinking", text: "second" },
];
const GROUP: ToolGroup = {
  calls: 0,
  failed: 0,
  from: AT,
  key: "g1",
  kind: "group",
  live: false,
  messaged: [],
  rows: ROWS,
  thoughts: 2,
  to: AT + 2_000,
  tools: [],
};
/** The group drawn under the transcript's open rows: open as the Details switch (`details`) says. */
function shown(group: ToolGroup, rows = openRows(true)) {
  return (
    <OpenRowsContext.Provider value={rows}>
      <Group group={group} />
    </OpenRowsContext.Provider>
  );
}

/** How many rows a redraw from `GROUP`, open, to `next` drew. */
function redrawn(next: Partial<ToolGroup>): number {
  const rows = openRows(true);
  const { rerender } = render(shown(GROUP, rows));
  drawn.length = 0;
  rerender(shown({ ...GROUP, ...next }, rows));
  return drawn.length;
}

/** The group's line once redrawn from `GROUP` to `next`, and the trigger. */
function line(next: Partial<ToolGroup>): HTMLElement {
  const rows = openRows(true);
  const { container, rerender } = render(shown(GROUP, rows));
  rerender(shown({ ...GROUP, ...next }, rows));
  return within(container).getByRole("button");
}

describe("a folded group of thinking and tool calls", () => {
  it("does not redraw for a new group object holding the same rows and line", () => {
    expect(redrawn({ rows: [...ROWS] })).toBe(0);
    expect(line({ rows: [...ROWS] }).textContent).toMatch(/^Worked for 2s/u);
  });

  it("redraws its rows when a row changes or goes", () => {
    const [first, second] = ROWS;
    if (first === undefined || second === undefined) {
      throw new Error("two rows");
    }
    expect(redrawn({ rows: [first, { ...second }] })).toBe(2);
    expect(redrawn({ rows: [first] })).toBe(1);
  });

  it("redraws its line when its times or its liveness change", () => {
    expect(line({ from: AT - 1_000 }).textContent).toMatch(/^Worked for 3s/u);
    expect(line({ to: AT + 4_000 }).textContent).toMatch(/^Worked for 4s/u);
    expect(line({ live: true }).textContent).toMatch(/^Working/u);
  });

  it("leads with what it did when it has no time to give, never a bare Worked", () => {
    expect(line({ to: AT + 400 }).textContent).toMatch(/^Thought/u);
    expect(line({ from: null, to: null }).textContent).not.toMatch(/Worked/u);
  });

  it("names the agent it messaged, by the session its pid is, not a `write` call", () => {
    const { container } = render(
      <IrcNamesContext.Provider value={{ pids: new Map([[75372, "Lead"]]), self: "Ann" }}>
        <Group
          group={{ ...GROUP, calls: 1, messaged: [{ count: 1, to: { pid: 75372 } }], thoughts: 0 }}
        />
      </IrcNamesContext.Provider>,
    );
    expect(within(container).getByRole("button").textContent).toMatch(
      /Worked for 2s.*Messaged Lead/u,
    );
    expect(container.textContent).not.toMatch(/write/u);
  });

  it("names an agent it messaged by name with that name", () => {
    const { container } = render(
      <Group
        group={{
          ...GROUP,
          calls: 1,
          messaged: [{ count: 2, to: { name: "ReviewOverlord52" } }],
          thoughts: 0,
        }}
      />,
    );
    expect(within(container).getByRole("button").textContent).toMatch(
      /Messaged ReviewOverlord52 ×2/u,
    );
  });

  it("draws its rows only while open, and opens and folds on a click under its own key", async () => {
    drawn.length = 0;
    const user = userEvent.setup();
    const rows = openRows(false);
    const { container } = render(shown(GROUP, rows));
    const trigger = within(container).getByRole("button");
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    expect(drawn).not.toContain("first");
    await user.click(trigger);
    expect(rows.get("g1")).toBe(true);
    expect(trigger.getAttribute("aria-expanded")).toBe("true");
    expect(drawn).toContain("first");
    await user.click(trigger);
    expect(rows.get("g1")).toBe(false);
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
  });
});

import type { Todo } from "@overlord/api/client/types.gen";
import { zTodo } from "@overlord/api/client/zod.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { TodoAge } from "./TodoAge";

/** Local noon on 10 June 2026, so a day either side never crosses midnight whatever the timezone. */
const NOW = new Date(2026, 5, 10, 12).getTime();
const HOUR_S = 3600;
const DAY_S = 24 * HOUR_S;
const NOW_S = NOW / 1000;

const OPEN: Todo = {
  ...zTodo.parse(fixture.todos[0]),
  cited_ts: NOW_S - 3 * DAY_S,
  commitment: "made",
};

describe("TodoAge", () => {
  it("puts an open commitment's deadline before its request's age", () => {
    const { container } = render(
      <TodoAge now={NOW} todo={{ ...OPEN, due_ts: NOW_S + DAY_S }} verb />,
    );
    expect(container.textContent).toBe("due tomorrowyou said 3d ago");
  });

  it("marks an overdue commitment as a badge of its own and leaves the age out without `verb`", async () => {
    render(<TodoAge now={NOW} todo={{ ...OPEN, due_ts: NOW_S - 2 * DAY_S }} />);
    const badge = screen.getByText("overdue 2d");
    await userEvent.hover(badge);
    expect((await screen.findByRole("tooltip")).textContent).toMatch(/^Due /u);
    expect(screen.queryByText(/ago/u)).toBeNull();
  });
});

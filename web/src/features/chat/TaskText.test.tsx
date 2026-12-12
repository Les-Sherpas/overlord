import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Message } from "./Message";

/** A user's message sent with a `$` reference, drawn on a page of `project` with the Sessions route to link to. */
function renderSent(text: string): void {
  const root = createRootRoute();
  const page = createRoute({
    component: () => (
      <Message
        session="Lead"
        entry={{ at: 1000, id: "e1", key: "user:1000", role: "user", text, ts: null }}
      />
    ),
    getParentRoute: () => root,
    path: "/",
  });
  const tasks = createRoute({ getParentRoute: () => root, path: "/tasks" });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/?project=%2Fp"] }),
    routeTree: root.addChildren([page, tasks]),
  });
  render(<RouterProvider router={router} />);
}

describe("a sent message's task references", () => {
  it("draws each as a chip, the title and the id, linking the task's panel on the Tasks page", async () => {
    renderSent("why is [task C · docs-sweep · Sweep the README] late?");
    const chip = await screen.findByRole("link", { name: /Sweep the README\s*#C/u });
    const href = new URL(chip.getAttribute("href") ?? "", "http://x");
    expect(href.pathname).toBe("/tasks");
    expect(Object.fromEntries(href.searchParams)).toEqual({ project: "/p", task: "docs-sweep" });
    expect(screen.queryByText(/\[task/u)).toBeNull();
    expect(screen.getByText(/why is/u).textContent).toBe("why is Sweep the README #C late?");
  });
});

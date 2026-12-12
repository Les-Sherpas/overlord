/**
 * The root moves focus to the page's heading on a navigation, never on the first paint: also under StrictMode, whose
 * replayed Effects a development build runs. The `-` prefix keeps this file out of the route tree.
 */
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { render, screen, waitFor } from "@testing-library/react";
import { StrictMode } from "react";
import { describe, expect, it } from "vitest";
import { Route as root } from "./__root";

const tree = root.addChildren([
  createRoute({ component: () => <h1>First</h1>, getParentRoute: () => root, path: "/first" }),
  createRoute({ component: () => <h1>Second</h1>, getParentRoute: () => root, path: "/second" }),
]);

describe("the root's focus on navigation", () => {
  it("leaves the first paint's focus alone under StrictMode, and focuses the heading after a navigation", async () => {
    const queryClient = new QueryClient();
    const router = createRouter({
      context: { queryClient },
      history: createMemoryHistory({ initialEntries: ["/first"] }),
      routeTree: tree,
    });
    await router.load();
    render(
      <StrictMode>
        <QueryClientProvider client={queryClient}>
          <RouterProvider router={router} />
        </QueryClientProvider>
      </StrictMode>,
    );
    const first = await screen.findByRole("heading", { name: "First" });
    expect(document.activeElement).not.toBe(first);

    // The history, not `navigate`: the test's own tree is not the app's registered route type.
    router.history.push("/second");
    const second = await screen.findByRole("heading", { name: "Second" });
    await waitFor(() => expect(document.activeElement).toBe(second));
  });
});

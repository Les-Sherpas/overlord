import { serve } from "@overlord/api/testing/fakeOverlordd";
import snapshotFixture from "@overlord/api/testing/fixtures/snapshot.json";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { LiveLensFrame } from "./LiveLensFrame";

function mount(read: () => unknown) {
  serve({
    "GET /api/lenses/deploys": read,
    "GET /api/snapshot": () => snapshotFixture,
  });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <LiveLensFrame host="pin" id="deploys" project="/w" />
    </QueryClientProvider>,
  );
}

describe("a pinned lens", () => {
  it("reports a failed read and recovers in place when retried", async () => {
    let failed = true;
    mount(() =>
      failed
        ? Response.json({ error: "server unavailable" }, { status: 503 })
        : {
            actions: [],
            created_ts: 1,
            html: "<p>Ready to deploy</p>",
            id: "deploys",
            placement: "chat",
            question: null,
            script: null,
            session: "Ann",
            set_by: "Ann",
            set_ts: 1,
            template: null,
            title: "Deploys",
          },
    );
    expect((await screen.findByRole("alert")).textContent).toContain("Could not load the lens");
    expect(screen.queryByText("Lens removed")).toBeNull();
    failed = false;
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByTitle("Deploys")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("says the lens was removed on 404 without offering retry", async () => {
    mount(() => Response.json({ error: "no such lens" }, { status: 404 }));
    expect(await screen.findByText("Lens removed")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  });
});

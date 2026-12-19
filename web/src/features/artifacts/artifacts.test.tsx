import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { View } from "@overlord/core/table/view";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { ARTIFACTS_VIEW, ArtifactsPage } from "./ArtifactsPage";
import { ENTRIES, NOW } from "./fixtures";

afterEach(cleanup);

function Harness({ initial, entries = ENTRIES }: { initial?: View; entries?: typeof ENTRIES }) {
  const [view, setView] = useState(initial ?? ARTIFACTS_VIEW);
  return (
    <ArtifactsPage
      artifactHref={(id) => `/artifacts?artifact=${id}`}
      entries={entries}
      error={null}
      hrefOf={() => "#"}
      now={NOW}
      onView={setView}
      open={vi.fn()}
      project="/test/workspace"
      retry={vi.fn()}
      snapshot={snapshotOf(fixture)}
      view={view}
    />
  );
}

function draw(props: Parameters<typeof Harness>[0] = {}) {
  window.localStorage.clear();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SidebarProvider>
        <Harness {...props} />
      </SidebarProvider>
    </QueryClientProvider>,
  );
}

/** The titles of the table's rows, top to bottom. */
function titles(): string[] {
  const table = screen.getByRole("table", { name: "Artifacts" });
  return within(table)
    .getAllByRole("row")
    .slice(1)
    .map((r) => r.querySelector("span.font-medium")?.textContent ?? "");
}

describe("the Artifacts page", () => {
  it("lists every kind, newest first, naming the kind to a screen reader", () => {
    draw();
    expect(titles()).toEqual(ENTRIES.map((e) => e.title));
    expect(screen.getAllByText("Report:")).toHaveLength(2);
    expect(screen.getByText("acme/app#412")).toBeTruthy();
  });

  it("narrows to the kinds its Kind filter names", () => {
    draw({ initial: { ...ARTIFACTS_VIEW, filters: { kind: ["report"] } } });
    expect(titles()).toEqual(["Sign-in rework: what changed and why", "Rate limits: research"]);
  });

  it("filters by ticket, the main session's own under the empty value", () => {
    draw({ initial: { ...ARTIFACTS_VIEW, filters: { ticket: [""] } } });
    expect(titles()).toEqual(["How a session reaches the shell"]);
  });

  it("says nothing was published when there is no artifact", () => {
    draw({ entries: [] });
    expect(screen.getByText("No artifacts yet")).toBeTruthy();
  });
});

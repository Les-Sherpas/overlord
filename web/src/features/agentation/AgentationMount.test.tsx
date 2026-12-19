import { snapshotQuery } from "@overlord/api/snapshot";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AgentationMount } from "./AgentationMount";

vi.mock("agentation", () => ({
  Agentation: ({ endpoint }: { endpoint: string }) => (
    <div data-endpoint={endpoint} data-testid="agentation-toolbar" />
  ),
}));

afterEach(cleanup);

function mount(sections: Record<string, boolean>) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Number.POSITIVE_INFINITY } },
  });
  client.setQueryData(
    snapshotQuery("/perso/overlord").queryKey,
    snapshotOf({ ...fixture, sections: { ...fixture.sections, ...sections } }),
  );
  return render(
    <QueryClientProvider client={client}>
      <AgentationMount project="/perso/overlord" />
    </QueryClientProvider>,
  );
}

describe("the agentation mount", () => {
  it("mounts nothing while the flag is off", () => {
    const view = mount({});
    expect(view.container.innerHTML).toBe("");
    expect(screen.queryByTestId("agentation-toolbar")).toBeNull();
  });

  it("mounts the toolbar once, on the workspace's proxy, when the flag is on", async () => {
    mount({ agentation: true });
    const toolbar = await screen.findByTestId("agentation-toolbar");
    expect(screen.getAllByTestId("agentation-toolbar")).toHaveLength(1);
    expect(toolbar.getAttribute("data-endpoint")).toBe(
      `${location.origin}/agentation/%2Fperso%2Foverlord`,
    );
  });
});

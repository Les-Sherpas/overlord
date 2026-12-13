import type { ProcessEntry, ProcessesView } from "@overlord/api/client/types.gen";
import { processesQuery } from "@overlord/api/processes/query";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderHook } from "@testing-library/react";
import type { ReactNode } from "react";
import { beforeEach, describe, expect, it } from "vitest";
import { lastNotice, posted } from "@/test/notices";
import { useCancelProcess, useForceProcess, useUntrackProcess } from "./verbs";

const PROJECT = "/test/workspace";
const entry: ProcessEntry = {
  command: "cargo test --workspace",
  cwd: "/test/workspace",
  footprint: null,
  id: "p-7",
  load: "heavy",
  loadBy: null,
  position: 0,
  running: true,
  service: false,
  session: "Ann",
  since: 1_800_000_000,
  ticket: null,
  untrackedBy: null,
  workspace: "/test/workspace",
};

const AXIS = {
  builds: 0,
  left: 9000,
  measured: null,
  other: 0,
  reserve: 1000,
  sessions: 0,
  total: 10_000,
};
const QUEUE: ProcessesView = {
  cpu: AXIS,
  enabled: true,
  entries: [],
  held: null,
  ram: AXIS,
  sessions: 0,
  source: "declared",
};

let client: QueryClient;
let calls: Call[];
let refused: string | null;

beforeEach(() => {
  refused = null;
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  client.setQueryData(processesQuery(PROJECT).queryKey, QUEUE);
  const answer = ({ params }: { params: Readonly<Record<string, string>> }) =>
    refused === null
      ? { ...entry, id: params.id ?? "" }
      : Response.json({ error: refused }, { status: 409 });
  calls = serve({
    "POST /api/processes/:id/cancel": answer,
    "POST /api/processes/:id/force": answer,
    "POST /api/processes/:id/untrack": answer,
  });
});

function verb(use: (project: string) => (entry: ProcessEntry) => Promise<void>) {
  const wrapper = ({ children }: { readonly children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  return renderHook(() => use(PROJECT), { wrapper }).result.current;
}

const stale = () => client.getQueryState(processesQuery(PROJECT).queryKey)?.isInvalidated;

describe("the verbs on a queue entry", () => {
  it.each([
    ["kills a running one", useCancelProcess, "cancel", "Killed"],
    ["runs now", useForceProcess, "force", "Running"],
    ["stops counting", useUntrackProcess, "untrack", "Stopped counting"],
  ] as const)(
    "%s the entry, says so with its command, and reads the queue again",
    async (_, use, path, said) => {
      await verb(use)(entry);
      expect(calls.map((c) => [c.method, c.path, c.query])).toEqual([
        ["POST", `/api/processes/p-7/${path}`, { project: PROJECT }],
      ]);
      expect(lastNotice()).toMatchObject({
        body: "cargo test --workspace",
        kind: "success",
        mono: true,
        title: said,
      });
      expect(posted()).toHaveLength(1);
      expect(stale()).toBe(true);
    },
  );

  it("says a queued entry was removed from the queue, not killed", async () => {
    await verb(useCancelProcess)({ ...entry, position: 1, running: false });
    expect(lastNotice()).toMatchObject({ title: "Removed from queue" });
  });

  it.each([
    [useCancelProcess, "Couldn't stop it"],
    [useForceProcess, "Couldn't run it"],
    [useUntrackProcess, "Couldn't stop counting it"],
  ] as const)(
    "says why overlordd refused (%#), and still reads the queue again",
    async (use, failed) => {
      refused = "the process already ended";
      await verb(use)(entry);
      expect(lastNotice()).toMatchObject({
        body: "the process already ended",
        kind: "error",
        title: failed,
      });
      expect(posted()).toHaveLength(1);
      expect(stale()).toBe(true);
    },
  );
});

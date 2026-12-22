import type { ProcessEntry, ProcessesView } from "@overlord/api/client/types.gen";
import { processesQuery } from "@overlord/api/processes/query";
import { type Call, notFound, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { act, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { beforeEach, describe, expect, it } from "vitest";
import { PopUp } from "@/features/notify/PopUp";
import { lastNotice, posted } from "@/test/notices";
import { RowActions } from "./RowActions";
import {
  useCancelProcess,
  useForceProcess,
  useRemoveQueuedProcess,
  useUntrackProcess,
} from "./verbs";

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
    "POST /api/processes/:id/remove-queued": () =>
      refused === null ? { ok: true } : Response.json({ error: refused }, { status: 409 }),
    "GET /api/processes": () => ({ ...QUEUE, entries: [entry] }),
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

function Row() {
  const current = useQuery(processesQuery(PROJECT)).data?.entries[0];
  const cancel = useCancelProcess(PROJECT);
  const force = useForceProcess(PROJECT);
  const removeQueued = useRemoveQueuedProcess(PROJECT);
  const untrack = useUntrackProcess(PROJECT);
  return current === undefined ? null : (
    <>
      <span>{current.running ? "Running now" : "Queued now"}</span>
      <RowActions actions={{ cancel, force, removeQueued, untrack }} entry={current} />
    </>
  );
}

describe("the verbs on a queue entry", () => {
  it("only requests queued removal when the process starts before confirmation", async () => {
    const queued = { ...entry, command: "cargo test", position: 1, running: false };
    const query = processesQuery(PROJECT);
    client.setQueryData(query.queryKey, { ...QUEUE, entries: [queued] });
    refused = "the process is no longer queued";

    render(
      <QueryClientProvider client={client}>
        <Row />
        <PopUp />
      </QueryClientProvider>,
    );
    await userEvent.click(screen.getByRole("button", { name: "Actions for cargo test" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Remove from queue" }));
    await screen.findByRole("alertdialog", { name: "Take it out of the queue?" });

    act(() => {
      client.setQueryData(query.queryKey, { ...QUEUE, entries: [entry] });
    });
    await screen.findByText("Running now");
    const dialog = screen.getByRole("alertdialog", { name: "Take it out of the queue?" });
    expect(within(dialog).getByText("cargo test")).toBeTruthy();
    await userEvent.click(within(dialog).getByRole("button", { name: "Remove from queue" }));

    await waitFor(() => expect(calls).toHaveLength(2));
    expect(calls.map((call) => [call.method, call.path, call.query])).toEqual([
      ["POST", "/api/processes/p-7/remove-queued", { project: PROJECT }],
      ["GET", "/api/processes", { project: PROJECT }],
    ]);
    const toast = await screen.findByRole("alert");
    expect(within(toast).getByText("Couldn't remove it from the queue")).toBeTruthy();
    expect(within(toast).getByText("the process is no longer queued")).toBeTruthy();
    expect(posted()).toHaveLength(1);
  });

  it.each([
    ["kills a running one", useCancelProcess, { target: entry, path: "cancel" }, "Killed"],
    [
      "stops a service",
      useCancelProcess,
      { target: { ...entry, running: false, service: true }, path: "cancel" },
      "Stopped service",
    ],
    [
      "removes a queued one",
      useRemoveQueuedProcess,
      { target: { ...entry, running: false, position: 1 }, path: "remove-queued" },
      "Removed from queue",
    ],
    ["runs now", useForceProcess, { target: entry, path: "force" }, "Running"],
    ["stops counting", useUntrackProcess, { target: entry, path: "untrack" }, "Stopped counting"],
  ] as const)(
    "%s the entry, says so with its command, and reads the queue again",
    async (_, use, { target, path }, said) => {
      await verb(use)(target);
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

  it("does not fall back to cancel when the daemon has no queued removal route", async () => {
    calls = serve({
      "POST /api/processes/:id/cancel": () => entry,
      "POST /api/processes/:id/remove-queued": notFound,
    });
    await verb(useRemoveQueuedProcess)({ ...entry, position: 1, running: false });
    expect(calls.map((call) => [call.method, call.path])).toEqual([
      ["POST", "/api/processes/p-7/remove-queued"],
    ]);
    expect(lastNotice()).toMatchObject({
      kind: "error",
      title: "Couldn't remove it from the queue",
    });
    expect(stale()).toBe(true);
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

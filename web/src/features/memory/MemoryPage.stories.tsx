import type { MemoryRow, MemoryPage as Page } from "@overlord/api/client/types.gen";
import { memoryQuery } from "@overlord/api/memory/query";
import { NO_VOCAB } from "@overlord/api/vocab";
import type { MemoryFilter } from "@overlord/core/memory/routeSearch";
import type { Meta, StoryObj } from "@storybook/react-vite";
import type { QueryClient } from "@tanstack/react-query";
import { type ComponentProps, useState } from "react";
import { expect, fn, userEvent, within } from "storybook/test";
import { NEVER_ANSWERED, NOW, withPage } from "../../../.storybook/app";
import { MemoryPage } from "./MemoryPage";

const PROJECT = "/test/workspace";
const NOW_S = Math.floor(NOW / 1000);

function row(over: Partial<MemoryRow> & Pick<MemoryRow, "id" | "source">): MemoryRow {
  return {
    deletable: over.source === "retain",
    lexical: null,
    rank: null,
    reference: `${over.source}#${over.id}`,
    rerank: null,
    rrf: null,
    score: null,
    subject: null,
    tags: [],
    text: `${over.source} text`,
    ts: NOW_S - 3600,
    undeletableReason:
      over.source === "retain"
        ? null
        : "Indexed from its own record: the next index pass would write it again.",
    vector: null,
    ...over,
  };
}

const LONG =
  "The login redirect loops because the session guard runs before the cookie parse: the guard sees no session, " +
  "sends the user to /login, and the login page, seeing the stale cookie, sends them back. Moving the guard after " +
  "the parse fixes it; a test now pins the loop. The same order matters for the API middleware, which parses the " +
  "bearer token first and only then checks the session, so it never had the bug. Keep the two in step if either moves.";

const ROWS: MemoryRow[] = [
  row({
    id: 41,
    source: "retain",
    reference: "retain#41",
    text: "Ann prefers squash merges for release branches; never rebase them.",
    ts: NOW_S - 300,
  }),
  row({
    id: 40,
    source: "subject",
    reference: "ticket#fix-login/summary",
    subject: "fix-login",
    text: LONG,
    ts: NOW_S - 2400,
  }),
  row({
    id: 39,
    source: "note",
    reference: "note#2026-11-26-standup",
    text: "Stand-up: the cache bust ships after the asset pipeline lands; Bob owns the rollback plan.",
    ts: NOW_S - 86_400,
  }),
  row({
    id: 38,
    source: "pin",
    reference: "pin#merge-policy",
    text: "Merge policy: auto-merge only green pull requests with one approval; admin merges ask first.",
    ts: NOW_S - 3 * 86_400,
  }),
  row({
    id: 37,
    source: "session",
    reference: "session#Bob/2026-11-20T14:02:11Z/turn-12",
    text: "Bob: the flaky end-to-end login test fails only under parallel runs; it shares a port with the fake API.",
    ts: NOW_S - 7 * 86_400,
  }),
  row({
    id: 36,
    source: "retain",
    reference: "retain#36",
    text: "The staging database resets every Sunday at 03:00 UTC; don't schedule long migrations across it.",
    ts: NOW_S - 20 * 86_400,
  }),
];

function list(rows: MemoryRow[], over: Partial<Page> = {}): Page {
  return {
    backend: "local",
    docs: 1284,
    query: "",
    reason: null,
    rerank: null,
    rows,
    total: rows.length,
    vector: null,
    ...over,
  };
}

const HITS: MemoryRow[] = [
  {
    ...ROWS[1],
    lexical: { rank: 1, score: 7.41 },
    rank: 1,
    rerank: 0.91,
    rrf: 0.0325,
    score: 0.9112,
    vector: { rank: 2, score: 0.83 },
  } as MemoryRow,
  {
    ...ROWS[4],
    lexical: { rank: 2, score: 5.02 },
    rank: 2,
    rerank: 0.64,
    rrf: 0.0318,
    score: 0.6407,
    vector: { rank: 1, score: 0.86 },
  } as MemoryRow,
  {
    ...ROWS[0],
    lexical: null,
    rank: 3,
    rerank: 0.12,
    rrf: 0.0156,
    score: 0.1203,
    vector: { rank: 4, score: 0.61 },
  } as MemoryRow,
];

const NO_FILTER: MemoryFilter = { range: "any", searched: "", sources: [] };

/** The page over a filter it holds as the route would: a change goes to `onFilter` and back in as the filter. */
function Held({ filter, onFilter, ...rest }: ComponentProps<typeof MemoryPage>) {
  const [held, setHeld] = useState(filter);
  return (
    <MemoryPage
      {...rest}
      filter={held}
      onFilter={(next) => {
        setHeld(next);
        onFilter(next);
      }}
    />
  );
}

const meta = {
  args: {
    filter: NO_FILTER,
    hrefOf: () => "#",
    onFilter: fn(),
    open: fn(),
    project: PROJECT,
    vocab: NO_VOCAB,
  },
  component: MemoryPage,
  decorators: [withPage],
  render: (args) => <Held {...args} />,
  parameters: {
    api: { "GET /api/memory": list(ROWS) },
    docs: { story: { inline: false, height: "48rem" } },
    layout: "fullscreen",
  },
  title: "Features/Memory/MemoryPage",
} satisfies Meta<typeof MemoryPage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Newest first: retained rows (deletable), a ticket summary cut with Show all, a note, a pin, a transcript turn. */
export const Default: Story = {};

/** A search's hits, each with the scores that ranked it; the meaning ranking was skipped. */
export const Search: Story = {
  parameters: {
    api: {
      "GET /api/memory": list(HITS, {
        query: "login loop",
        total: 3,
        vector: "skipped: the embedding model is still loading",
      }),
    },
  },
};

/** Filters that match nothing. */
export const NoRows: Story = {
  parameters: { api: { "GET /api/memory": list([], { total: 0 }) } },
};

/** Memory is off: the page says so and points to Settings. */
export const Off: Story = {
  parameters: {
    api: {
      "GET /api/memory": list([], {
        backend: "off",
        docs: 0,
        reason:
          "memory.backend is off for this workspace: nothing is indexed or recalled. Set it to local or hindsight to use memory",
        total: 0,
      }),
    },
  },
};

/** Memory lives in Hindsight: rows are not listed here. */
export const Hindsight: Story = {
  parameters: {
    api: {
      "GET /api/memory": list([], {
        backend: "hindsight",
        docs: 0,
        reason:
          "memory.backend is hindsight: the memory lives in the remote Hindsight bank, which this page can neither list nor search. Set it to local to browse the local index",
        total: 0,
      }),
    },
  },
};

/** The read failed. */
export const ReadFailed: Story = {
  parameters: {
    api: {
      "GET /api/memory": {
        body: { error: "the memory index is locked by a reindex" },
        status: 503,
      },
    },
  },
};

/** The first read has not answered yet. */
export const Loading: Story = {
  parameters: { api: { "GET /api/memory": NEVER_ANSWERED } },
};

/** A long listing, cut at its first page: the count says so and Show 20 more reads the next. */
export const MoreRows: Story = {
  parameters: { api: { "GET /api/memory": list(ROWS, { total: 1284 }) } },
};

/** A retained row's delete goes through: the dialog closes and "Row deleted" is announced. */
export const DeleteSucceeds: Story = {
  parameters: {
    api: { "GET /api/memory": list(ROWS), "POST /api/memory/41/delete": { id: 41 } },
  },
};

/** The route opened with filters: the count line names them, Clear filters is one tap, the pressed chips are scrolled in. */
export const Filtered: Story = {
  args: { filter: { range: "week", searched: "", sources: ["retain", "pin"] } },
  parameters: { api: { "GET /api/memory": list(ROWS.slice(0, 2), { docs: 1284, total: 2 }) } },
};

/** The filters match nothing: Clear filters is offered. */
export const FilteredEmpty: Story = {
  parameters: { api: { "GET /api/memory": list([], { total: 0 }) } },
  play: async ({ canvasElement }) => {
    await userEvent.click(await within(canvasElement).findByRole("button", { name: "Retained" }));
    await expect(
      await within(canvasElement).findByRole("button", { name: "Clear filters" }),
    ).toBeTruthy();
  },
};

/** A new read is under way with the old rows still up and readable: busy, "Searching…" and a spinner in the count line. */
export const Refetching: Story = {
  parameters: {
    api: { "GET /api/memory": NEVER_ANSWERED },
    seed: (queryClient: QueryClient) =>
      queryClient.setQueryData(memoryQuery(PROJECT, { q: "", since: null, sources: [] }).queryKey, {
        pageParams: [0],
        pages: [list(ROWS)],
      }),
  },
};

/** A transcript turn with a long reference: it wraps on a phone, where a task link would replace it. */
export const LongReference: Story = {
  parameters: {
    api: {
      "GET /api/memory": list([
        row({
          id: 52,
          reference: "session#Bob-the-builder/2026-11-20T14:02:11Z/turn-12/tool-result-3",
          source: "session",
          text: "Bob: the flaky end-to-end login test fails only under parallel runs.",
        }),
      ]),
    },
  },
};

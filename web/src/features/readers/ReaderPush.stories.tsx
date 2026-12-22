import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { askEntryId } from "@overlord/core/dock/readers";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { type ReactNode, useEffect, useState } from "react";
import { expect, waitFor } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { Kbd } from "@/components/atoms/Kbd";
import { Dialog, DialogContent, DialogTitle, DialogTrigger } from "@/components/molecules/Dialog";
import { DockFrame } from "@/features/dock/Dock";
import { useDockReaders } from "@/features/dock/DockProvider";
import { FloatingWork, WorkSlot } from "@/features/notify/WorkSlot";
import { TAB_ASKS } from "@/features/questions/fixtures";
import { DOCK_API, withDock } from "../../../.storybook/dock";
import { type ReaderEntry, ReaderPush } from "./ReaderPush";

/** A synthetic entry: the names are the design mock's, never real ones. */
type DemoEntry = ReaderEntry & {
  readonly who: string;
  readonly ticket: string;
  readonly age: string;
  readonly title: string;
  readonly detail: string;
  readonly stale?: boolean;
};

const WHO = ["Ivo-3a91", "Bob-7c2e", "Dee-4f21", "Cy-0b17", "main session"] as const;
const TICKETS = ["search-reindex", "billing-v2", "dashboard-v3", "backup-restore"] as const;
const TITLES = [
  "Which rollout plan for the search re-index?",
  "Merge billing-v2 now, or wait for tonight's nightly run?",
  "Keep the old dashboard route for one more release?",
  "Triage 7 flaky tests before the re-index merges",
  "Approve the new invoice layout?",
] as const;

function demoEntry(index: number, group: "asks" | "approvals"): DemoEntry {
  const who = WHO[index % WHO.length] as string;
  const ticket = TICKETS[index % TICKETS.length] as string;
  const title =
    group === "asks"
      ? (TITLES[index % TITLES.length] as string)
      : "Run a command with sudo on studio-mini";
  return {
    age: `${index + 2}m`,
    detail: `Row ${index + 1} stands in for the tab's own content: forms, cards and approvals arrive from the tab.`,
    filterText: `${who} ${ticket} ${title}`.toLowerCase(),
    group,
    id: `${group === "asks" ? "ask" : "user"}:${index + 1}`,
    stale: index === 2,
    ticket,
    title,
    who,
  };
}

const SIX: readonly DemoEntry[] = [
  ...Array.from({ length: 5 }, (_, i) => demoEntry(i, "asks")),
  demoEntry(5, "approvals"),
];
const MANY: readonly DemoEntry[] = [
  ...Array.from({ length: 52 }, (_, i) => demoEntry(i, "asks")),
  ...Array.from({ length: 6 }, (_, i) => demoEntry(i + 52, "approvals")),
];

const GROUPS = [
  { heading: "ASKS", key: "asks" },
  { heading: "APPROVALS", key: "approvals" },
] as const;

/** The reader a demo entry gets: a stale one has no primary button, on purpose. */
function Demo({
  entries,
  openAt,
  gone,
}: {
  entries: readonly DemoEntry[];
  openAt: string | null;
  gone: string | null;
}) {
  const readers = useDockReaders();
  const [live, setLive] = useState(entries);
  // biome-ignore lint/correctness/useExhaustiveDependencies: once, as the dock opens its tab; the story never re-opens it.
  useEffect(() => {
    readers.open("questions", openAt);
    // Once: the story opens its tab as the dock would.
  }, []);
  useEffect(() => {
    if (gone === null) {
      return;
    }
    const timer = setTimeout(() => setLive(entries.filter((e) => e.id !== gone)), 800);
    return () => clearTimeout(timer);
  }, [gone, entries]);
  const asks = live.filter((e) => e.group === "asks").length;
  return (
    <ReaderPush<DemoEntry>
      entries={live}
      goneText={(entry) => (
        <>
          <b>Answered elsewhere 12 s ago.</b> Nothing you entered here was sent. “{entry.title}”
        </>
      )}
      groups={GROUPS}
      headline={`${asks} asks · ${live.length - asks} approvals`}
      noun="Question"
      renderReader={(entry, controls) => ({
        actions: controls.gone ? (
          <Button data-reader-primary onClick={controls.advance}>
            Next question <Kbd>↓</Kbd>
          </Button>
        ) : (
          <>
            {entry.stale === true ? null : (
              <Button data-reader-primary onClick={controls.advance}>
                Send <Kbd>⌘↵</Kbd>
              </Button>
            )}
            <Button onClick={controls.back} variant="outline">
              Decline
            </Button>
          </>
        ),
        body: (
          <p className="max-w-[68ch] font-sans text-sm text-pretty">
            {entry.stale === true
              ? `Asked 1 day 3 hours ago. ${entry.who} may have moved on since. `
              : ""}
            {entry.detail}
          </p>
        ),
        heading: entry.title,
        hint: <>Your answer reaches the main session</>,
        meta: (
          <>
            <b className="font-medium text-foreground">{entry.who}</b>
            <span>· {entry.ticket}</span>
            <span>· asked {entry.age} ago</span>
          </>
        ),
      })}
      renderRow={(entry) => (
        <div className="flex flex-col gap-0.5">
          <div className="flex items-baseline justify-between gap-2 text-xs text-muted-foreground">
            <span className="truncate">
              {entry.who} · {entry.ticket}
            </span>
            <span className="tabular-nums">{entry.age}</span>
          </div>
          <p className="line-clamp-2 font-sans text-sm">{entry.title}</p>
        </div>
      )}
      tab="questions"
      title="Questions"
    />
  );
}

/** The dock's column for a story: 600px at 1440, 576px at 1024, the sheet's whole width on a phone. */
function Column({ width, children }: { width: number | "full"; children: ReactNode }) {
  return (
    <div
      className="flex h-[52rem] max-w-full flex-col border bg-sidebar"
      style={{ width: width === "full" ? "100%" : width }}
    >
      {children}
    </div>
  );
}

type Args = {
  readonly entries: readonly DemoEntry[];
  readonly openAt: string | null;
  readonly gone: string | null;
  readonly width: number | "full";
};

const meta = {
  args: { entries: SIX, gone: null, openAt: null, width: 600 },
  decorators: [withDock],
  parameters: { api: DOCK_API, layout: "fullscreen" },
  render: ({ entries, openAt, gone, width }) => (
    <Column width={width}>
      <Demo entries={entries} gone={gone} openAt={openAt} />
    </Column>
  ),
  title: "Organisms/Readers/ReaderPush",
} satisfies Meta<Args>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The list at 1440: group heads with their counts, the cursor on the first row. */
export const List: Story = {};

/** The list at 1024, where the sidebar has folded to its rail and the dock is 576px. */
export const ListNarrow: Story = { args: { width: 576 } };

/** The list on a phone: the dock's sheet carries the same push. */
export const ListPhone: Story = {
  args: { width: "full" },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

/** The list, dark. */
export const ListDark: Story = { globals: { theme: "dark" } };

/** 58 entries: the Filter field appears (`/` focuses it) and the group heads stick. */
export const ListMany: Story = { args: { entries: MANY } };

/** The reader of the second ask: head row, "2 of 6", ↑ ↓, the pinned action bar. */
export const Reader: Story = { args: { openAt: "ask:2" } };

/** The reader at 1024. */
export const ReaderNarrow: Story = { args: { openAt: "ask:2", width: 576 } };

/** The reader on a phone. */
export const ReaderPhone: Story = {
  args: { openAt: "ask:2", width: "full" },
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

/** The reader, dark. */
export const ReaderDark: Story = { args: { openAt: "ask:2" }, globals: { theme: "dark" } };

/** A stale ask: no primary button in the action bar, on purpose. */
export const ReaderStale: Story = { args: { openAt: "ask:3" } };

/** The open entry is answered elsewhere after a moment: the status banner, then "Next question ↓". */
export const ReaderResolvedElsewhere: Story = { args: { gone: "ask:2", openAt: "ask:2" } };

/** Nothing waits: the empty state, with the button that leaves the tab. */
export const Empty: Story = { args: { entries: [] } };

/** Nothing waits, dark. */
export const EmptyDark: Story = { args: { entries: [] }, globals: { theme: "dark" } };

/** Push: a row opens its reader, sliding in from the right as the list recedes and dims; Escape plays it back, the row tinted. */
export const PushAndBack: Story = {
  play: async ({ canvas, userEvent }) => {
    await userEvent.click(await canvas.findByRole("button", { name: /search re-index/u }));
    await canvas.findByRole("region");
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(canvas.queryByRole("region")).toBeNull());
  },
};

/** ↓ and ↑ in the reader: the next entry rises from below (the previous drops from above), and "N of M" rolls. */
export const StepThrough: Story = {
  args: { openAt: "ask:2" },
  play: async ({ canvas, userEvent }) => {
    await canvas.findByRole("region");
    await userEvent.keyboard("{ArrowDown}");
    await userEvent.keyboard("{ArrowDown}");
    await userEvent.keyboard("{ArrowUp}");
    await waitFor(() =>
      expect(canvas.getByRole("heading", { level: 2 }).textContent).toBe(TITLES[2]),
    );
  },
};

function OpenDockQuestion() {
  const { open } = useDockReaders();
  // biome-ignore lint/correctness/useExhaustiveDependencies: open once, like entering from the page header.
  useEffect(() => open("questions", askEntryId(21)), []);
  return null;
}

const DOCK_QUESTIONS_API = {
  ...DOCK_API,
  "GET /api/approvals": { approvals: [] },
  "GET /api/node-approvals": { approvals: [] },
  "GET /api/snapshot": { ...fixture, asks: TAB_ASKS },
  "POST /api/asks/21/answer": () =>
    Response.json({ error: "This synthetic answer was deliberately refused." }, { status: 400 }),
};

function DockQuestionStory({ phone = false }: { readonly phone?: boolean }) {
  return (
    <div className={`flex h-[52rem] max-w-full flex-col ${phone ? "w-[390px]" : "w-full"}`}>
      <OpenDockQuestion />
      <DockFrame>
        <section aria-label="Workspace composer" className="min-w-0 flex-1">
          <p>Workspace page</p>
          <WorkSlot />
        </section>
      </DockFrame>
      <FloatingWork />
    </div>
  );
}

/** The live keyboard map and modal Undo in the real mobile dock portal. */
export const ReaderInDockSheet: Story = {
  parameters: { api: DOCK_QUESTIONS_API },
  render: () => <DockQuestionStory phone />,
};

/** A desktop column leaves Undo on the page rather than moving the composer's work surface. */
export const ReaderInDockColumn: Story = {
  parameters: { api: DOCK_QUESTIONS_API },
  render: () => <DockQuestionStory />,
};

/** A stale full form keeps its explicit Send but shows no keyboard shortcut. */
export const ReaderInDockStaleForm: Story = {
  parameters: {
    api: {
      ...DOCK_QUESTIONS_API,
      "GET /api/snapshot": {
        ...fixture,
        asks: TAB_ASKS.map((ask) =>
          ask.id === 21
            ? { ...ask, created: new Date(Date.now() - 27 * 3_600_000).toISOString() }
            : ask,
        ),
      },
    },
  },
  render: () => <DockQuestionStory />,
};

/** A separate modal in front of an open reader must keep the reader's send shortcut out. */
export const ReaderBehindDialog: Story = {
  args: { openAt: "ask:2" },
  render: ({ entries, openAt, gone, width }) => (
    <Column width={width}>
      <Dialog>
        <DialogTrigger render={<Button type="button" />}>Show another dialog</DialogTrigger>
        <DialogContent>
          <DialogTitle>Separate action</DialogTitle>
          <label>
            Note
            <input name="overlay-note" />
          </label>
        </DialogContent>
      </Dialog>
      <Demo entries={entries} gone={gone} openAt={openAt} />
    </Column>
  ),
};

/** A row answered elsewhere fades out of the list and the rows below close up. */
export const RowResolves: Story = { args: { gone: "ask:2" } };

/** The last row answered elsewhere: the list fades out and the empty state fades in. */
export const LastRowResolves: Story = { args: { entries: SIX.slice(0, 1), gone: "ask:1" } };

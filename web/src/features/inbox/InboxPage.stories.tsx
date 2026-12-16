import type { Snapshot, TodoCounts, TodoListed } from "@overlord/api/client/types.gen";
import { zTodos } from "@overlord/api/client/zod.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import many from "@overlord/api/testing/fixtures/todos-150.json";
import { followup, OWN_COMMITMENT } from "@overlord/api/testing/followups";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { todosCounts, todosPage } from "@overlord/api/testing/todos";
import { TODOS_PAGE } from "@overlord/api/todos";
import { INBOX_VIEW, NEEDS_REPLY_VIEW } from "@overlord/core/inbox/view";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { expect, fn, screen, userEvent, waitFor, within } from "storybook/test";
import { withPage } from "../../../.storybook/app";
import { withDock, withDockFrame } from "../../../.storybook/dock";
import { InboxPage } from "./InboxPage";

const NOW = 1_800_000_020_000;
const SNAPSHOT: Snapshot = snapshotOf(fixture);
const FEW: readonly TodoListed[] = zTodos.parse(fixture.todos);
const MANY: readonly TodoListed[] = zTodos.parse(many);

/** The page with its view held in state, as the route holds it in the URL, and one page of the server's answer. */
function Page({
  items,
  error,
  open = null,
  total,
  counts,
  page = 1,
  initial = INBOX_VIEW,
}: {
  readonly initial?: typeof INBOX_VIEW;
  readonly items: readonly TodoListed[];
  readonly error: string | null;
  readonly open?: string | null;
  readonly total: number;
  readonly counts: TodoCounts | undefined;
  readonly page?: number;
}) {
  const [view, setView] = useState(initial);
  const [shown, show] = useState<string | null>(open);
  return (
    <InboxPage
      hrefOf={() => "#"}
      now={NOW}
      onView={setView}
      open={fn()}
      panel={{ hrefOf: (id) => `/messages?todo=${id}`, show, shown }}
      project="/test/workspace"
      snapshot={SNAPSHOT}
      todos={{
        counts,
        error,
        paging: { loading: false, onPage: fn(), onSize: fn(), page, size: TODOS_PAGE },
        rows: items,
        total,
      }}
      view={view}
    />
  );
}

const MANY_PAGE = todosPage(MANY, { band: "needs,hand,later" });
const THIRD_PAGE = todosPage(MANY, { band: "needs,hand,later", offset: String(2 * TODOS_PAGE) });

const meta = {
  args: {
    counts: MANY_PAGE.counts,
    error: null,
    items: MANY_PAGE.items,
    total: MANY_PAGE.total,
  },
  component: Page,
  decorators: [withPage],
  parameters: { layout: "fullscreen" },
  title: "Features/Inbox/InboxPage",
} satisfies Meta<typeof Page>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The first page of the actionable todos out of 150: the filters as buttons, the closed ones counted as hidden, the pager under the table. */
export const Default: Story = {};

/** The same page in the dark theme: each row's `⋯` at its right end, always drawn. */
export const Dark: Story = { globals: { theme: "dark" } };

/** On a phone in the dark theme: each row's actions in its `⋯` menu. */
export const OnAPhoneDark: Story = {
  globals: { theme: "dark", viewport: { value: "mobile1" } },
};

/** Opens the first row's `⋯` menu, and its Postpone windows when `windows`. */
async function openMenu(canvasElement: HTMLElement, windows: boolean) {
  const [trigger] = await within(canvasElement).findAllByRole("button", { name: /^Actions for /u });
  if (trigger === undefined) throw new Error("no row");
  await userEvent.click(trigger);
  const postpone = await screen.findByRole("menuitem", { name: "Postpone" });
  if (windows) {
    await userEvent.click(postpone);
    const week = await screen.findByRole("menuitem", { name: "For 1 week" });
    // The windows fade in.
    await waitFor(() => expect(week).toBeVisible());
  }
}

/** A row's menu open: Actions (Hand off, Postpone), then Done in green, Cancelled in red, Stale and Noise. */
export const RowMenu: Story = { play: ({ canvasElement }) => openMenu(canvasElement, false) };

/** The row's menu in the dark theme. */
export const RowMenuDark: Story = { ...RowMenu, globals: { theme: "dark" } };

/** Postpone's windows open beside the row's menu. */
export const RowMenuPostpone: Story = {
  play: ({ canvasElement }) => openMenu(canvasElement, true),
};

/** Postpone's windows in the dark theme. */
export const RowMenuPostponeDark: Story = { ...RowMenuPostpone, globals: { theme: "dark" } };

/** Opens the first row's `kind` picker (Priority or State) and waits for its options. */
async function openPicker(canvasElement: HTMLElement, kind: "Priority" | "State") {
  const [trigger] = await within(canvasElement).findAllByRole("button", {
    name: new RegExp(`^${kind} of `, "u"),
  });
  if (trigger === undefined) throw new Error("no row");
  await userEvent.click(trigger);
  const menu = await screen.findByRole("menu");
  await waitFor(() => expect(menu).toBeVisible());
}

/** A row's Priority open in place: every level with its mark, the current one checked. */
export const PriorityMenu: Story = {
  play: ({ canvasElement }) => openPicker(canvasElement, "Priority"),
};

/** The Priority picker in the dark theme. */
export const PriorityMenuDark: Story = { ...PriorityMenu, globals: { theme: "dark" } };

/** On a phone the Priority picker opens as a sheet from the bottom edge. */
export const PriorityMenuOnAPhone: Story = {
  ...PriorityMenu,
  globals: { viewport: { value: "mobile1" } },
};

/** A row's State open in place: Not started and In progress, then the marks that close a todo. */
export const StateMenu: Story = {
  play: ({ canvasElement }) => openPicker(canvasElement, "State"),
};

/** The State picker in the dark theme. */
export const StateMenuDark: Story = { ...StateMenu, globals: { theme: "dark" } };

/** On a phone the State picker opens as a sheet from the bottom edge. */
export const StateMenuOnAPhone: Story = {
  ...StateMenu,
  globals: { viewport: { value: "mobile1" } },
};

/** The side panel's actions in the dark theme: the same groups as buttons, Hand off the main one. */
export const TodoOpenDark: Story = {
  decorators: [withDockFrame, withDock],
  args: { counts: todosCounts(FEW), items: FEW, open: "F", total: FEW.length },
  globals: { theme: "dark" },
};

/** Two rows chosen: the selection bar's groups, labelled. */
export const Selection: Story = {
  play: async ({ canvasElement }) => {
    const boxes = await within(canvasElement).findAllByRole("checkbox", {
      name: /^Select (?!all)/u,
    });
    for (const box of boxes.slice(0, 2)) await userEvent.click(box);
    await expect(await screen.findByRole("toolbar", { name: "Selection" })).toBeVisible();
  },
};

/** The selection bar in the dark theme. */
export const SelectionDark: Story = { ...Selection, globals: { theme: "dark" } };

/** On a phone: the selection bar's Done and Postpone, labelled, with the rest in More. */
export const SelectionOnAPhone: Story = {
  ...Selection,
  globals: { viewport: { value: "mobile1" } },
};

/** A page in the middle of the list: the pager's current page among its neighbours, First and Previous live. */
export const ThirdPage: Story = {
  args: { items: THIRD_PAGE.items, page: 3 },
};

/** On a phone: the filters scroll sideways, the pager keeps its steps and says the page as `1 / 3`. */
export const OnAPhone: Story = {
  globals: { viewport: { value: "mobile1" } },
};

/** In the shell's padded page scroller: the pager sticks flush with the scroller's bottom edge, no margin under it. */
export const InTheScroller: Story = { decorators: [withDockFrame, withDock] };

/** The scroller on a phone: the pager still meets its bottom edge. */
export const InTheScrollerOnAPhone: Story = {
  ...InTheScroller,
  globals: { viewport: { value: "mobile1" } },
};

/** A todo open as a tab of the right dock (on a phone, in its sheet). */
export const TodoOpen: Story = {
  decorators: [withDockFrame, withDock],
  args: { counts: todosCounts(FEW), items: FEW, open: "F", total: FEW.length },
};

/** The message a commitment rests on: the user's own, three days before the page's now; the scout recorded it 4m ago. */
const SAID = NOW / 1000 - 3 * 86_400;
const SAID_DAY = new Date(SAID * 1000).toISOString().slice(0, 10);
const MADE: TodoListed = {
  ...(FEW[0] as TodoListed),
  channel: "whatsapp",
  cited_ts: SAID,
  commitment: "made",
  created_ts: NOW / 1000 - 240,
  due_ts: SAID + 3600,
  followups: [
    followup({
      ...OWN_COMMITMENT,
      commitment: {
        ask: "Buy the mattress (single bed, suited to an 8-year-old)",
        deadline: "aujourd'hui",
        due: SAID_DAY,
        language: "fr",
        origin: "made",
        to: "Dana",
      },
      target: { ...OWN_COMMITMENT.target, msg_ts: SAID },
    }),
  ],
  id: "M1",
  note: "committed",
  source: "whatsapp:3EB0AAAAAAAAAAAA0002 (Kim Dana)",
  sources: [],
  state: "in_progress",
  text: "The user wrote to Dana Kim: « Je vais acheter le matelas aujourd'hui ». She replied it should be a single bed, chosen for an 8-year-old.",
  title: "Buy the mattress (single bed, suited to an 8-year-old)",
};
const WITH_MADE: readonly TodoListed[] = [MADE, ...FEW];

/**
 * A commitment the user made themself, open: its age is when they said it (`you said 3d ago`, its date, time and channel on
 * hover), never when the scout recorded it; its deadline is the resolved day (`by 12 Jan`), never the message's word;
 * no stray `committed` line under its text.
 */
export const MadeCommitmentOpen: Story = {
  decorators: [withDockFrame, withDock],
  args: { counts: todosCounts(WITH_MADE), items: WITH_MADE, open: "M1", total: WITH_MADE.length },
};

export const MadeCommitmentOpenDark: Story = { ...MadeCommitmentOpen, globals: { theme: "dark" } };

export const MadeCommitmentOpenOnAPhone: Story = {
  ...MadeCommitmentOpen,
  globals: { viewport: { value: "mobile1" } },
};

/** The fixture snapshot's own few todos, every one drawn. */
export const Few: Story = {
  args: { counts: todosCounts(FEW), items: FEW, total: FEW.length },
};

/** No todo at all: the page says how one gets here, with New todo… under it. */
export const Empty: Story = {
  args: { counts: todosCounts([]), items: [], total: 0 },
};

/** Every todo closed: nothing to act on, and the count says how many the default hides. */
export const NothingToActOn: Story = {
  args: {
    counts: todosCounts(FEW.map((t) => ({ ...t, band: "closed" as const }))),
    items: [],
    total: 0,
  },
};

/** The todos could not be read: the page says why. */
export const ReadFailed: Story = {
  args: { counts: undefined, error: "overlordd answered 503: unavailable", items: [], total: 0 },
};

/**
 * Rows as they come in real life: Committed badges, a French title and sender with accents and a long unbroken word, a
 * long excerpt, and a todo with no text at all, which keeps its row as tall as the others.
 */
const VARIED: readonly TodoListed[] = MANY.slice(0, 12).map((t, i) => {
  if (i === 1) {
    return {
      ...t,
      commitment: "asked",
      text: "Hélène Lefèvre — Pouvez-vous confirmer la réservation de la salle des fêtes pour la répétition générale du spectacle de fin d'année, avec le traiteur et la sonorisation ?",
      title:
        "Réservation de la salle des fêtes pour l'anticonstitutionnellement-longue répétition générale",
    };
  }
  // A todo waiting on the owner's answer and one whose agent failed: the glance's info and destructive rows.
  if (i === 2) {
    return { ...t, band: "needs", state: "ask" };
  }
  if (i === 4) {
    return { ...t, band: "needs", state: "error" };
  }
  if (i === 3) {
    return { ...t, commitment: "made", text: "" };
  }
  if (i === 5) {
    return {
      ...t,
      commitment: "made",
      text: "OpenRouter Support (2026-11-22) says an attacker accessed request logs for a subset of accounts between Nov 18 and Nov 21; rotate every key that was live then and review the usage graph for spikes.",
    };
  }
  return t;
});

/** Committed badges, accents, a long word, a long excerpt and an empty one: every row two lines, none taller. */
export const Varied: Story = {
  args: { counts: todosCounts(VARIED), items: VARIED, total: VARIED.length },
};

/** The varied rows in the dark theme. */
export const VariedDark: Story = { ...Varied, globals: { theme: "dark" } };

/** The varied rows on a phone: title, excerpt, then the row's facts. */
export const VariedOnAPhone: Story = { ...Varied, globals: { viewport: { value: "mobile1" } } };

/** A todo open in the dock beside the varied rows: the narrowed table keeps every cell inside its column. */
export const VariedPanelOpen: Story = {
  decorators: [withDockFrame, withDock],
  args: { ...Varied.args, open: VARIED[1]?.id ?? null },
};

/** The panel open beside the varied rows, in the dark theme. */
export const VariedPanelOpenDark: Story = { ...VariedPanelOpen, globals: { theme: "dark" } };

const REPLY_PAGE = todosPage(MANY, {
  band: "needs,hand,later",
  source: "slack,gmail-work,gmail-perso,whatsapp,imessage",
});

/** The Needs reply chip on: the inbound messages waiting on a reply, grouped by where each stands on it, the chip tinted. */
export const NeedsReply: Story = {
  args: { counts: REPLY_PAGE.counts, items: REPLY_PAGE.items, total: REPLY_PAGE.total },
  render: (args) => <Page {...args} initial={NEEDS_REPLY_VIEW} />,
};

/** Needs reply in the dark theme on a phone. */
export const NeedsReplyOnAPhoneDark: Story = {
  ...NeedsReply,
  globals: { theme: "dark", viewport: { value: "mobile1" } },
};

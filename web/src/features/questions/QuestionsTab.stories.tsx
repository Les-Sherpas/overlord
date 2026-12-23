import type { Snapshot } from "@overlord/api/client/types.gen";
import { snapshotQuery } from "@overlord/api/snapshot";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { askEntryId, userApprovalEntryId } from "@overlord/core/dock/readers";
import type { Decorator, Meta, StoryObj } from "@storybook/react-vite";
import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { Button } from "@/components/atoms/Button";
import { Sidebar } from "@/components/organisms/Sidebar";
import { useDockReaders } from "@/features/dock/DockProvider";
import { FloatingWork } from "@/features/notify/WorkSlot";
import { ShellLayout } from "@/features/shell/ShellLayout";
import { DOCK_API, STORY_PROJECT, withDock } from "../../../.storybook/dock";
import { BREW, DONE_Q, MERGE, manyAsks, questionAsk, TAB_ASKS, VALUE_Q } from "./fixtures";
import { QuestionsButton } from "./QuestionsButton";
import { QuestionsTab } from "./QuestionsTab";

/** The tab opened at `item`'s reader, or at the list: what the head's ? button and a row's link do. */
function OpenAt({ item }: { readonly item: string | null }) {
  const readers = useDockReaders();
  // biome-ignore lint/correctness/useExhaustiveDependencies: opens once, when the story mounts
  useEffect(() => readers.open("questions", item), []);
  return null;
}

/** Answers `entry` elsewhere once the story has drawn: it leaves the snapshot while its reader is open. */
function ResolveElsewhere({ id }: { readonly id: number }) {
  const client = useQueryClient();
  useEffect(() => {
    const timer = setTimeout(() => {
      client.setQueryData(snapshotQuery(STORY_PROJECT).queryKey, (was: Snapshot | undefined) =>
        was === undefined ? was : { ...was, asks: was.asks.filter((a) => a.id !== id) },
      );
    }, 600);
    return () => clearTimeout(timer);
  }, [client, id]);
  return null;
}

/** The dock's reading column at a window width, as the dock draws it there (a full-width sheet on a phone). */
const BOXES = {
  desk: "h-[900px] w-[600px]",
  phone: "h-[844px] w-[390px]",
  small: "h-[768px] w-[576px]",
} as const;

const withBox: Decorator = (Story, { parameters }) =>
  parameters.host === "dock" ? (
    <Story />
  ) : (
    <div
      className={`flex flex-col border bg-sidebar ${BOXES[(parameters.box as keyof typeof BOXES | undefined) ?? "desk"]}`}
    >
      <OpenAt item={(parameters.item as string | null | undefined) ?? null} />
      {typeof parameters.resolve === "number" ? <ResolveElsewhere id={parameters.resolve} /> : null}
      <Story />
    </div>
  );

const world = (asks: readonly unknown[], approvals: readonly unknown[] = [MERGE, BREW]) => ({
  ...DOCK_API,
  "GET /api/approvals": { approvals: approvals.filter((a) => a === MERGE) },
  "GET /api/node-approvals": { approvals: approvals.filter((a) => a === BREW) },
  "GET /api/snapshot": { ...fixture, asks },
});

const meta = {
  component: QuestionsTab,
  decorators: [withBox, withDock],
  parameters: { api: world(TAB_ASKS) },
  title: "Organisms/Questions/QuestionsTab",
} satisfies Meta<typeof QuestionsTab>;

export default meta;
type Story = StoryObj<typeof meta>;

function readerHost(direct: boolean): Story {
  const value = questionAsk(VALUE_Q, 41);
  const asks = direct
    ? [value]
    : [value, questionAsk(DONE_Q, 42, { created: new Date().toISOString() })];
  const snapshot = snapshotOf({ ...fixture, asks });
  return {
    parameters: {
      api: world(asks, []),
      dock: { folded: direct },
      host: "dock",
      layout: "fullscreen",
      seed: (client: QueryClient) =>
        client.setQueryData(snapshotQuery(STORY_PROJECT).queryKey, snapshot),
    },
    render: function ValueReaderHost() {
      const readers = useDockReaders();
      return (
        <>
          <ShellLayout rail={<Sidebar collapsible="icon" />}>
            {direct ? (
              <Button onClick={() => readers.open("questions", askEntryId(value.id))}>
                Open value question
              </Button>
            ) : (
              <QuestionsButton />
            )}
          </ShellLayout>
          <FloatingWork />
        </>
      );
    },
  };
}

/** The production shell opening straight to a loaded value question from outside a folded dock. */
export const OpenValueReader: Story = readerHost(true);

/** Switches the open Dashboard dock to Questions, then opens and answers two loaded questions in order. */
export const OpenReaderFromList: Story = readerHost(false);

/** Asks, the main session's first, then approvals: a fresh go or short choice is answered in its row, the rest opens. */
export const List: Story = {};

/** The list in the dark. */
export const ListDark: Story = { globals: { theme: "dark" } };

/** At 1024 the sidebar is folded and the reading column is 576px. */
export const ListSmall: Story = { parameters: { box: "small" } };

/** On a phone the dock's sheet carries the same list at 390px, with 44px targets. */
export const ListPhone: Story = { parameters: { box: "phone" } };

/** The list in the dark on a phone. */
export const ListPhoneDark: Story = { globals: { theme: "dark" }, parameters: { box: "phone" } };

/** An urgent form: the reason in a danger box on top, the table whole, Send pinned and primary. */
export const ReaderUrgent: Story = { parameters: { item: askEntryId(21) } };

/** The same in the dark. */
export const ReaderUrgentDark: Story = {
  globals: { theme: "dark" },
  parameters: { item: askEntryId(21) },
};

/** At 1024 and on a phone the table's cells wrap and the bar's hint is hidden. */
export const ReaderUrgentSmall: Story = {
  parameters: { box: "small", item: askEntryId(21) },
};

/** The same reader on a phone. */
export const ReaderUrgentPhone: Story = {
  parameters: { box: "phone", item: askEntryId(21) },
};

/** A go question: what a yes sets going, how it is undone, Go and Not now in the card, a note and Dismiss. */
export const ReaderGo: Story = { parameters: { item: askEntryId(25) } };

/** The go question in the dark. */
export const ReaderGoDark: Story = {
  globals: { theme: "dark" },
  parameters: { item: askEntryId(25) },
};

/** The go question on a phone. */
export const ReaderGoPhone: Story = { parameters: { box: "phone", item: askEntryId(25) } };

/** A choice: one row per option with its reason, the recommended one preselected and marked. */
export const ReaderChoice: Story = { parameters: { item: askEntryId(31) } };

/** The choice in the dark. */
export const ReaderChoiceDark: Story = {
  globals: { theme: "dark" },
  parameters: { item: askEntryId(31) },
};

/** The choice on a phone. */
export const ReaderChoicePhone: Story = { parameters: { box: "phone", item: askEntryId(31) } };

/** Three decisions, each its own group with its recommended option chosen; Send waits for all of them. */
export const ReaderMulti: Story = { parameters: { item: askEntryId(32) } };

/** The multi question in the dark. */
export const ReaderMultiDark: Story = {
  globals: { theme: "dark" },
  parameters: { item: askEntryId(32) },
};

/** The multi question on a phone. */
export const ReaderMultiPhone: Story = { parameters: { box: "phone", item: askEntryId(32) } };

/** A draft: where it goes and as whom, the editable text, its attachments, Send and Hold. */
export const ReaderDraft: Story = { parameters: { item: askEntryId(33) } };

/** The draft in the dark. */
export const ReaderDraftDark: Story = {
  globals: { theme: "dark" },
  parameters: { item: askEntryId(33) },
};

/** The draft on a phone. */
export const ReaderDraftPhone: Story = { parameters: { box: "phone", item: askEntryId(33) } };

/** A booldeck: neutral cards, "3 of 7 answered" over a bar, ← No and Yes → on each card. */
export const ReaderTriage: Story = { parameters: { item: askEntryId(24) } };

/** A triage in the dark. */
export const ReaderTriageDark: Story = {
  globals: { theme: "dark" },
  parameters: { item: askEntryId(24) },
};

/** A stale ask: the warn box, and no primary button in the bar on purpose. */
export const ReaderStale: Story = { parameters: { item: askEntryId(23) } };

/** The same in the dark. */
export const ReaderStaleDark: Story = {
  globals: { theme: "dark" },
  parameters: { item: askEntryId(23) },
};

/** An approval: the redacted call in mono with Copy, Approve and Deny in the bar. */
export const ReaderApproval: Story = { parameters: { item: userApprovalEntryId(MERGE.id) } };

export const ReaderApprovalQuoted: Story = {
  parameters: {
    api: {
      ...world([]),
      "GET /api/approvals": {
        approvals: [
          { ...MERGE, argv: ["config", "set", "two words", "", "[secret]"], verb: "config set" },
        ],
      },
    },
    item: userApprovalEntryId(MERGE.id),
  },
};

/** Answered elsewhere while open: the status banner, a locked form, Next question and Copy my draft. */
export const ReaderResolved: Story = { parameters: { item: askEntryId(21), resolve: 21 } };

/** The resolved reader in the dark. */
export const ReaderResolvedDark: Story = {
  globals: { theme: "dark" },
  parameters: { item: askEntryId(21), resolve: 21 },
};

/** 56 asks: the filter appears, group heads stick, and their counts add up. */
export const Many: Story = { parameters: { api: world(manyAsks(56)) } };

/** The 50+ list in the dark. */
export const ManyDark: Story = {
  globals: { theme: "dark" },
  parameters: { api: world(manyAsks(56)) },
};

/** Nothing waits: "Nothing waits on you." and a way back to the Dashboard. */
export const Empty: Story = { parameters: { api: world([], []) } };

/** Nothing waits, in the dark. */
export const EmptyDark: Story = { globals: { theme: "dark" }, parameters: { api: world([], []) } };

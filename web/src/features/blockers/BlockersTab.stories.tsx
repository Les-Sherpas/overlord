import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useEffect } from "react";
import { useDockReaders } from "@/features/dock/DockProvider";
import { DOCK_API, withDock, withDockTab } from "../../../.storybook/dock";
import { BlockersTab } from "./BlockersTab";
import { BLOCKERS, TICKET_CLOSED_WAIT } from "./fixtures";

/** The tab opened at `item`'s reader, or at the list: what the head's ! button and a row's link do. */
function OpenAt({ item }: { readonly item: string | null }) {
  const readers = useDockReaders();
  // biome-ignore lint/correctness/useExhaustiveDependencies: opens once, when the story mounts
  useEffect(() => readers.open("blockers", item), []);
  return null;
}

const meta = {
  component: BlockersTab,
  decorators: [
    (Story, { parameters }) => (
      <>
        <OpenAt item={(parameters.item as string | null | undefined) ?? null} />
        <Story />
      </>
    ),
    withDockTab,
    withDock,
  ],
  parameters: {
    api: { ...DOCK_API, "GET /api/snapshot": { ...fixture, blockers: BLOCKERS } },
    host: "page",
  },
  title: "Organisms/Blockers/BlockersTab",
} satisfies Meta<typeof BlockersTab>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Every open card, oldest first, one row each. */
export const List: Story = {};

/** The list in the dark. */
export const ListDark: Story = { globals: { theme: "dark" } };

/** A wait whose probe cannot run: the warn box says what to do, the probe and its folded script under it. */
export const ReaderProbeBroken: Story = { parameters: { item: "B12" } };

/** A wait on another ticket closing: the ticket-closed probe, its condition in the quiet box. */
export const ReaderTicketClosed: Story = {
  parameters: {
    api: {
      ...DOCK_API,
      "GET /api/snapshot": { ...fixture, blockers: [...BLOCKERS, TICKET_CLOSED_WAIT] },
    },
    item: "B42",
  },
};

/** A refused call: the call in mono, the rule with its pass and Revoke, Allow once ▾ in the bar. */
export const ReaderRule: Story = { parameters: { item: "B13" } };

/** The same in the dark. */
export const ReaderRuleDark: Story = { globals: { theme: "dark" }, parameters: { item: "B13" } };

/** A parked card a person must say Done on: its long sentence is the title, whole. */
export const ReaderParked: Story = { parameters: { item: "B15" } };

/** A broken agent that the ladder took to the user. */
export const ReaderBroken: Story = { parameters: { item: "B14" } };

/** No card holds a task: the frame's empty state. */
export const Empty: Story = {
  parameters: { api: { ...DOCK_API, "GET /api/snapshot": { ...fixture, blockers: [] } } },
};

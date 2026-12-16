import type { TodoListed } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { fn } from "storybook/test";
import { withPage } from "../../../.storybook/app";
import { MESSAGES_VIEW, MessagesPage } from "./MessagesPage";

const NOW = 1_800_000_020_000;
const NOW_S = NOW / 1000;
const DAY = 86_400;

function message(
  id: string,
  title: string,
  over: Partial<TodoListed> & { readonly sender?: string; readonly chat?: string } = {},
): TodoListed {
  const { sender, chat, ...rest } = over;
  const channel = rest.channel ?? "slack";
  const sent = rest.cited_ts ?? NOW_S - 3600;
  return {
    band: "needs",
    channel,
    cited_ts: sent,
    commitment: null,
    created_ts: sent + 60,
    due_ts: null,
    followups: [],
    level: "NONE",
    note: "",
    postponed_until: null,
    recorded_by: null,
    seen_ts: NOW_S,
    source: channel,
    sources: [
      {
        channel,
        chat: chat ?? null,
        msg_id: id,
        msg_ts: sent,
        permalink: `https://example.test/${id}`,
        sender: sender ?? null,
      },
    ],
    state: "new",
    state_ts: sent + 60,
    subjects: [],
    text: "",
    title,
    unseen: false,
    ...rest,
    id,
  };
}

const WAITING: readonly TodoListed[] = [
  message("m1", "Approve the refund for the Martin family", {
    chat: "#facturation",
    cited_ts: NOW_S - 4 * DAY,
    sender: "Anna",
    text: "Anna: Mme Martin asks for a refund of the March invoice, can you approve it?",
  }),
  message("m2", "Which slot for the school visit?", {
    channel: "gmail-work",
    cited_ts: NOW_S - 2 * DAY,
    sender: "Thomas Lefèvre",
    text: "Thomas Lefèvre: Tuesday 10:00 or Thursday 14:00 work for us.",
    unseen: true,
  }),
  message("m3", "Quick question about the CESU export", {
    chat: "DM",
    cited_ts: NOW_S - 5 * 3600,
    sender: "Loup",
    text: "Loup: do we ship the CESU export before the weekend?",
  }),
  message("m4", "Coming Saturday?", {
    channel: "whatsapp",
    cited_ts: NOW_S - 1800,
    sender: "Maman",
    text: "Maman: are you coming Saturday?",
  }),
];
const HANDLED: readonly TodoListed[] = [
  message("m5", "Invoice 4412 sent", { band: "closed", cited_ts: NOW_S - 6 * DAY, state: "done" }),
  message("m6", "Product newsletter", {
    band: "closed",
    channel: "gmail-perso",
    cited_ts: NOW_S - 9 * DAY,
    state: "noise",
  }),
];

function Page({
  waiting,
  handled,
  error = null,
}: {
  readonly waiting: readonly TodoListed[];
  readonly handled: readonly TodoListed[];
  readonly error?: string | null;
}) {
  const [view, setView] = useState(MESSAGES_VIEW);
  return (
    <MessagesPage
      error={error}
      handled={handled}
      hrefOf={() => "#"}
      now={NOW}
      onView={setView}
      open={fn()}
      project="/test/workspace"
      view={view}
      waiting={waiting}
      waitingTotal={waiting.length}
    />
  );
}

const meta = {
  args: { handled: HANDLED, waiting: WAITING },
  component: Page,
  decorators: [withPage],
  parameters: { layout: "fullscreen" },
  title: "Features/Messages/MessagesPage",
} satisfies Meta<typeof Page>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The messages waiting on a reply, oldest first, over the answered and ignored groups (folded). */
export const Default: Story = {};

/** The same page in the dark theme. */
export const Dark: Story = { globals: { theme: "dark" } };

/** Nothing waits: the empty state. */
export const Empty: Story = { args: { handled: [], waiting: [] } };

/** The first read failed: the reason alone, never also "No message to answer". */
export const FirstReadFailed: Story = {
  args: { error: "Vigie answered 503", handled: [], waiting: [] },
};

/** The read failed: the reason shows above whatever the page still holds. */
export const ReadFailed: Story = { args: { error: "Vigie answered 503" } };

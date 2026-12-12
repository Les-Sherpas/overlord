import type { UsageStatus } from "@overlord/api/client/types.gen";
import { usageStatusQuery } from "@overlord/api/usage/query";
import type { Meta, StoryObj } from "@storybook/react-vite";
import type { QueryClient } from "@tanstack/react-query";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Usage } from "./Usage";

const PROJECT = "/test/workspace";
/** The cell counts resets down on the real clock: its fixture times are relative to now. */
const NOW = Date.now();
const HOUR = 3_600_000;

const MIMIC: UsageStatus = {
  at: NOW,
  status: {
    proxyRunning: true,
    usage: {
      accounts: [
        {
          fiveHour: { resetsAt: NOW + HOUR, usedPct: 25 },
          label: "Work - 20x",
          lastError: null,
          sevenDay: { resetsAt: NOW + 48 * HOUR, usedPct: 43 },
          stale: false,
        },
        {
          fiveHour: null,
          label: "Perso - 20x",
          lastError: { at: NOW, retryAt: NOW, status: 429 },
          sevenDay: { resetsAt: null, usedPct: 0 },
          stale: true,
        },
      ],
      lockout: null,
      pace: { short: 0.64, sustainable: 1.05 },
      pool: { approx: false, nextResetAt: NOW + 24 * HOUR, staleSince: null, usedPct: 34 },
      prediction: null,
      projection: { at: NOW + 24 * HOUR, state: "ready", usedPctAtReset: 61.7 },
    },
  },
};

/** The last answer kept, the poll since failing: the bar fades it. */
function failing(queryClient: QueryClient): void {
  const query = queryClient
    .getQueryCache()
    .build(queryClient, { queryKey: usageStatusQuery(PROJECT).queryKey });
  query.setState({
    data: MIMIC,
    dataUpdatedAt: NOW - 60_000,
    error: new TypeError("Failed to fetch"),
    errorUpdatedAt: NOW,
    fetchStatus: "idle",
    status: "error",
  });
}

const meta = {
  args: { project: PROJECT },
  component: Usage,
  decorators: [
    (Story, { args }) =>
      args.variant === "sheet" ? (
        <div className="w-72 bg-sidebar p-2">
          <Story />
        </div>
      ) : (
        // The strip's own box: its height, rule, surface and text.
        <div className="box-border flex h-7 w-[min(60rem,100vw)] items-stretch justify-end border-t bg-sidebar px-2 text-xs text-muted-foreground">
          <Story />
        </div>
      ),
  ],
  parameters: {
    docs: { story: { inline: false } },
    layout: "padded",
  },
  title: "Features/Usage/Usage",
} satisfies Meta<typeof Usage>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Mimic: Story = { parameters: { api: { "GET /api/usage/status": MIMIC } } };

/** At the foot of a phone's rail sheet: a row a finger's height. */
export const Sheet: Story = {
  args: { variant: "sheet" },
  parameters: { api: { "GET /api/usage/status": MIMIC } },
};

/** overlordd silent since its last answer: the cell keeps that answer, faded. */
export const Faded: Story = { parameters: { seed: failing } };

/** The details a click opens: one row per account, a stale one and a failing one flagged. */
export const DetailsOpen: Story = {
  parameters: { api: { "GET /api/usage/status": MIMIC } },
  play: async ({ canvasElement }) => {
    const cell = await within(canvasElement).findByRole("button", { name: /Subscription Usage/u });
    await userEvent.click(cell);
    // The popover fades in: visible once its opening animation ends.
    const row = await within(document.body).findByText("Work - 20x");
    await waitFor(() => expect(row).toBeVisible());
  },
};

/** Four accounts, the pool near its limit with a lockout ahead: the cell cuts the line, the details hold all of it. */
const FOUR: UsageStatus = {
  at: NOW,
  status: {
    proxyRunning: true,
    usage: {
      accounts: [
        {
          fiveHour: { resetsAt: NOW + 2 * HOUR, usedPct: 71 },
          label: "Work - 20x",
          lastError: null,
          sevenDay: { resetsAt: NOW + 48 * HOUR, usedPct: 82 },
          stale: false,
        },
        {
          fiveHour: { resetsAt: NOW + 4 * HOUR, usedPct: 12 },
          label: "Perso - 20x",
          lastError: null,
          sevenDay: { resetsAt: NOW + 101 * HOUR, usedPct: 38 },
          stale: false,
        },
        {
          fiveHour: null,
          label: "Acme team - 5x",
          lastError: { at: NOW, retryAt: NOW + 60_000, status: 429 },
          sevenDay: { resetsAt: NOW + 20 * HOUR, usedPct: 97 },
          stale: true,
        },
        {
          fiveHour: { resetsAt: null, usedPct: 0 },
          label: null,
          lastError: null,
          sevenDay: { resetsAt: null, usedPct: 0 },
          stale: false,
        },
      ],
      lockout: { at: NOW + 31 * HOUR, back: NOW + 36 * HOUR },
      pace: { short: 1.8, sustainable: 0.9 },
      pool: { approx: true, nextResetAt: NOW + 20 * HOUR, staleSince: null, usedPct: 72 },
      prediction: null,
      projection: { at: NOW + 20 * HOUR, state: "ready", usedPctAtReset: 104 },
    },
  },
};

/** Four accounts, opened. */
export const FourAccountsOpen: Story = {
  parameters: { api: { "GET /api/usage/status": FOUR } },
  play: async ({ canvasElement }) => {
    await userEvent.click(
      await within(canvasElement).findByRole("button", { name: /Subscription Usage/u }),
    );
    const row = await within(document.body).findByText("Work - 20x");
    await waitFor(() => expect(row).toBeVisible());
  },
};

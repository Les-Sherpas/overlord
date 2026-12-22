import type { UsageStatus } from "@overlord/api/client/types.gen";
import {
  zPatchApiMimicAccountsByIdBody,
  zPostApiMimicAccountsSignInFinishBody,
  zPutApiMimicAccountsOrderBody,
} from "@overlord/api/client/zod.gen";
import { usageStatusQuery } from "@overlord/api/usage/query";
import type { Meta, StoryObj } from "@storybook/react-vite";
import type { QueryClient } from "@tanstack/react-query";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { type Api, NEVER_ANSWERED } from "../../../.storybook/app";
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
  title: "Organisms/Usage/Usage",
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

/**
 * Mimic naming its eight accounts, one switched off: each row has its switch and its remove button, and the list
 * scrolls inside the details while the line and the chart stay put.
 */
const LABELS = ["Work", "Perso", "Acme team", "Lab", "Spare", "Night", "Ops", "Archive"];
const POOL = {
  at: NOW,
  status: {
    accounts: LABELS.map((label, i) => ({ enabled: label !== "Archive", id: `${i + 1}`, label })),
    proxyRunning: true,
    usage: {
      accounts: LABELS.slice(0, 7).map((label, i) => ({
        fiveHour: { resetsAt: NOW + (i + 1) * HOUR, usedPct: 10 * i },
        key: `acct-${i + 1}`,
        label: `${label} - 20x`,
        lastError: null,
        sevenDay: { resetsAt: NOW + (20 + 12 * i) * HOUR, usedPct: 12 * i },
        stale: false,
      })),
      lockout: null,
      pace: { short: 0.9, sustainable: 1.05 },
      pool: { approx: false, nextResetAt: NOW + 20 * HOUR, staleSince: null, usedPct: 41 },
      prediction: null,
      projection: { at: NOW + 20 * HOUR, state: "ready", usedPctAtReset: 70 },
    },
  },
} satisfies UsageStatus;

const POOL_USAGE = new Map(POOL.status.usage.accounts.map((row) => [row.key, row]));

function poolStatus(accounts: typeof POOL.status.accounts): UsageStatus {
  return {
    ...POOL,
    status: {
      ...POOL.status,
      accounts,
      usage: {
        ...POOL.status.usage,
        accounts: accounts.flatMap(({ id, enabled, label }) => {
          const row = POOL_USAGE.get(`acct-${id}`);
          return enabled && row !== undefined ? [{ ...row, label }] : [];
        }),
      },
    },
  };
}

function manageAccountsApi(): Api {
  let accounts = POOL.status.accounts.map((account) => ({
    ...account,
    label: POOL_USAGE.get(`acct-${account.id}`)?.label ?? account.label,
  }));
  let nextId = accounts.length + 1;
  const current = () => Response.json(poolStatus(accounts));

  function registerAccount(id: string): void {
    const path = `/api/mimic/accounts/${id}`;
    routes[`DELETE ${path}`] = () => {
      accounts = accounts.filter((account) => account.id !== id);
      delete routes[`DELETE ${path}`];
      delete routes[`PATCH ${path}`];
      return current();
    };
    routes[`PATCH ${path}`] = async (request: Request) => {
      const { enabled, label } = zPatchApiMimicAccountsByIdBody.parse(await request.json());
      accounts = accounts.map((account) =>
        account.id === id
          ? { id, enabled: enabled ?? account.enabled, label: label ?? account.label }
          : account,
      );
      return current();
    };
  }

  const routes: Record<string, unknown> = {
    "GET /api/usage/status": current,
    "POST /api/mimic/accounts/sign-in": { url: "https://claude.example/oauth/authorize" },
    "POST /api/mimic/accounts/sign-in/finish": async (request: Request) => {
      const { label } = zPostApiMimicAccountsSignInFinishBody.parse(await request.json());
      const id = String(nextId++);
      accounts = [...accounts, { id, enabled: true, label: label ?? "Anthropic" }];
      registerAccount(id);
      return current();
    },
    "PUT /api/mimic/accounts/order": async (request: Request) => {
      const { ids } = zPutApiMimicAccountsOrderBody.parse(await request.json());
      const byId = new Map(accounts.map((account) => [account.id, account]));
      const ordered = ids.flatMap((id) => {
        const account = byId.get(id);
        byId.delete(id);
        return account === undefined ? [] : [account];
      });
      if (byId.size !== 0 || ordered.length !== ids.length) {
        return Response.json({ error: "Expected each account once" }, { status: 400 });
      }
      accounts = ordered;
      return current();
    },
  };
  for (const { id } of accounts) {
    registerAccount(id);
  }
  return routes;
}

export const ManageAccountsOpen: Story = {
  parameters: { api: manageAccountsApi },
  play: async ({ canvasElement }) => {
    await userEvent.click(
      await within(canvasElement).findByRole("button", { name: /Subscription Usage/u }),
    );
    const add = await within(document.body).findByRole("button", { name: "Add account" });
    await waitFor(() => expect(add).toBeVisible());
  },
};

/**
 * A rename and a move sent, Mimic not answered yet: the list shows both at once (Perso renamed Personal and moved to
 * the top), and keeps them until Mimic's answer or its refusal.
 */
export const AccountsBeingSaved: Story = {
  parameters: {
    api: {
      "GET /api/usage/status": POOL,
      "PATCH /api/mimic/accounts/2": NEVER_ANSWERED,
      "PUT /api/mimic/accounts/order": NEVER_ANSWERED,
    },
  },
  play: async ({ canvasElement }) => {
    await userEvent.click(
      await within(canvasElement).findByRole("button", { name: /Subscription Usage/u }),
    );
    const body = within(document.body);
    await userEvent.click(await body.findByRole("button", { name: "Rename Perso - 20x" }));
    const field = body.getByRole("textbox", { name: "Name of Perso - 20x" });
    await userEvent.clear(field);
    await userEvent.type(field, "Personal{Enter}");
    body.getByRole("button", { name: "Move Personal" }).focus();
    await userEvent.keyboard("{ArrowUp}");
    await waitFor(() =>
      expect(body.getAllByRole("button", { name: /^Rename / })[0]?.textContent).toBe("Personal"),
    );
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

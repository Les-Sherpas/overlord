import type { MimicState } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, screen } from "storybook/test";
import { MimicCard } from "./MimicCard";

const RUNNING: MimicState = {
  checkedAt: Date.now() - 20_000,
  fallbackReady: true,
  models: ["auto", "auto-eco", "auto-max", "claude-sonnet-5-5"],
  status: "running",
  url: "http://localhost:8787",
};

const meta = {
  title: "Organisms/Settings/MimicCard",
  component: MimicCard,
  args: { project: "/test/workspace" },
  parameters: { api: { "GET /api/mimic": RUNNING } },
} satisfies Meta<typeof MimicCard>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Mimic answers with its key: where it is and the models it lists. */
export const Running: Story = {
  play: async () => {
    await expect(await screen.findByText("Running")).toBeVisible();
    await expect(screen.getByText("http://localhost:8787")).toBeVisible();
    await expect(screen.getByText("claude-sonnet-5-5")).toBeVisible();
  },
};

/** It answers; one of its own flags said. */
export const RunningWithAFlag: Story = {
  parameters: { api: { "GET /api/mimic": { ...RUNNING, fallbackReady: false } } },
  play: async () => {
    await expect(await screen.findByText("Running")).toBeVisible();
    await expect(screen.getByText("No fallback account ready")).toBeVisible();
  },
};

/** Set up, not answering: why, and the hint to bring it back. */
export const Unreachable: Story = {
  parameters: {
    api: {
      "GET /api/mimic": {
        ...RUNNING,
        detail: "Mimic unreachable at http://localhost:8787: connection refused",
        models: [],
        status: "unreachable",
      },
    },
  },
  play: async () => {
    await expect(await screen.findByText("Not answering")).toBeVisible();
    await expect(
      screen.getByText("Mimic unreachable at http://localhost:8787: connection refused"),
    ).toBeVisible();
  },
};

/** It answers with its key but has no Claude account: the sign-in that connects one. */
export const NoAccount: Story = {
  parameters: {
    api: {
      "GET /api/mimic": {
        ...RUNNING,
        detail: "Mimic at http://127.0.0.1:8080 has no Claude account connected",
        models: [],
        status: "no-account",
        url: "http://127.0.0.1:8080",
      },
      "POST /api/mimic/accounts/sign-in": { url: "https://claude.example/oauth/authorize" },
    },
  },
  play: async () => {
    await expect(await screen.findByText("Connect your Claude account")).toBeVisible();
    await expect(screen.getByRole("button", { name: "Open the sign-in page" })).toBeVisible();
  },
};

/** No address or key yet. */
export const NotConfigured: Story = {
  parameters: {
    api: {
      "GET /api/mimic": { checkedAt: Date.now() - 20_000, models: [], status: "not-configured" },
    },
  },
  play: async () => {
    await expect(await screen.findByText("Not set up")).toBeVisible();
    await expect(screen.getByText(/Set Mimic's address and key/u)).toBeVisible();
  },
};

/** overlordd could not be asked. */
export const ReadFailed: Story = {
  parameters: {
    api: { "GET /api/mimic": { body: { error: "overlordd is down" }, status: 500 } },
  },
};

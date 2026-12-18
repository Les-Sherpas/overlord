import type { BrowserState, BrowserTab } from "@overlord/api/browser/browser";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, screen } from "storybook/test";
import { withPage } from "../../../.storybook/app";
import { BrowserPage } from "./BrowserPage";

const tab = (
  id: string,
  owner: string | null,
  title: string,
  more: { readonly url?: string; readonly held?: boolean } = {},
): BrowserTab => ({
  held: more.held ?? false,
  id,
  owner,
  title,
  url: more.url ?? `https://example.test/${id}`,
});

const TABS: readonly BrowserTab[] = [
  tab("T1", "Quill-7c1e", "Overlord docs", { url: "https://example.test/docs/overview" }),
  tab("T2", "Quill-7c1e", "Sign in · Example", { held: true, url: "https://example.test/login" }),
  tab("T3", "Bram-02ff", "Pricing", { url: "https://example.test/pricing" }),
  tab("T4", null, "", { url: "https://example.test/new" }),
];

const LIVE: BrowserState = { enabled: true, tabs: [...TABS], up: true };

const meta = {
  args: { onClose: fn(), onOpen: fn(), onShowAll: fn(), state: LIVE },
  component: BrowserPage,
  decorators: [withPage],
  parameters: { layout: "fullscreen" },
  title: "Features/Browser/BrowserPage",
} satisfies Meta<typeof BrowserPage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Tabs under the session that drives each, the user's own last; a held tab says so. */
export const GroupedBySession: Story = {
  play: async () => {
    await expect(await screen.findByRole("region", { name: "Driven by Quill-7c1e" })).toBeVisible();
    await expect(screen.getByRole("region", { name: "Opened by you" })).toBeVisible();
    await expect(screen.getByText("Held by you")).toBeVisible();
  },
};

export const GroupedBySessionDark: Story = { ...GroupedBySession, globals: { theme: "dark" } };

export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };

/** Reached from a session's chat: only that session's tabs, and a way back to all of them. */
export const OneSession: Story = { args: { session: "Bram-02ff" } };

export const OneSessionWithNoTabs: Story = { args: { session: "Ann" } };

export const NotConfigured: Story = {
  args: { state: { enabled: false, tabs: [], up: false } },
  play: async () => {
    await expect(await screen.findByText("browser.socket")).toBeVisible();
  },
};

export const HostDown: Story = { args: { state: { enabled: true, tabs: [], up: false } } };

export const NoTabs: Story = { args: { state: { enabled: true, tabs: [], up: true } } };

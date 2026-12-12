import type { UpgradeStatus } from "@overlord/api/client/types.gen";
import { StreamStateContext } from "@overlord/api/shell/useChangeStream";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { SidebarProvider } from "@/components/ui/sidebar";
import { Footer } from "./Footer";

const PROJECT = "/test/workspace";
const A = "0.3.0";
const B = "0.4.0";
/** Upgrade times in seconds, an hour back from now: the footer and its dialog read them against the real clock. */
const TS = Math.floor(Date.now() / 1000) - 3600;

const AVAILABLE: UpgradeStatus = {
  auto: false,
  check_error: null,
  checked_ts: TS,
  fire_ts: null,
  host_managed: null,
  installs_now: true,
  log_tail: null,
  installed: A,
  installed_commit: "a".repeat(40),
  installed_why: null,
  requested_by_hand_ts: null,
  latest: B,
  notes_url: "https://github.com/Les-Sherpas/overlord/releases/tag/v0.4.0",
  outcome: null,
  requested_ts: null,
  state: "available",
  target: B,
  workspace: PROJECT,
};
const CURRENT: UpgradeStatus = { ...AVAILABLE, state: "current", target: null };

/**
 * overlordd's cell as the shell draws it, under a stream down since `lostSince`: at the left end of the footer strip,
 * or as the last row of a phone's rail sheet.
 */
function Placed({
  variant,
  lostSince = null,
}: {
  readonly variant: "strip" | "sheet";
  readonly lostSince?: number | null;
}) {
  return (
    <StreamStateContext.Provider value={{ lostSince }}>
      <SidebarProvider className="min-h-96 items-end">
        {variant === "strip" ? (
          <footer className="box-border flex h-7 w-full items-stretch border-t bg-sidebar px-2 text-xs text-muted-foreground">
            <Footer onSettings={fn()} />
          </footer>
        ) : (
          <div className="w-72 bg-sidebar p-2">
            <Footer onSettings={fn()} variant="sheet" />
          </div>
        )}
      </SidebarProvider>
    </StreamStateContext.Provider>
  );
}

const meta = {
  args: { variant: "strip" },
  component: Placed,
  parameters: { docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Features/Shell/Footer",
} satisfies Meta<typeof Placed>;

export default meta;
type Story = StoryObj<typeof meta>;

export const UpToDate: Story = { parameters: { api: { "GET /api/upgrade": CURRENT } } };

export const UpdateAvailable: Story = { parameters: { api: { "GET /api/upgrade": AVAILABLE } } };

export const Armed: Story = {
  parameters: {
    api: {
      "GET /api/upgrade": { ...AVAILABLE, fire_ts: TS + 3600 + 600, state: "armed" },
    },
  },
};

export const Upgrading: Story = {
  parameters: {
    api: {
      "GET /api/upgrade": { ...AVAILABLE, requested_ts: TS + 3500, state: "running" },
    },
  },
};

export const Failed: Story = {
  parameters: {
    api: {
      "GET /api/upgrade": {
        ...AVAILABLE,
        outcome: "failed: overlordd did not answer as b6c41f2 within 60 s; rolled back",
        state: "failed",
      },
    },
  },
};

export const NotAnswering: Story = {
  args: { lostSince: Date.now() - 5 * 60_000 },
  parameters: { api: { "GET /api/upgrade": CURRENT } },
};

/** A phone's rail sheet: the cell becomes the sheet's last row. */
export const Sheet: Story = {
  args: { variant: "sheet" },
  parameters: { api: { "GET /api/upgrade": AVAILABLE } },
};

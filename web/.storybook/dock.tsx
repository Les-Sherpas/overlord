/**
 * The right dock's world for a story: its provider (the workspace `/test/workspace`, main session Lead, unless the story's
 * `parameters.dock` says otherwise) around the story, and the dock as a column in a fixed-height host for stories that
 * draw a tab.
 */

import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { INITIAL, persistedOf, storageKey } from "@overlord/core/dock/state";
import type { Decorator } from "@storybook/react-vite";
import { type ReactNode, useState } from "react";
import { DockColumn, DockFrame } from "@/features/dock/Dock";
import { DockProvider, useDock } from "@/features/dock/DockProvider";
import { writeStored } from "@/lib/storage";

export const STORY_PROJECT = "/test/workspace";

/** What the dock's resident tab, the Dashboard, reads: the fixture's snapshot, no saved layout, no plugin. */
export const DOCK_API = {
  "GET /api/dashboard/layout": { cards: [] },
  "GET /api/plugins": { ...REFERENCE_VIEW, plugins: [] },
  "GET /api/snapshot": fixture,
};

/** `parameters.dock`: the main session the dock's Brief reads (null: none yet), and whether the dock starts folded. */
type DockParameters = { readonly main?: string | null; readonly folded?: boolean };

/** The story's dock state, written before the provider first reads it: the defaults, or folded. */
function StoryDock({
  dock,
  children,
}: {
  readonly dock: DockParameters;
  readonly children: ReactNode;
}) {
  useState(() =>
    writeStored(
      storageKey(STORY_PROJECT),
      persistedOf({ ...INITIAL, folded: dock.folded === true }),
    ),
  );
  return (
    <DockProvider main={dock.main === undefined ? "Lead" : dock.main} project={STORY_PROJECT}>
      {children}
    </DockProvider>
  );
}

/** Wraps the story in the dock's provider (`parameters.dock`). */
export const withDock: Decorator = (Story, { parameters }) => (
  <StoryDock dock={(parameters.dock ?? {}) as DockParameters}>
    <Story />
  </StoryDock>
);

/** The host a dock story draws in: 52rem tall, the card's surface. */
export const DOCK_FRAME = "flex h-[52rem] bg-card";

/** The dock as a column on the right of a 52rem host, the host its frame. */
export function DockHost() {
  return (
    <div className={`${DOCK_FRAME} justify-end`} ref={useDock().setFrame}>
      <DockColumn />
    </div>
  );
}

/** A page in the shell's frame with the dock beside it, as `Shell` lays them out; the page pads itself like the shell's. */
export const withDockFrame: Decorator = (Story) => (
  <div className={DOCK_FRAME}>
    <DockFrame>
      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <Story />
      </div>
    </DockFrame>
  </div>
);

/**
 * A dock tab's body in its box: the dock's default column (384px wide, a sheet on a tablet is not narrower), 36rem tall.
 * With `parameters.host: "page"` the story draws the whole window instead, the dock beside a page.
 */
export const withDockTab: Decorator = (Story, { parameters }) =>
  parameters.host === "page" ? (
    <div className="flex h-screen w-full flex-col">
      <Story />
    </div>
  ) : (
    <div className="flex h-[36rem] w-96 flex-col border bg-sidebar">
      <Story />
    </div>
  );

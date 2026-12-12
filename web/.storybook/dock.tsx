/**
 * The right dock's world for a story: its provider (the workspace `/test/workspace`, main session Lead, unless the story's
 * `parameters.dock` says otherwise) around the story, and the dock as a column in a fixed-height host for stories that
 * draw a tab.
 */

import { INITIAL, persistedOf, storageKey } from "@overlord/core/dock/state";
import type { Decorator } from "@storybook/react-vite";
import { type ReactNode, useState } from "react";
import { DockColumn, DockFrame } from "@/features/dock/Dock";
import { DockProvider, useDock } from "@/features/dock/DockProvider";
import { writeStored } from "@/lib/storage";

export const STORY_PROJECT = "/test/workspace";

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

/** The dock as a column on the right of a 52rem host, the host its frame. */
export function DockHost() {
  return (
    <div className="flex h-[52rem] justify-end bg-card" ref={useDock().setFrame}>
      <DockColumn />
    </div>
  );
}

/** A page in the shell's frame with the dock beside it, as `Shell` lays them out; the page pads itself like the shell's. */
export const withDockFrame: Decorator = (Story) => (
  <div className="flex h-[52rem] bg-card">
    <DockFrame>
      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <Story />
      </div>
    </DockFrame>
  </div>
);

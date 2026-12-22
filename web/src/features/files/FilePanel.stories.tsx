import type { Decorator, Meta, StoryObj } from "@storybook/react-vite";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useEffect } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { useDock } from "@/features/dock/DockProvider";
import { withDock, withDockFrame, withDockTab } from "../../../.storybook/dock";
import { FilePanel } from "./FilePanel";

/** A file overlordd would answer with: its kind, its body, and whether the view is cut. */
type Served = {
  readonly kind: string;
  readonly body: BlobPart;
  readonly truncated?: boolean;
  readonly oversized?: boolean;
};

/** `parameters.siblings`: what else the document's folder holds, by path. */
type Siblings = Readonly<Record<string, Served>>;

const PNG = Uint8Array.from(
  atob(
    "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAAIUlEQVR42mNgGAWjYBSMglEwCkbBKBgFo2AUjIJRMAoAAAgQAAH5j8wAAAAASUVORK5CYII=",
  ),
  (c) => c.charCodeAt(0),
);

const MARKDOWN = `# Merge graph: the algorithm for maximum merge throughput

**Recommendation:** a conflict-aware speculative chain, recomputed as a pure function on every state change.

- \`plan(snapshot) → Plan\`: the lane's rows, its base tip, cached git facts and gate events.
- Landing is linear; ordering is not.

1. Conflict prediction at enqueue.
2. Auto-restack of \`--after\` stacks.
`;

const CODE = Array.from({ length: 40 }, (_, i) =>
  i === 21
    ? "  return { behind: c.behind_by > 0, sha: c.sha };"
    : `  // line ${i + 1} of the queue's base tip read`,
).join("\n");

const TS = `import { readFileSync } from "node:fs";
import type { Row } from "./queue";

/** A lane's head and how far its base moved. */
export type Tip = { readonly sha: string; readonly behind: number };

const LIMIT = 50;

export function tipOf(rows: readonly Row[], base: string): Tip | null {
  // The newest row wins; an empty lane has no tip.
  const head = rows.at(-1);
  if (head === undefined || rows.length > LIMIT) {
    return null;
  }
  const behind = Number(readFileSync(\`\${base}/behind\`, "utf8"));
  return { behind, sha: head.sha };
}
`;

const JSON_BODY = JSON.stringify({
  lane: "overlord",
  paused: false,
  rows: [
    { pr: 609, owner: null, sha: "7c54f015", tries: 1 },
    { pr: 620, owner: "StickyFaraday", sha: "b26c1373", tries: 0 },
  ],
});

const MARKDOWN_CODE = `# Tip of a lane

The queue reads the tip like this:

\`\`\`ts
const head = rows.at(-1);
if (head === undefined) {
  return null; // an empty lane
}
\`\`\`

And records it as:

\`\`\`json
{ "sha": "b26c1373", "behind": 2, "paused": false }
\`\`\`
`;

/** Until the highlight worker's first block lands in `root`: a span coloured by a `--hl-` variable. */
async function coloured(root: HTMLElement, selector = "[data-line]"): Promise<void> {
  await waitFor(
    () => expect(root.querySelector(`${selector} span[style*="--hl-"]`)).not.toBeNull(),
    { timeout: 10_000 },
  );
}

/**
 * Each story's own `fetch`: `GET /api/files/read` answers `parameters.served` with overlordd's headers, anything else a
 * 403 with overlordd's reason. No story reaches overlordd.
 */
const withServed: Decorator = (Story, { args, parameters }) => {
  const served: Served | undefined = parameters.served;
  const siblings: Siblings = parameters.siblings ?? {};
  globalThis.fetch = (input): Promise<Response> => {
    const asked = new URL(String(input), "http://storybook.test").searchParams.get("path") ?? "";
    const file =
      asked === args.path || parameters.siblings === undefined ? served : siblings[asked];
    const limit = 200 * 1024 * 1024;
    return Promise.resolve(
      file === undefined
        ? Response.json({ error: "denied: .env" }, { status: 403 })
        : new Response(file.body, {
            headers: {
              "last-modified": new Date(Date.UTC(2026, 10, 27, 10, 50)).toUTCString(),
              "x-overlord-download-limit": String(limit),
              "x-overlord-kind": file.kind,
              "x-overlord-size": String(file.oversized ? limit + 1 : new Blob([file.body]).size),
              "x-overlord-truncated": file.truncated === true ? "1" : "0",
            },
          }),
    );
  };
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return (
    <QueryClientProvider client={queryClient}>
      <Story />
    </QueryClientProvider>
  );
};

const meta = {
  args: {
    line: null,
    path: "/Users/octocat/.local/state/overlord/shared/merge-graph-research.md",
  },
  component: FilePanel,
  decorators: [withDockTab, withServed, withDock],
  parameters: { docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Organisms/Files/FilePanel",
} satisfies Meta<typeof FilePanel>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Markdown: Story = {
  parameters: { served: { body: MARKDOWN, kind: "markdown" } },
  play: async ({ canvasElement }) => {
    const panel = within(canvasElement);
    await expect(await panel.findByRole("heading", { name: /Merge graph/u })).toBeInTheDocument();
    await expect(panel.getByRole("button", { name: "Full screen" })).toBeInTheDocument();
  },
};

export const CodeAtALine: Story = {
  args: { line: 22, path: "/Users/octocat/code/perso/overlord/src/swarm/merge-run.ts" },
  parameters: { served: { body: CODE, kind: "code" } },
};

export const TypeScript: Story = {
  args: { line: 12, path: "/Users/octocat/code/perso/overlord/src/swarm/tip.ts" },
  parameters: { served: { body: TS, kind: "code" } },
  play: async ({ canvasElement }) => {
    await coloured(canvasElement);
    const target = canvasElement.querySelector('[data-line="12"]');
    await expect(target?.className).toContain("bg-warn-core/20");
    await expect(target?.querySelector('span[style*="--hl-token-keyword"]')).not.toBeNull();
  },
};

export const Json: Story = {
  args: { path: "/Users/octocat/.local/state/overlord/shared/lane.json" },
  parameters: { served: { body: JSON_BODY, kind: "json" } },
  play: async ({ canvasElement }) => {
    await coloured(canvasElement);
  },
};

export const MarkdownWithCode: Story = {
  args: { path: "/Users/octocat/.local/state/overlord/shared/lane-tip.md" },
  parameters: { served: { body: MARKDOWN_CODE, kind: "markdown" } },
  play: async ({ canvasElement }) => {
    await coloured(canvasElement, "pre code");
  },
};

const REPORT_DIR =
  "/Users/octocat/.local/state/overlord/docs/Les-Sherpas/overlord/docs/reports/rework";

const REPORT = `# Ticket panel

| before | after |
| --- | --- |
| ![before](rework/before.png) | ![after](rework/after.png) |

![gone](rework/gone.png)

See [the full shot](rework/after.png), [the notes](notes.md) or [the end](#the-end).

## The end

Done.
`;

export const MarkdownWithRelativePictures: Story = {
  args: { path: `${REPORT_DIR}/rework.md` },
  parameters: {
    served: { body: REPORT, kind: "markdown" },
    siblings: {
      [`${REPORT_DIR}/rework/after.png`]: { body: PNG, kind: "image" },
      [`${REPORT_DIR}/rework/before.png`]: { body: PNG, kind: "image" },
      [`${REPORT_DIR}/notes.md`]: { body: "# Notes\n", kind: "markdown" },
    },
  },
  play: async ({ canvasElement }) => {
    const panel = within(canvasElement);
    const before = await panel.findByAltText("before");
    await expect(before.getAttribute("src")).toContain(
      encodeURIComponent(`${REPORT_DIR}/rework/before.png`),
    );
    await expect(panel.queryByRole("link", { name: "before" })).toBeNull();
    await expect(await panel.findByRole("link", { name: "the end" })).toBeInTheDocument();
  },
};

/** The file opened in the dock first, as a click on its path does, so the Files tab is the one shown. */
function Opened({ path }: { readonly path: string }) {
  const { openFile } = useDock();
  useEffect(() => openFile({ file: path, line: null }), [openFile, path]);
  return <FilePanel line={null} path={path} />;
}

/** Full screen is the dock's: the toggle in the second row swaps to Side view. */
export const FullScreen: Story = {
  parameters: { served: { body: MARKDOWN, kind: "markdown" } },
  render: ({ path }) => <Opened path={path} />,
  play: async ({ canvasElement }) => {
    const panel = within(canvasElement);
    await userEvent.click(await panel.findByRole("button", { name: "Full screen" }));
    await expect(await panel.findByRole("button", { name: "Side view" })).toBeInTheDocument();
  },
};

const DESIGN_DIR = "/Users/octocat/.local/state/overlord/docs/Les-Sherpas/overlord/docs/design";

const WIDE = `# Task history: three designs

| Light, 480px | Dark, details open | Live entry, scrolled down |
|---|---|---|
| ![](shots/a-light-wide-bl.png) | ![](shots/a-dark-wide-bl-open.png) | ![](shots/a-dark-wide-live-scrolled.png) |

| Lane | Head | Note |
| --- | --- | --- |
| overlord | \`7c54f015b26c1373e0a9d4c2f81b6a5e3d9c0f7a7c54f015b26c1373e0a9d4c2f81b6a5e\` | ${"merge-train-".repeat(12)}end |

\`\`\`ts
export const route = { lane: "overlord", rows: [609, 620, 631, 642, 653], owner: "StickyFaraday", note: "${"x".repeat(160)}" };
\`\`\`

![](shots/c-light-wide-new.png)
`;

/** The file opened in the dock beside a page, as the shell lays them out: the dock draws the Files tab itself. */
function OpenedInDock({ path }: { readonly path: string }) {
  const { openFile } = useDock();
  useEffect(() => openFile({ file: path, line: null }), [openFile, path]);
  return <p className="text-sm text-muted-foreground">The page</p>;
}

/**
 * Wide content in Full screen over the page's row: pictures side by side in a table, a table of unbroken words, a long
 * code line. Each fits the dock's width: nothing is cut at the right edge and nothing scrolls sideways.
 */
export const WideInFullScreen: Story = {
  args: { path: `${DESIGN_DIR}/task-history.md` },
  decorators: [withDockFrame],
  parameters: { host: "page", served: { body: WIDE, kind: "markdown" } },
  render: ({ path }) => <OpenedInDock path={path} />,
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await userEvent.click(await page.findByRole("button", { name: "Full screen" }));
    await expect(await page.findByRole("button", { name: "Side view" })).toBeInTheDocument();
  },
};

export const Picture: Story = {
  args: { path: "/tmp/overlord/shot.png" },
  parameters: { served: { body: PNG, kind: "image" } },
};

export const Binary: Story = {
  args: { path: "/tmp/overlord/report.pdf" },
  parameters: { served: { body: "%PDF-1.7\u0000", kind: "binary" } },
};

export const BinaryTooLarge: Story = {
  args: { path: "/tmp/overlord/archive.tar.zst" },
  parameters: { served: { body: "", kind: "binary", oversized: true } },
  play: async ({ canvasElement }) => {
    const panel = within(canvasElement);
    await expect(
      await panel.findByText("This file can't be shown here. It's too large to download."),
    ).toBeInTheDocument();
    await expect(panel.queryByRole("link", { name: /Download/u })).not.toBeInTheDocument();
  },
};

export const Capped: Story = {
  args: { path: "/Users/octocat/.local/state/overlord/logs/overlordd.log" },
  parameters: {
    served: {
      body: "2026-11-27T10:50:00 overlordd: up\n".repeat(60),
      kind: "text",
      truncated: true,
    },
  },
  play: async ({ canvasElement }) => {
    await expect(
      await within(canvasElement).findByText(/first 2 MB shown, download for the rest/u),
    ).toBeInTheDocument();
  },
};

export const Refused: Story = {
  args: { path: "/Users/octocat/code/perso/overlord/.env" },
  play: async ({ canvasElement }) => {
    await expect(
      await within(canvasElement).findByText("This file can't be opened: denied: .env"),
    ).toBeInTheDocument();
  },
};

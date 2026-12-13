import type { TranscriptEntry } from "@overlord/api/events";
import type { Turn } from "@overlord/core/chat/fold";
import type { HeldSpan } from "@overlord/core/chat/navigator/layout";
import { longEntries, sampleEntries, turnsOfEntries } from "@overlord/core/chat/navigator/sample";
import { MINIMAP_LOOKS, type MinimapLook } from "@overlord/core/reading/reading";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { cn } from "cn";
import { useRef } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { PAGE_MARGIN } from "@/features/shell/PageHeader";
import { FLASH } from "../Cited";
import { Legend } from "./kinds";
import { LOOK_LABELS } from "./looks";
import { MINIMAP_MAX, MINIMAP_MIN } from "./Minimap";
import { Navigator } from "./Navigator";

/** What a model would have kept for the sample's moments: the story answers the titles read with them. */
function modelTitles(entries: readonly TranscriptEntry[]) {
  const words: Record<string, string> = {
    "Can we have a table of contents": "Table of contents for the chat",
    "QUESTION: titles": "Heuristic or model titles?",
    "Decision: titles": "Titles by a cheap cached model",
    "Error: the gate": "Gate fails on clippy in titles.rs",
    "USER: the navigator": "Navigator ready for the user",
  };
  return entries.flatMap((e) => {
    const found = Object.entries(words).find(([start]) => e.text.startsWith(start));
    return found === undefined || e.key === null || e.key === undefined
      ? []
      : [{ key: e.key, role: e.role, title: found[1] }];
  });
}

/** No message streams in a story. */
const SETTLED: ReadonlySet<string> = new Set();

/** The log's rows: a user bubble or an assistant paragraph for each message, as the chat draws them. */
function Rows({ turns }: { readonly turns: readonly Turn[] }) {
  return turns
    .flatMap((turn) =>
      turn.kind === "one"
        ? [turn.row]
        : turn.rows.flatMap((row) => (row.kind === "message" ? [row] : [])),
    )
    .map((row) => (
      <div className={FLASH} data-nav-key={row.key} key={row.key}>
        <p
          className={
            row.entry.role === "user" ? "ml-auto w-fit rounded-2xl bg-accent px-4 py-2" : ""
          }
        >
          {row.entry.text}
        </p>
        <p className="mt-2 text-muted-foreground text-sm">
          {"Lorem ipsum dolor sit amet, consectetur adipiscing elit. ".repeat(
            row.entry.role === "user" ? 0 : 4,
          )}
        </p>
      </div>
    ));
}

/**
 * The navigator, how far its left edge sits from the panel's (inside the panel's border, as the page's left edge
 * meets the rail's), and how far its right edge sits from the reading column's left: the first row's.
 */
async function gapsOf(canvasElement: HTMLElement) {
  const nav = await within(canvasElement).findByRole("navigation", {
    name: "Conversation navigator",
  });
  // The column arrives 8 px from the left; it is measured at rest, once Motion has put it there.
  await waitFor(() => expect(getComputedStyle(nav).transform).toBe("none"));
  const panel = canvasElement.querySelector<HTMLElement>('[data-testid="panel"]') as HTMLElement;
  const row = within(canvasElement).getByRole("log").firstElementChild as HTMLElement;
  const box = nav.getBoundingClientRect();
  return {
    edge: box.left - panel.getBoundingClientRect().left - panel.clientLeft,
    gap: row.getBoundingClientRect().left - box.right,
    nav,
  };
}

/** A log like the chat's, inside the page's margin: rows centred in a reading column, the navigator beside it. */
function Chat({
  entries,
  width,
  mode,
  look,
  narrow = false,
  held,
}: {
  readonly entries: readonly TranscriptEntry[];
  readonly width: number;
  readonly mode: "contents" | "minimap";
  readonly look?: MinimapLook;
  /** A reading column of 24rem rather than 40rem, so four logs fit side by side with a gutter each. */
  readonly narrow?: boolean;
  /** Where the log's rows sit in a longer conversation: the minimap draws the part above them as not loaded. */
  readonly held?: HeldSpan;
}) {
  const log = useRef<HTMLDivElement>(null);
  const turns = turnsOfEntries(entries);
  return (
    <div
      className="flex h-[34rem] flex-col rounded-xl border bg-reading"
      data-testid="panel"
      style={{ padding: PAGE_MARGIN, width }}
    >
      <div className="relative flex min-h-0 flex-1 flex-col">
        <div
          className={cn(
            "flex min-h-0 flex-1 flex-col gap-8 overflow-y-auto px-6 py-6 *:mx-auto *:w-full",
            narrow ? "*:max-w-[24rem]" : "*:max-w-[40rem]",
          )}
          ref={log}
          aria-label="Conversation"
          role="log"
          // biome-ignore lint/a11y/noNoninteractiveTabindex: the scrolled log takes the keys that scroll it, as the chat's does.
          tabIndex={0}
        >
          <Rows turns={turns} />
        </div>
        <Navigator
          held={held}
          session="Lead"
          fluid={false}
          hidden={() => false}
          log={log}
          look={look}
          mode={mode}
          onButton={() => undefined}
          project="/p"
          streaming={SETTLED}
          turns={turns}
        />
      </div>
    </div>
  );
}

/**
 * The chat page as the shell draws it: the page's margin round the panel, the log in its own frame with the composer
 * below it, the context bar under the page, and the navigator given that frame so it spans both, down to the
 * composer's bottom, rather than stopping at the log's bottom. The reading column is 28rem, a smaller chat text's
 * measure, so the map still shows in a 650px panel.
 */
function PanelChat({
  entries,
  mode,
  width = 1100,
}: {
  readonly entries: readonly TranscriptEntry[];
  readonly mode: "contents" | "minimap";
  readonly width?: number;
}) {
  const log = useRef<HTMLDivElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const turns = turnsOfEntries(entries);
  return (
    <div
      className="flex h-[34rem] flex-col overflow-hidden rounded-xl border bg-reading"
      data-testid="panel"
      style={{ width }}
    >
      <div className="min-h-0 flex-1" style={{ padding: PAGE_MARGIN }}>
        <div className="flex h-full flex-col gap-3">
          <div className="relative flex min-h-0 flex-1 flex-col" ref={frame}>
            <div
              aria-label="Conversation"
              className="flex min-h-0 flex-1 flex-col gap-8 overflow-y-auto px-6 py-6 *:mx-auto *:w-full *:max-w-[28rem]"
              ref={log}
              role="log"
              // biome-ignore lint/a11y/noNoninteractiveTabindex: the scrolled log takes the keys that scroll it, as the chat's does.
              tabIndex={0}
            >
              <Rows turns={turns} />
            </div>
            <Navigator
              session="Lead"
              fluid={false}
              frame={frame}
              hidden={() => false}
              log={log}
              mode={mode}
              onButton={() => undefined}
              project="/p"
              streaming={SETTLED}
              turns={turns}
            />
          </div>
          {/* The composer: the navigator spans over it, past the log's frame, to the panel's bottom. */}
          <div
            className="flex h-24 w-full max-w-[28rem] shrink-0 self-center rounded-2xl border bg-card px-4 py-3 text-muted-foreground"
            data-testid="composer"
          >
            Message Lead…
          </div>
        </div>
      </div>
      <div
        className="flex h-8 shrink-0 items-center border-t bg-card px-3 text-muted-foreground text-xs"
        data-testid="context-bar"
      >
        Context 42%
      </div>
    </div>
  );
}

/**
 * The chat panel `width` wide: the map as far from the panel's left edge as the composer is above the context bar,
 * the page's margin, and at least that far from the text; past its widest, the room left goes between it and the text.
 */
function panelAt(width: number): StoryObj {
  return {
    parameters: { layout: "centered" },
    render: () => <PanelChat entries={longEntries(30)} mode="minimap" width={width} />,
    play: async ({ canvasElement }) => {
      const { edge, gap, nav } = await gapsOf(canvasElement);
      const composer = canvasElement.querySelector('[data-testid="composer"]') as HTMLElement;
      const bar = canvasElement.querySelector('[data-testid="context-bar"]') as HTMLElement;
      const below = bar.getBoundingClientRect().top - composer.getBoundingClientRect().bottom;
      const mapWidth = nav.getBoundingClientRect().width;
      await expect(Math.abs(below - PAGE_MARGIN)).toBeLessThan(1);
      await expect(Math.abs(edge - PAGE_MARGIN)).toBeLessThan(1);
      await expect(mapWidth).toBeGreaterThanOrEqual(MINIMAP_MIN);
      await expect(mapWidth).toBeLessThanOrEqual(MINIMAP_MAX);
      await expect(gap).toBeGreaterThan(PAGE_MARGIN - 1);
      if (mapWidth < MINIMAP_MAX) {
        await expect(Math.abs(gap - PAGE_MARGIN)).toBeLessThan(1);
      }
    },
  };
}

const meta = {
  component: Chat,
  parameters: {
    api: {
      "POST /api/sessions/Lead/titles": {
        enabled: true,
        pending: 0,
        titles: modelTitles(sampleEntries()),
      },
    },
    layout: "centered",
  },
  title: "Features/Chat/Navigator",
} satisfies Meta<typeof Chat>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The table of contents in the gutter: sections and their moments, each in its kind's colour and icon. */
export const Contents: Story = {
  args: { entries: sampleEntries(), mode: "contents", width: 1100 },
  play: async ({ canvasElement }) => {
    const nav = within(canvasElement).getByRole("navigation", { name: "Conversation navigator" });
    await expect(
      within(nav).getByRole("button", { name: /Titles by a cheap cached model/u }),
    ).toBeTruthy();
    await userEvent.click(within(nav).getByRole("button", { name: /Is the minimap done/u }));
  },
};

/** The minimap: every row a bar at its place, the box over what the log shows, at its widest beside the text. */
export const Minimap: Story = {
  args: { entries: longEntries(30), mode: "minimap", width: 1100 },
  play: async ({ canvasElement }) => {
    const { edge, gap, nav } = await gapsOf(canvasElement);
    await expect(nav.getBoundingClientRect().width).toBe(MINIMAP_MAX);
    await expect(Math.abs(edge - PAGE_MARGIN)).toBeLessThan(1);
    await expect(gap).toBeGreaterThan(PAGE_MARGIN);
    // The map starts at the column's top: nothing sits above it.
    const canvas = nav.querySelector("canvas") as HTMLCanvasElement;
    await expect(canvas.getBoundingClientRect().top).toBe(nav.getBoundingClientRect().top);
  },
};

/**
 * The narrowest chat the minimap still shows in: a narrower map, the page's margin each side of it, never over the
 * text. Any narrower and the sheet's button takes its place.
 */
export const MinimapNarrowest: Story = {
  args: { entries: longEntries(30), mode: "minimap", width: 776 },
  play: async ({ canvasElement }) => {
    const { edge, gap, nav } = await gapsOf(canvasElement);
    const width = nav.getBoundingClientRect().width;
    await expect(width).toBeGreaterThanOrEqual(MINIMAP_MIN);
    await expect(width).toBeLessThan(MINIMAP_MAX);
    await expect(Math.abs(edge - PAGE_MARGIN)).toBeLessThan(1);
    await expect(Math.abs(gap - PAGE_MARGIN)).toBeLessThan(1);
  },
};

export const MinimapPanel580 = panelAt(580);
export const MinimapPanel650 = panelAt(650);
export const MinimapPanel900 = panelAt(900);
export const MinimapPanel1200 = panelAt(1200);
export const MinimapPanel1600 = panelAt(1600);

/**
 * The log holds the end of a much longer conversation: the part it has not loaded draws as an empty band above its
 * rows, and the box is the share of the whole conversation the log shows, not of the rows it happens to hold.
 */
export const MinimapOnlyTheEnd: Story = {
  args: {
    entries: longEntries(30),
    held: { above: 120, lines: 150 },
    mode: "minimap",
    width: 1100,
  },
  parameters: { layout: "centered" },
  play: async ({ canvasElement }) => {
    const nav = await within(canvasElement).findByRole("navigation", {
      name: "Conversation navigator",
    });
    const band = nav.querySelector<HTMLElement>("[data-unloaded]");
    await expect(band).toBeTruthy();
    // The rows are the last fifth of the conversation: the band above them is four times the column the rows fill.
    const map = nav.querySelector("canvas") as HTMLCanvasElement;
    const column = map.getBoundingClientRect().height;
    await expect(band?.getBoundingClientRect().height).toBeCloseTo((column * 4) / 5, 0);
  },
};

/** A short conversation: drawn down the whole column as a long one is, never left in the column's top. */
export const MinimapShort: Story = {
  args: { entries: sampleEntries(), mode: "minimap", width: 1100 },
};

/**
 * The navigator spans the whole chat panel: the log and the composer below it, ending just above the context bar. The
 * map reaches past the log's frame, down over the composer, to the panel's bottom.
 */
export const FullPanel: StoryObj = {
  parameters: { layout: "centered" },
  render: () => <PanelChat entries={longEntries(30)} mode="minimap" />,
  play: async ({ canvasElement }) => {
    const nav = await within(canvasElement).findByRole("navigation", {
      name: "Conversation navigator",
    });
    const frame = nav.parentElement as HTMLElement;
    const composer = canvasElement.querySelector<HTMLElement>('[data-testid="composer"]');
    await expect(composer).not.toBeNull();
    // `useBelow` wires on a frame after mount, so wait for the map to grow past the log into the composer.
    await waitFor(() => {
      expect(nav.getBoundingClientRect().bottom).toBeGreaterThan(
        frame.getBoundingClientRect().bottom + 8,
      );
    });
    // It ends at the composer's bottom, so it keeps the composer's own margin above the context bar.
    const bar = canvasElement.querySelector<HTMLElement>('[data-testid="context-bar"]');
    const barTop = (bar as HTMLElement).getBoundingClientRect().top;
    const composerMargin = barTop - (composer as HTMLElement).getBoundingClientRect().bottom;
    await expect(composerMargin).toBeGreaterThan(8);
    await expect(
      Math.abs(barTop - nav.getBoundingClientRect().bottom - composerMargin),
    ).toBeLessThan(1);
  },
};

/** A popover opened over the map draws above all of it: the navigator never shows through an overlay. */
export const PopoverOverMap: StoryObj = {
  parameters: { layout: "centered" },
  render: () => (
    <div className="flex flex-col items-start gap-2">
      <Popover defaultOpen={true}>
        <PopoverTrigger render={<button className="text-sm underline" type="button" />}>
          Comment
        </PopoverTrigger>
        <PopoverContent align="start" aria-label="Comment" className="h-60">
          Comment on this excerpt
        </PopoverContent>
      </Popover>
      <PanelChat entries={longEntries(30)} mode="minimap" />
    </div>
  ),
  play: async ({ canvasElement }) => {
    const nav = await within(canvasElement).findByRole("navigation", {
      name: "Conversation navigator",
    });
    const popup = await within(document.body).findByText("Comment on this excerpt");
    const over = nav.getBoundingClientRect();
    const box = popup.getBoundingClientRect();
    await expect(box.right).toBeGreaterThan(over.right);
    await expect(box.bottom).toBeGreaterThan(over.top + 40);
    const hit = document.elementFromPoint(over.left + over.width / 2, over.top + 20);
    await expect(popup.contains(hit)).toBe(true);
  },
};

/**
 * The contents where only the minimap's width fits (a window with the Brief open): a spine of icons, a section's
 * moments hung under it, the reader's section tinted whole, its kind and title beside an icon on hover.
 */
export const ContentsInIcons: Story = {
  args: { entries: sampleEntries(), mode: "contents", width: 900 },
  play: async ({ canvasElement }) => {
    const nav = await within(canvasElement).findByRole("navigation", {
      name: "Conversation navigator",
    });
    const lines = within(nav).getAllByRole("button", { name: /: /u });
    const first = lines[0] as HTMLElement;
    const axis = (el: Element) => {
      const box = el.getBoundingClientRect();
      return Math.round(box.left + box.width / 2);
    };
    // Every node sits on one axis, the first line at the column's top.
    const nodes = lines.map((line) => line.firstElementChild as HTMLElement);
    for (const node of nodes) {
      await expect(axis(node)).toBe(axis(nodes[0] as HTMLElement));
    }
    await expect(first.getBoundingClientRect().top - nav.getBoundingClientRect().top).toBeLessThan(
      12,
    );
    // Every line, the reader's included, is as wide as the column.
    for (const line of lines) {
      await expect(line.getBoundingClientRect().width).toBe(first.getBoundingClientRect().width);
    }
    await userEvent.hover(
      within(nav).getByRole("button", { name: /Your question: Is the minimap done/u }),
    );
    await expect(
      await within(document.body).findByText("Your question: Is the minimap done?"),
    ).toBeTruthy();
  },
};

/** A gutter a column of titles fits in: the same spine, each title beside its node, across all the gutter. */
export const ContentsTitled: Story = {
  args: { entries: longEntries(30), mode: "contents", width: 1400 },
  play: async ({ canvasElement }) => {
    const nav = await within(canvasElement).findByRole("navigation", {
      name: "Conversation navigator",
    });
    const line = within(nav).getAllByRole("button", { name: /^Your question: Question 0/u })[0];
    await expect(line?.textContent).toContain("Question 0");
  },
};

/** The four looks over the same conversation: four chats on one page, so their landmarks repeat by design. */
export const MinimapLooks: StoryObj = {
  parameters: { a11y: { config: { rules: [{ enabled: false, id: "landmark-unique" }] } } },
  render: () => (
    <div className="grid grid-cols-2 gap-6">
      {MINIMAP_LOOKS.map((look) => (
        <figure className="flex flex-col gap-2" key={look}>
          <figcaption className="flex max-w-[600px] flex-col gap-0.5">
            <span className="font-medium text-sm">{LOOK_LABELS[look].name}</span>
            <span className="text-muted-foreground text-xs">{LOOK_LABELS[look].about}</span>
          </figcaption>
          <Chat entries={longEntries(24)} look={look} mode="minimap" narrow={true} width={600} />
        </figure>
      ))}
    </div>
  ),
};

/** Too narrow for a gutter, or a phone: a button opens the contents in a sheet. */
export const Phone: Story = {
  args: { entries: sampleEntries(), mode: "contents", width: 390 },
  play: async ({ canvasElement }) => {
    await userEvent.click(
      await within(canvasElement).findByRole("button", { name: "Contents of the conversation" }),
    );
  },
};

/** A thousand sections: the contents draw only the lines in view. */
export const Long: Story = {
  args: { entries: longEntries(1000), mode: "contents", width: 1100 },
};

export const WhatTheColoursMean: StoryObj = {
  render: () => (
    <div className="w-60 rounded-lg border bg-popover p-3">
      <Legend />
    </div>
  ),
};

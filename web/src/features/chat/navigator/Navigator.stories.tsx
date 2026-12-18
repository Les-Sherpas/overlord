import type { TranscriptEntry } from "@overlord/api/events";
import type { Turn } from "@overlord/core/chat/fold";
import { longEntries, sampleEntries, turnsOfEntries } from "@overlord/core/chat/navigator/sample";
import { MINIMAP_LOOKS, type MinimapLook } from "@overlord/core/reading/reading";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { cn } from "cn";
import {
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/atoms/Popover";
import { PAGE_MARGIN } from "@/components/organisms/PageHeader";
import { FLASH } from "../flash";
import { Legend } from "./kinds";
import { LOOK_LABELS } from "./looks";
import { MINIMAP_MAX, MINIMAP_MIN, mapFillsColumn } from "./Minimap";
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

/** How long the story's server takes to answer for the page above. */
const PAGE_MS = 120;

/**
 * The conversation as the chat holds it: whole, or (`page` entries a page) its latest page first, the page above read
 * on `loadEarlier` after `PAGE_MS`, the reader kept where they read as it lands above them, as the chat keeps them.
 */
function usePaged(
  entries: readonly TranscriptEntry[],
  page: number | undefined,
  log: RefObject<HTMLDivElement | null>,
) {
  const [from, setFrom] = useState(page === undefined ? 0 : Math.max(0, entries.length - page));
  const [reading, setReading] = useState(false);
  // The first row and how far below the log's top it sat as the page above was asked for, as the chat keeps it.
  const kept = useRef<{ readonly row: Element; readonly top: number } | null>(null);
  const timer = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const loadEarlier = useCallback(() => {
    setReading(true);
    timer.current = window.setTimeout(() => {
      const row = log.current?.querySelector("[data-nav-key]");
      kept.current =
        log.current == null || row == null
          ? null
          : { row, top: row.getBoundingClientRect().top - log.current.getBoundingClientRect().top };
      setFrom((at) => Math.max(0, at - (page ?? 0)));
      setReading(false);
    }, PAGE_MS);
  }, [log, page]);
  // Paged, the reader starts at the end, as the chat opens; each page lands above without moving what they read.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `from` moving is a page landing above, what this keeps the reader through.
  useLayoutEffect(() => {
    const el = log.current;
    if (el === null || page === undefined) {
      return;
    }
    const was = kept.current;
    kept.current = null;
    el.scrollTop =
      was === null
        ? el.scrollHeight
        : el.scrollTop +
          was.row.getBoundingClientRect().top -
          el.getBoundingClientRect().top -
          was.top;
  }, [log, page, from]);
  const turns = useMemo(() => turnsOfEntries(entries.slice(from)), [entries, from]);
  return {
    held: entries.length - from,
    loadEarlier: page !== undefined && from > 0 && !reading ? loadEarlier : undefined,
    turns,
  };
}

/** A log like the chat's, inside the page's margin: rows centred in a reading column, the navigator beside it. */
function Chat({
  entries,
  width,
  mode,
  look,
  narrow = false,
  page,
}: {
  readonly entries: readonly TranscriptEntry[];
  readonly width: number;
  readonly mode: "contents" | "minimap";
  readonly look?: MinimapLook;
  /** A reading column of 24rem rather than 40rem, so four logs fit side by side with a gutter each. */
  readonly narrow?: boolean;
  /** The entries a page holds: the log holds the latest page and reads the ones above on demand; whole when unset. */
  readonly page?: number;
}) {
  const log = useRef<HTMLDivElement>(null);
  const { held, loadEarlier, turns } = usePaged(entries, page, log);
  return (
    <div
      className="flex h-[34rem] flex-col rounded-xl border bg-reading"
      data-held={held}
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
          session="Lead"
          fluid={false}
          loadEarlier={loadEarlier}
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

/** The navigator, the log and how many entries the story's chat holds, once the minimap stopped reading pages above. */
async function settledMap(canvasElement: HTMLElement) {
  const nav = await within(canvasElement).findByRole("navigation", {
    name: "Conversation navigator",
  });
  const log = within(canvasElement).getByRole("log");
  const panel = canvasElement.querySelector<HTMLElement>('[data-testid="panel"]') as HTMLElement;
  const held = () => Number(panel.dataset.held);
  // Settled: no page landed for a few of the server's answers. Timed by hand, as `waitFor` also checks on every DOM
  // change, a page landing included.
  let last = -1;
  while (held() !== last) {
    last = held();
    await new Promise((done) => setTimeout(done, PAGE_MS * 4));
  }
  return { held: last, log, nav };
}

/** The map's height at `MAP_SCALE` reaches the column's bottom. */
function fills(log: HTMLElement, nav: HTMLElement) {
  return mapFillsColumn(
    { height: log.scrollHeight, view: log.clientHeight },
    nav.getBoundingClientRect().height,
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

/** `parameters.chat`: the log the story's navigator runs beside (`Chat`'s props). */
type ChatParameters = { readonly chat: Parameters<typeof Chat>[0] };

const meta = {
  component: Navigator,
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
  render: (_args, { parameters }) => <Chat {...(parameters as ChatParameters).chat} />,
  title: "Organisms/Chat/Navigator",
} satisfies Meta<typeof Navigator>;

export default meta;
type Story = StoryObj<typeof Navigator>;

/** The table of contents in the gutter: sections and their moments, each in its kind's colour and icon. */
export const Contents: Story = {
  parameters: { chat: { entries: sampleEntries(), mode: "contents", width: 1100 } },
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
  parameters: { chat: { entries: longEntries(30), mode: "minimap", width: 1100 } },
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
  parameters: { chat: { entries: longEntries(30), mode: "minimap", width: 776 } },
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
 * A long conversation held whole: the map keeps its scale, fills the column and scrolls with the log, the cursor
 * always on screen.
 */
export const MinimapLong: Story = {
  parameters: { chat: { entries: longEntries(150), mode: "minimap", width: 1100 } },
  play: async ({ canvasElement }) => {
    const { log, nav } = await settledMap(canvasElement);
    const cursor = within(nav).getByRole("slider");
    await expect(cursor.getBoundingClientRect().height).toBeGreaterThanOrEqual(24);
    await expect(fills(log, nav)).toBe(true);
  },
};

/**
 * A long conversation of which the chat holds its latest page: the minimap reads the pages above until it fills its
 * column, and no more, while the reader stays at the end.
 */
export const MinimapLongPartlyLoaded: Story = {
  parameters: { chat: { entries: longEntries(150), mode: "minimap", page: 6, width: 1100 } },
  play: async ({ canvasElement, parameters }) => {
    const { held, log, nav } = await settledMap(canvasElement);
    await expect(fills(log, nav)).toBe(true);
    await expect(held).toBeLessThan((parameters as ChatParameters).chat.entries.length);
    // The reader still reads the end: the last row is in view.
    const last = [...log.querySelectorAll("[data-nav-key]")].at(-1) as Element;
    await expect(last.getBoundingClientRect().bottom).toBeLessThanOrEqual(
      log.getBoundingClientRect().bottom,
    );
  },
};

/** The column grows taller (a taller window): the minimap reads more pages above to fill it. */
export const MinimapGrowsTaller: Story = {
  parameters: { chat: { entries: longEntries(150), mode: "minimap", page: 6, width: 1100 } },
  play: async ({ canvasElement }) => {
    const before = await settledMap(canvasElement);
    const panel = canvasElement.querySelector<HTMLElement>('[data-testid="panel"]') as HTMLElement;
    panel.style.height = "56rem";
    await waitFor(() => expect(fills(before.log, before.nav)).toBe(true), { timeout: 15_000 });
    const after = await settledMap(canvasElement);
    await expect(after.held).toBeGreaterThan(before.held);
  },
};

/** A short conversation: drawn at the top at the same scale, blank below. */
export const MinimapShort: Story = {
  parameters: { chat: { entries: sampleEntries(), mode: "minimap", width: 1100 } },
};

/** A short conversation held a page at a time: the minimap reads every page above, then stays blank below. */
export const MinimapShortInPages: Story = {
  parameters: { chat: { entries: sampleEntries(), mode: "minimap", page: 3, width: 1100 } },
  play: async ({ canvasElement, parameters }) => {
    const { held, log, nav } = await settledMap(canvasElement);
    await expect(held).toBe((parameters as ChatParameters).chat.entries.length);
    await expect(fills(log, nav)).toBe(false);
  },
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
  parameters: { chat: { entries: sampleEntries(), mode: "contents", width: 900 } },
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
  parameters: { chat: { entries: longEntries(30), mode: "contents", width: 1400 } },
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
  parameters: { chat: { entries: sampleEntries(), mode: "contents", width: 390 } },
  play: async ({ canvasElement }) => {
    await userEvent.click(
      await within(canvasElement).findByRole("button", { name: "Contents of the conversation" }),
    );
  },
};

/** A thousand sections: the contents draw only the lines in view. */
export const Long: Story = {
  parameters: { chat: { entries: longEntries(1000), mode: "contents", width: 1100 } },
};

export const WhatTheColoursMean: StoryObj = {
  render: () => (
    <div className="w-60 rounded-lg border bg-popover p-3">
      <Legend />
    </div>
  ),
};

import { sessionModelsQuery } from "@overlord/api/chat/query";
import { type Call, type Handler, serve } from "@overlord/api/testing/fakeOverlordd";
import type { ChipServed } from "@overlord/core/chat/served";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createRef, type RefObject, useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ModelChip } from "./ModelChip";

const ROWS = [
  {
    current: true,
    id: "m1",
    name: "M1",
    provider: "a",
    thinking: ["off", "low"],
    thinkingLevel: "low",
  },
  { id: "m2", name: "M2", provider: "a" },
  {
    id: "m3",
    name: "M3",
    overContext: true,
    provider: "b",
    roles: [
      { role: "plan", label: "plan" },
      { role: "task", label: "task", auto: true },
    ],
    thinking: ["medium", "high", "xhigh", "persistent"],
    thinkingLevel: "high",
  },
];
const QUICK_ROLES = {
  recent: 0,
  rows: [
    { ...ROWS[1], role: "smol", thinkingLevel: "minimal" },
    { ...ROWS[1], role: "task", current: true, thinking: ["off", "low"] },
  ],
  total: 2,
};
const listing: Handler = ({ query }) =>
  query.query?.startsWith("@") ? QUICK_ROLES : { recent: 2, rows: ROWS, total: 4 };

let calls: Call[] = [];
let listModels = listing;
/** Lands the switch overlordd is holding (the executor form: `web/`'s lib predates `Promise.withResolvers`). */
let land: () => void = () => undefined;

beforeEach(() => {
  listModels = listing;
  calls = serve({
    "GET /api/sessions/:id/models": (call) => listModels(call),
    "POST /api/sessions/:id/model": () =>
      new Promise((resolve) => {
        land = () => resolve({ session: "q", model: "a/m1" });
      }),
  });
});

/** The picker as the composer holds it: its open state, the spy told of each change. */
function Held({
  composer,
  live,
  onOpenChange,
  open: initial,
  served,
}: {
  readonly composer: RefObject<HTMLTextAreaElement | null>;
  readonly live: string;
  readonly onOpenChange: ((open: boolean) => void) | undefined;
  readonly open: boolean;
  readonly served: ChipServed;
}) {
  const [open, setOpen] = useState(initial);
  const [query, setQuery] = useState("");
  const change = (next: boolean) => {
    onOpenChange?.(next);
    setOpen(next);
  };
  return (
    <ModelChip
      session="q"
      composer={composer}
      disabled={false}
      live={live}
      onClose={() => change(false)}
      onOpen={() => change(true)}
      open={open}
      project="/test/workspace"
      query={query}
      served={served}
      setQuery={setQuery}
      thinking="low"
    />
  );
}

function draw(
  props: {
    readonly composer?: RefObject<HTMLTextAreaElement | null>;
    readonly live?: string;
    readonly onOpenChange?: (open: boolean) => void;
    readonly open?: boolean;
    readonly served?: ChipServed;
  } = {},
) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <Held
        composer={props.composer ?? createRef()}
        live={props.live ?? "M1"}
        served={props.served ?? { mode: "chosen", served: null }}
        onOpenChange={props.onOpenChange}
        open={props.open ?? true}
      />
    </QueryClientProvider>,
  );
  return client;
}

const switches = () => calls.filter((call) => call.method === "POST");
const effort = () => screen.getByRole("combobox", { name: "Effort" });

describe("the model picker", () => {
  it("preserves OMP's row order, Recent boundary, total and annotations", async () => {
    draw();
    await screen.findAllByRole("option");
    const recent = within(screen.getByRole("group", { name: "Recent" }));
    expect(recent.getAllByRole("option").map((row) => row.textContent)).toEqual([
      "M1 a/m1 currentthinking low",
      "M2 a/m2 ",
    ]);
    const all = within(screen.getByRole("group", { name: "All models" }));
    expect(all.getByRole("option").textContent).toBe(
      "M3 b/m3 plantask (auto)thinking hightoo small for this conversation",
    );
    expect(screen.getByText(/^Showing 3 of 4/u)).toBeTruthy();
    expect(calls.find((call) => call.path.endsWith("/models"))?.query.limit).toBeUndefined();
  });

  it("keeps GPT-6.2 Sol selectable alongside a model with OMP's persistent effort", async () => {
    listModels = () => ({
      recent: 0,
      rows: [
        { id: "gpt-6.2-sol", name: "GPT-6.2 Sol", provider: "openai-codex" },
        { ...ROWS[2], thinking: ["high", "persistent"], thinkingLevel: "persistent" },
      ],
      total: 2,
    });
    draw();
    const user = userEvent.setup();
    const sol = await screen.findByRole("option", { name: /^GPT-6\.2 Sol/u });
    await user.click(screen.getByRole("option", { name: /^M3/u }));
    expect(within(effort()).getByText("persistent")).toBeTruthy();
    await user.click(sol);
    expect(screen.getByText("Not supported by this model")).toBeTruthy();
    expect(screen.queryByRole("combobox", { name: "Effort" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Switch model" }));
    await waitFor(() =>
      expect(switches().map(({ body }) => body)).toEqual([
        { modelId: "gpt-6.2-sol", provider: "openai-codex" },
      ]),
    );
    await act(async () => land());
  });

  it("stages an effort from the highlighted model and sends it only with the model switch", async () => {
    draw();
    const user = userEvent.setup();
    const options = await screen.findAllByRole("option");
    expect(within(effort()).getByText("low")).toBeTruthy();
    await user.click(effort());
    expect(
      within(await screen.findByRole("listbox", { name: "" }))
        .getAllByRole("option")
        .map((option) => option.textContent),
    ).toEqual(["off", "low"]);
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("option", { name: /^M3/u }));
    expect(within(effort()).getByText("high")).toBeTruthy();
    await user.click(effort());
    const levels = within(await screen.findByRole("listbox", { name: "" }));
    expect(levels.getAllByRole("option").map((option) => option.textContent)).toEqual([
      "medium",
      "high",
      "xhigh",
      "persistent",
    ]);
    await user.click(levels.getByRole("option", { name: "xhigh" }));
    expect(within(effort()).getByText("xhigh")).toBeTruthy();
    expect(switches()).toEqual([]);
    await user.click(options[1] as HTMLElement);
    expect(screen.queryByRole("combobox", { name: "Effort" })).toBeNull();
    await user.click(options[2] as HTMLElement);
    expect(within(effort()).getByText("high")).toBeTruthy();
    await user.click(effort());
    await user.click(await screen.findByRole("option", { name: "persistent" }));
    await user.dblClick(screen.getByRole("button", { name: "Switch model" }));
    await waitFor(() =>
      expect(switches().map(({ body }) => body)).toEqual([
        { modelId: "m3", provider: "b", thinkingLevel: "persistent" },
      ]),
    );
    await act(async () => land());
    expect(switches()).toHaveLength(1);
  });

  it("keeps an explicitly chosen first row across a reorder and can clear its override", async () => {
    const client = draw();
    const user = userEvent.setup();
    await user.click(await screen.findByRole("option", { name: /^M1/u }));
    await user.click(effort());
    await user.click(await screen.findByRole("option", { name: /^off$/u }));
    listModels = () => ({ recent: 0, rows: [ROWS[2], ROWS[0]], total: 2 });
    await act(async () => {
      await client.invalidateQueries({
        queryKey: sessionModelsQuery({
          path: { id: "q" },
          query: { project: "/test/workspace", query: "" },
        }).queryKey,
      });
    });
    expect(within(effort()).getByText("off")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Use model default" }));
    await user.click(screen.getByRole("button", { name: "Switch model" }));
    await waitFor(() =>
      expect(switches().map(({ body }) => body)).toEqual([
        { modelId: "m1", provider: "a", thinkingLevel: "inherit" },
      ]),
    );
    await act(async () => land());
  });

  it("blocks a removed draft effort after refetch until the user picks a replacement", async () => {
    const client = draw();
    const user = userEvent.setup();
    const model = await screen.findByRole("option", { name: /^M3/u });
    await user.click(model);
    await user.click(effort());
    await user.click(await screen.findByRole("option", { name: "persistent" }));
    listModels = () => ({
      recent: 0,
      rows: [{ ...ROWS[2], thinking: ["high"] }, ROWS[0]],
      total: 2,
    });
    await act(async () => {
      await client.invalidateQueries({
        queryKey: sessionModelsQuery({
          path: { id: "q" },
          query: { project: "/test/workspace", query: "" },
        }).queryKey,
      });
    });

    await screen.findByText("Effort “persistent” is unavailable for this model.");
    await user.click(screen.getByRole("combobox", { name: "Search models" }));
    await user.keyboard("{Enter}");
    expect(switches()).toEqual([]);
    await user.click(effort());
    await user.click(await screen.findByRole("option", { name: /^high$/u }));
    await user.click(screen.getByRole("button", { name: "Switch model" }));
    await waitFor(() =>
      expect(switches().map(({ body }) => body)).toEqual([
        { modelId: "m3", provider: "b", thinkingLevel: "high" },
      ]),
    );
    await act(async () => land());
  });

  it("does not turn a stale model preview or a different model's effort draft into an override", async () => {
    listModels = (call) =>
      call.query.query === "other"
        ? {
            recent: 0,
            rows: [{ ...ROWS[2], thinking: ["off", "low"], thinkingLevel: "high" }],
            total: 1,
          }
        : listing(call);
    draw();
    const user = userEvent.setup();
    await screen.findByRole("option", { name: /^M1/u });
    await user.click(effort());
    await user.click(await screen.findByRole("option", { name: "off" }));
    expect(within(effort()).getByText("off")).toBeTruthy();

    await user.type(screen.getByRole("combobox", { name: "Search models" }), "other");
    await screen.findByRole("option", { name: /^M3/u });
    expect(within(effort()).getByText("Choose effort")).toBeTruthy();
    await user.keyboard("{Enter}");

    await waitFor(() =>
      expect(switches().map(({ body }) => body)).toEqual([{ modelId: "m3", provider: "b" }]),
    );
    await act(async () => land());
  });

  it.each([
    ["smol", { role: "smol", thinkingLevel: "minimal" }],
    ["task", { role: "task" }],
  ])(
    "passes through the selected @%s role even when two roles share a model",
    async (role, payload) => {
      draw();
      const user = userEvent.setup();
      const box = await screen.findByRole("combobox", { name: "Search models" });
      await user.type(box, "@");
      await user.click(await screen.findByRole("option", { name: new RegExp(`^@${role}`, "u") }));
      expect(screen.queryByRole("combobox", { name: "Effort" })).toBeNull();
      await user.click(screen.getByRole("button", { name: "Switch model" }));
      await waitFor(() =>
        expect(switches().map(({ body }) => body)).toEqual([
          { modelId: "m2", provider: "a", ...payload },
        ]),
      );
      await act(async () => land());
    },
  );

  it("cannot select rows from the previous query while OMP is answering the current one", async () => {
    let finish: () => void = () => undefined;
    listModels = (call) =>
      call.query.query === "new"
        ? new Promise((resolve) => {
            finish = () => resolve({ recent: 0, rows: [], total: 0 });
          })
        : listing(call);
    draw();
    await screen.findAllByRole("option");
    const box = screen.getByRole("combobox", { name: "Search models" });
    fireEvent.change(box, { target: { value: "new" } });
    expect(screen.queryByRole("option")).toBeNull();
    fireEvent.keyDown(box, { key: "Enter" });
    await waitFor(() => expect(calls.some(({ query }) => query.query === "new")).toBe(true));
    await act(async () => finish());
    expect(await screen.findByText("No model matches “new”.")).toBeTruthy();
    expect(switches()).toEqual([]);
  });

  it("does not apply a cached quick role before OMP answers a reopened picker", async () => {
    const user = userEvent.setup();
    draw();
    const before = await screen.findByRole("combobox", { name: "Search models" });
    await user.type(before, "@");
    await screen.findByRole("option", { name: /^@smol/u });
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    let resolveRefresh: () => void = () => undefined;
    listModels = () =>
      new Promise((resolve) => {
        resolveRefresh = () =>
          resolve({
            recent: 0,
            rows: [{ id: "m3", name: "M3", provider: "b", role: "smol" }],
            total: 1,
          });
      });

    await user.click(screen.getByRole("button", { name: /^Model: M1\./u }));
    const reopened = await screen.findByRole("combobox", { name: "Search models" });
    expect(screen.queryByRole("option")).toBeNull();
    fireEvent.keyDown(reopened, { key: "Enter" });
    await waitFor(() => expect(calls.filter(({ query }) => query.query === "@")).toHaveLength(2));
    expect(switches()).toEqual([]);

    await act(async () => resolveRefresh());
    await screen.findByRole("option", { name: /^@smol\s*b\/m3/u });
    fireEvent.keyDown(reopened, { key: "Enter" });
    await waitFor(() =>
      expect(switches().map(({ body }) => body)).toEqual([
        { modelId: "m3", provider: "b", role: "smol" },
      ]),
    );
    await act(async () => land());
  });

  describe("by keyboard", () => {
    async function search() {
      await screen.findAllByRole("option");
      return screen.getByRole("combobox", { name: "Search models" });
    }

    it("wraps ArrowUp from the first row to the last, and Enter switches to that row's model", async () => {
      draw();
      const box = await search();
      fireEvent.keyDown(box, { key: "ArrowUp" });
      const options = screen.getAllByRole("option");
      expect(options.map((o) => o.getAttribute("aria-selected"))).toEqual([
        "false",
        "false",
        "true",
      ]);
      expect(box.getAttribute("aria-activedescendant")).toBe(options[2]?.id);
      fireEvent.keyDown(box, { key: "Enter" });
      await waitFor(() => expect(switches()).toHaveLength(1));
      expect(switches()[0]?.body).toEqual({ modelId: "m3", provider: "b" });
      await act(async () => land());
    });

    it("moves down a row at a time and wraps from the last to the first", async () => {
      draw();
      const box = await search();
      const selected = () =>
        screen.getAllByRole("option").findIndex((o) => o.getAttribute("aria-selected") === "true");
      fireEvent.keyDown(box, { key: "ArrowDown" });
      expect(selected()).toBe(1);
      fireEvent.keyDown(box, { key: "ArrowDown" });
      fireEvent.keyDown(box, { key: "ArrowDown" });
      expect(selected()).toBe(0);
    });

    it("sends nothing on the Enter that ends an IME composition", async () => {
      draw();
      const box = await search();
      fireEvent.keyDown(box, { isComposing: true, key: "Enter" });
      // Long enough for a request the key started to reach overlordd.
      await act(() => new Promise((done) => setTimeout(done, 30)));
      expect(switches()).toEqual([]);
    });
  });

  describe("closing", () => {
    /** The composer's box, outside the picker. */
    function composerBox() {
      const composer = createRef<HTMLTextAreaElement>();
      render(<textarea aria-label="Composer" ref={composer} />);
      return composer;
    }
    const chip = () => screen.getByRole("button", { name: /^Model: M1\. Thinking: low\./u });

    it("opens from its one chip, which names the model and the level", async () => {
      draw({ open: false });
      expect(chip().textContent).toBe("M1·low");
      expect(chip().dataset.tone).toBe("plain");
      fireEvent.click(chip());
      expect(await screen.findByRole("dialog", { name: "Model and thinking" })).toBeTruthy();
      expect(chip().getAttribute("aria-expanded")).toBe("true");
    });

    it("with auto routing and no request served yet, shows the selector on the auto fill", () => {
      draw({ live: "auto", open: false, served: { mode: "auto", served: null } });
      const auto = screen.getByRole("button", {
        name: /^Model: auto\. Thinking: low\. Mimic picks the model and effort; no request served yet\./u,
      });
      expect(auto.textContent).toBe("auto·low");
      expect(auto.dataset.tone).toBe("auto");
    });

    it("with auto routing, shows the model and effort that served the last request on the auto fill", async () => {
      draw({
        live: "auto",
        open: false,
        served: { mode: "auto", served: { effort: "high", model: "opus-5-5", provider: null } },
      });
      const auto = screen.getByRole("button", {
        name: /^Model: auto, Mimic auto routing\. Last request served on opus-5-5 at high\./u,
      });
      expect(auto.textContent).toBe("opus-5-5·high");
      expect(auto.dataset.tone).toBe("auto");
      await userEvent.hover(auto);
      expect((await screen.findByRole("tooltip")).textContent).toMatch(
        /^Mimic auto routing: last request served on opus-5-5 at high\n/u,
      );
    });

    it("names the fallback provider on its own fill, and drops the level of a model served with none", async () => {
      draw({
        live: "auto",
        open: false,
        served: {
          mode: "fallback",
          served: { effort: null, model: "deepseek/deepseek-v4.1-flash", provider: "OpenRouter" },
        },
      });
      const fallback = screen.getByRole("button", {
        name: /^Model: auto, Mimic auto routing\. Last request served by fallback provider OpenRouter on deepseek\/deepseek-v4\.1-flash\./u,
      });
      expect(fallback.textContent).toBe("deepseek/deepseek-v4.1-flash·OpenRouter");
      expect(fallback.dataset.tone).toBe("fallback");
      await userEvent.hover(fallback);
      expect((await screen.findByRole("tooltip")).textContent).toMatch(
        /^Mimic fell back to OpenRouter: /u,
      );
    });

    it("closes on Escape in the search, focus back on the chip", async () => {
      const onOpenChange = vi.fn();
      draw({ onOpenChange });
      fireEvent.keyDown(await screen.findByRole("combobox", { name: "Search models" }), {
        key: "Escape",
      });
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      expect(onOpenChange).toHaveBeenLastCalledWith(false);
      await waitFor(() => expect(document.activeElement).toBe(chip()));
    });

    it("closes on a click outside it", async () => {
      const onOpenChange = vi.fn();
      draw({ composer: composerBox(), onOpenChange });
      await screen.findByRole("dialog", { name: "Model and thinking" });
      const outside = screen.getByRole("textbox", { name: "Composer" });
      fireEvent.pointerDown(outside);
      fireEvent.mouseDown(outside);
      fireEvent.click(outside);
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      expect(onOpenChange).toHaveBeenLastCalledWith(false);
    });

    it("closes once the switch landed, focus back on the composer", async () => {
      const composer = composerBox();
      draw({ composer });
      fireEvent.click(await screen.findByRole("button", { name: "Switch model" }));
      await waitFor(() => expect(switches()).toHaveLength(1));
      expect(screen.getByRole("dialog")).toBeTruthy();
      await act(async () => land());
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      await waitFor(() => expect(document.activeElement).toBe(composer.current));
    });
  });

  describe("Alt+P", () => {
    /** The composer's box, and another box on the page that keeps its own Alt+P. */
    function boxes() {
      const composer = createRef<HTMLTextAreaElement>();
      render(
        <>
          <textarea aria-label="Composer" ref={composer} />
          <textarea aria-label="Another" />
        </>,
      );
      return composer;
    }
    const altP = (target: Element) =>
      fireEvent.keyDown(target, { altKey: true, code: "KeyP", key: "π" });

    it("opens the picker from the composer", () => {
      const onOpenChange = vi.fn();
      draw({ composer: boxes(), onOpenChange, open: false });
      altP(screen.getByRole("textbox", { name: "Composer" }));
      expect(onOpenChange).toHaveBeenCalledWith(true);
    });

    it("opens it from the page itself", () => {
      const onOpenChange = vi.fn();
      draw({ composer: boxes(), onOpenChange, open: false });
      altP(document.body);
      expect(onOpenChange).toHaveBeenCalledWith(true);
    });

    it("leaves another box its own Alt+P", () => {
      const onOpenChange = vi.fn();
      draw({ composer: boxes(), onOpenChange, open: false });
      altP(screen.getByRole("textbox", { name: "Another" }));
      expect(onOpenChange).not.toHaveBeenCalled();
    });
  });
});

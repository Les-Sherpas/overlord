import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import type { ChipServed } from "@overlord/core/chat/served";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createRef, type RefObject, useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ModelChip } from "./ModelChip";

/** The agent's picker rows: one plain, one quick-role row, one with roles, a thinking level and too small a window. */
const ROWS = [
  { id: "m1", name: "M1", provider: "a" },
  { id: "m2", provider: "a", role: "smol", roles: [{ label: "" }], thinkingLevel: "" },
  {
    id: "m3",
    overContext: true,
    provider: "b",
    roles: [{ label: "plan" }, { label: "task" }],
    thinkingLevel: "high",
  },
];

let calls: Call[] = [];
/** Lands the switch overlordd is holding (the executor form: `web/`'s lib predates `Promise.withResolvers`). */
let land: () => void = () => undefined;

beforeEach(() => {
  calls = serve({
    "GET /api/sessions/:id/models": () => ({ recent: 0, rows: ROWS, total: ROWS.length }),
    "GET /api/sessions/:id/thinking": () => ({
      current: "low",
      levels: ["off", "low", "high"],
      model: { name: "M1", ref: "a/m1" },
    }),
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
      query=""
      served={served}
      setQuery={() => undefined}
      thinking={{
        choose: () => undefined,
        current: "low",
        error: null,
        levels: ["off", "low", "high"],
        pending: false,
      }}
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
}

const switches = () => calls.filter((call) => call.method === "POST");

describe("the model picker", () => {
  it("says of each model its role, the roles it serves, its thinking level and a window too small", async () => {
    draw();
    const options = await screen.findAllByRole("option");
    expect(options.map((option) => option.textContent)).toEqual([
      "M1a/m1",
      "m2@smol",
      "m3used for plan, task · thinking high · too small for this conversation",
    ]);
  });

  it("switches once on a double click: a click while a switch is in flight sends nothing", async () => {
    draw();
    const [first, second] = await screen.findAllByRole("option");
    fireEvent.mouseDown(first as HTMLElement);
    await waitFor(() => expect(calls.filter((call) => call.method === "POST")).toHaveLength(1));
    fireEvent.mouseDown(first as HTMLElement);
    fireEvent.mouseDown(second as HTMLElement);
    await act(async () => land());
    expect(calls.filter((call) => call.method === "POST")).toHaveLength(1);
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
      fireEvent.keyDown(box, { key: "Enter" });
      await waitFor(() => expect(switches()).toHaveLength(1));
      expect(switches()[0]?.body).toEqual({ modelId: "m3", provider: "b", thinkingLevel: "high" });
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
      const [first] = await screen.findAllByRole("option");
      fireEvent.mouseDown(first as HTMLElement);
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

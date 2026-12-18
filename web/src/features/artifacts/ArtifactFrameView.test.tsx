import type { FrameMessage } from "@overlord/core/artifacts/lavishProtocol";
import type { Reveal } from "@overlord/core/artifacts/reveal";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { READY_MS } from "@/components/atoms/SandboxFrame";
import { ArtifactFrameView } from "./ArtifactFrameView";

const src = (n: number) =>
  `/lavish/v/c/artifact/k/index.html?artifact_load_token=tok-${n}&artifact_revision=${n}`;

const frames = () => [...document.querySelectorAll<HTMLIFrameElement>("iframe")];

/** A message from `frame`'s window, as a page posts it. */
function post(frame: HTMLIFrameElement, n: number, data: Record<string, unknown>): void {
  const event = new MessageEvent("message", {
    data: { artifact_load_token: `tok-${n}`, ...data },
  });
  Object.defineProperty(event, "source", { value: frame.contentWindow });
  act(() => {
    window.dispatchEvent(event);
  });
}

function view(
  n: number,
  extra: {
    citing?: boolean;
    readOnly?: boolean;
    onFailed?: (failed: string) => void;
    onLoad?: () => void;
    onMessage?: (message: FrameMessage, from: string) => void;
    reveal?: Reveal | null;
  } = {},
) {
  return (
    <ArtifactFrameView
      citing={extra.citing ?? false}
      frame={{ current: null }}
      onFailed={extra.onFailed ?? vi.fn()}
      onLoad={extra.onLoad ?? vi.fn()}
      onMessage={extra.onMessage ?? vi.fn()}
      readOnly={extra.readOnly ?? false}
      reveal={extra.reveal ?? null}
      scheme="light"
      src={src(n)}
      title="Billing"
    />
  );
}

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

describe("ArtifactFrameView", () => {
  it("says it is opening until the first page has loaded, and keeps that page hidden meanwhile", () => {
    render(view(1));
    expect(screen.getByRole("status").textContent).toBe("Opening the artifact…");
    expect(frames()[0]?.hasAttribute("inert")).toBe(true);
    fireEvent.load(frames()[0] as HTMLIFrameElement);
    expect(screen.queryByRole("status")).toBeNull();
    expect(frames()[0]?.hasAttribute("inert")).toBe(false);
  });

  it("loads a new src beside the page on show, and swaps once it has loaded, scrolled where it was", () => {
    const { rerender } = render(view(1));
    const [first] = frames() as [HTMLIFrameElement];
    fireEvent.load(first);
    post(first, 1, { type: "lavish:scroll", x: 0, y: 340 });
    rerender(view(2));
    const [shown, next] = frames() as [HTMLIFrameElement, HTMLIFrameElement];
    expect(shown).toBe(first);
    expect(shown.hasAttribute("inert")).toBe(false);
    expect(next.hasAttribute("inert")).toBe(true);
    const sent = vi.spyOn(next.contentWindow as Window, "postMessage");
    fireEvent.load(next);
    expect(sent).toHaveBeenCalledWith({ type: "lavish:restoreScroll", x: 0, y: 340 }, "*");
    expect(frames()).toEqual([next]);
    expect(next.hasAttribute("inert")).toBe(false);
  });

  it("reports a loaded page that never says ready, after READY_MS", () => {
    const onFailed = vi.fn();
    render(view(1, { onFailed }));
    fireEvent.load(frames()[0] as HTMLIFrameElement);
    vi.advanceTimersByTime(READY_MS - 1);
    expect(onFailed).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(onFailed).toHaveBeenCalledExactlyOnceWith(src(1));
  });

  it("does not report a page that said ready, before or after its load", () => {
    const onFailed = vi.fn();
    const { rerender } = render(view(1, { onFailed }));
    const [first] = frames() as [HTMLIFrameElement];
    post(first, 1, { type: "overlord:ready" });
    fireEvent.load(first);
    rerender(view(2, { onFailed }));
    const next = frames()[1] as HTMLIFrameElement;
    fireEvent.load(next);
    post(next, 2, { type: "overlord:ready" });
    vi.advanceTimersByTime(READY_MS * 2);
    expect(onFailed).not.toHaveBeenCalled();
  });

  it("hears a page's title only from the latest page, and not its ready or key", () => {
    const onMessage = vi.fn<(message: FrameMessage, from: string) => void>();
    const { rerender } = render(view(1, { onMessage }));
    const [first] = frames() as [HTMLIFrameElement];
    fireEvent.load(first);
    rerender(view(2, { onMessage }));
    post(first, 1, { title: "Old", type: "lavish:documentMeta" });
    post(frames()[1] as HTMLIFrameElement, 2, { title: "New", type: "lavish:documentMeta" });
    post(first, 1, { type: "overlord:ready" });
    expect(onMessage).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ title: "New" }),
      src(2),
    );
  });

  it("plays Escape and the dock's fold shortcut again on the frame, so the dock hears them, and nothing else", () => {
    const heard = vi.fn();
    render(
      // biome-ignore lint/a11y/noStaticElementInteractions: stands in for the dock, which listens on its element.
      <div onKeyDown={(event) => heard(event.key, event.code)}>{view(1)}</div>,
    );
    const frame = frames()[0] as HTMLIFrameElement;
    const key = (data: Record<string, unknown>) =>
      post(frame, 1, {
        altKey: false,
        code: "",
        ctrlKey: false,
        key: "",
        metaKey: false,
        shiftKey: false,
        type: "overlord:key",
        ...data,
      });
    key({ code: "Enter", key: "Enter" });
    key({ code: "KeyB", key: "b" });
    expect(heard).not.toHaveBeenCalled();
    key({ code: "Escape", key: "Escape" });
    key({ altKey: true, code: "KeyB", key: "∫", metaKey: true });
    expect(heard.mock.calls).toEqual([
      ["Escape", "Escape"],
      ["∫", "KeyB"],
    ]);
  });

  it("hears the bridge's picks and the scroll only from the page on show", () => {
    const onMessage = vi.fn<(message: FrameMessage, from: string) => void>();
    const { rerender } = render(view(1, { onMessage }));
    const [first] = frames() as [HTMLIFrameElement];
    fireEvent.load(first);
    rerender(view(2, { onMessage }));
    const picked = {
      rect: { height: 8, width: 30, x: 1, y: 2 },
      selector: "p",
      tag: "p",
      text: "x",
    };
    post(frames()[1] as HTMLIFrameElement, 2, { ...picked, type: "overlord:selection" });
    expect(onMessage).not.toHaveBeenCalled();
    post(first, 1, { ...picked, type: "overlord:selection" });
    post(first, 1, { type: "lavish:scroll", x: 0, y: 5 });
    expect(onMessage.mock.calls.map(([m]) => m.type)).toEqual([
      "overlord:selection",
      "lavish:scroll",
    ]);
  });

  it("tells every page whether Cite element is on, at its load and when it changes, and says when a page took over", () => {
    const onLoad = vi.fn();
    const { rerender } = render(view(1, { citing: true, onLoad }));
    const [first] = frames() as [HTMLIFrameElement];
    const sent = vi.spyOn(first.contentWindow as Window, "postMessage");
    fireEvent.load(first);
    expect(sent).toHaveBeenCalledWith({ on: true, type: "overlord:citeElement" }, "*");
    expect(onLoad).toHaveBeenCalledOnce();
    rerender(view(1, { citing: false, onLoad }));
    expect(sent).toHaveBeenLastCalledWith({ on: false, type: "overlord:citeElement" }, "*");
  });

  it("shows a cited part once a page is on show, and once per request", () => {
    let reveal: Reveal | null = null;
    const frame = { current: null as HTMLIFrameElement | null };
    const draw = () => (
      <ArtifactFrameView
        citing={false}
        frame={frame}
        onFailed={vi.fn()}
        onLoad={vi.fn()}
        onMessage={vi.fn()}
        readOnly={false}
        reveal={reveal}
        scheme="light"
        src={src(1)}
        title="Billing"
      />
    );
    reveal = { id: "art-1", selector: "#plans", seq: 1 };
    const { rerender } = render(draw());
    const [first] = frames() as [HTMLIFrameElement];
    const sent = vi.spyOn(first.contentWindow as Window, "postMessage");
    expect(sent).not.toHaveBeenCalledWith(
      expect.objectContaining({ type: "lavish:revealElement" }),
      "*",
    );
    fireEvent.load(first);
    expect(sent).toHaveBeenCalledWith({ selector: "#plans", type: "lavish:revealElement" }, "*");
    reveal = null;
    rerender(draw());
    expect(sent.mock.calls.filter(([m]) => m.type === "lavish:revealElement")).toHaveLength(1);
  });

  it("keeps an over review's page live, so it scrolls, and tells it it is read-only at its load and when that changes", () => {
    const { rerender } = render(view(1, { readOnly: true }));
    const [first] = frames() as [HTMLIFrameElement];
    const sent = vi.spyOn(first.contentWindow as Window, "postMessage");
    fireEvent.load(first);
    expect(first.hasAttribute("inert")).toBe(false);
    expect(sent).toHaveBeenCalledWith({ on: true, type: "overlord:readOnly" }, "*");
    rerender(view(1, { readOnly: false }));
    expect(sent).toHaveBeenLastCalledWith({ on: false, type: "overlord:readOnly" }, "*");
  });
});

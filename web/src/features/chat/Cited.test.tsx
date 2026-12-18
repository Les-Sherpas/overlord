import { useReveal } from "@overlord/core/artifacts/reveal";
import { artifactSource, type Citation } from "@overlord/core/chat/cite";
import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import { Cited } from "./Cited";

const openArtifact = vi.fn();
/** The dock a chip opens its artifact in; null outside the shell. */
let dock: { openArtifact: typeof openArtifact } | null = { openArtifact };
vi.mock("@/features/dock/DockProvider", () => ({ useDockOrNull: () => dock }));

/** What a chip asked the open artifact to show. */
function Revealed() {
  const reveal = useReveal("art-k3j9x2qd");
  return <output data-testid="revealed">{reveal?.selector ?? "none"}</output>;
}

const citation: Citation = {
  excerpt: "Approve as is?",
  source: { at: null, author: "Lead", key: "assistant:42" },
};

/** jsdom has no `scrollIntoView`: each call is kept with the row it scrolled. */
let scrolled: { row: Element; options: unknown }[] = [];

beforeEach(() => {
  openArtifact.mockReset();
  dock = { openArtifact };
  scrolled = [];
  Reflect.set(Element.prototype, "scrollIntoView", function (this: Element, options: unknown) {
    scrolled.push({ options, row: this });
  });
});

afterEach(() => {
  Reflect.deleteProperty(Element.prototype, "scrollIntoView");
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function draw(source: Citation = citation) {
  return render(
    <>
      <div data-cite-key="assistant:42" data-testid="row" />
      <Cited citation={source} jump={true} />
    </>,
  );
}

describe("a cited excerpt's source line", () => {
  it("scrolls to the cited message, centred and smoothly, and tints it for a moment", async () => {
    stubMatchMedia(false);
    vi.useFakeTimers();
    draw();
    fireEvent.click(screen.getByTitle("Show the cited message"));
    const row = screen.getByTestId("row");
    expect(scrolled).toEqual([{ options: { behavior: "smooth", block: "center" }, row }]);
    expect(row.dataset.flash).toBe("");
    await vi.advanceTimersByTimeAsync(1599);
    expect(row.dataset.flash).toBe("");
    await vi.advanceTimersByTimeAsync(1);
    expect(row.dataset.flash).toBeUndefined();
  });

  it("scrolls at once for one who asked for less motion", async () => {
    stubMatchMedia(true);
    draw();
    await userEvent.click(screen.getByTitle("Show the cited message"));
    expect(scrolled[0]?.options).toEqual({ behavior: "auto", block: "center" });
  });

  it("does nothing when the cited message is out of view", async () => {
    stubMatchMedia(false);
    draw({ ...citation, source: { ...citation.source, key: "assistant:gone" } });
    await userEvent.click(screen.getByTitle("Show the cited message"));
    expect(scrolled).toEqual([]);
    expect(screen.getByTestId("row").dataset.flash).toBeUndefined();
  });

  it("is no button for a citation that names no message", () => {
    stubMatchMedia(false);
    draw({ ...citation, source: { ...citation.source, key: null } });
    expect(screen.queryByTitle("Show the cited message")).toBeNull();
  });
});

describe("an artifact citation's source line", () => {
  const source = artifactSource(
    { file: "/w/.lavish/billing/index.html", id: "art-k3j9x2qd", title: "Billing options" },
    "#plans > div:nth-of-type(2)",
  );
  const part: Citation = { excerpt: "Two months free", source };

  it("names the artifact, never offering the chat jump", () => {
    render(<Cited citation={part} jump={true} />);
    expect(screen.getByText("Artifact Billing options · div")).toBeTruthy();
    expect(screen.queryByTitle("Show the cited message")).toBeNull();
  });

  it("says which part it cites, and draws no empty quote for a form with no text", () => {
    const { container } = render(<Cited citation={{ ...part, excerpt: "" }} jump={true} />);
    expect(screen.getByText("Artifact Billing options · div")).toBeTruthy();
    expect(container.querySelector("blockquote")).toBeNull();
  });

  it("opens the artifact in the dock at the cited part when pressed, in a sent message", async () => {
    render(
      <>
        <Cited citation={part} jump={true} />
        <Revealed />
      </>,
    );
    await userEvent.click(screen.getByRole("button", { name: "Artifact Billing options · div" }));
    expect(openArtifact).toHaveBeenCalledWith("art-k3j9x2qd");
    expect(screen.getByTestId("revealed").textContent).toBe("#plans > div:nth-of-type(2)");
  });

  it("is text in the composer, where nothing opens it, and outside the shell", () => {
    render(<Cited citation={part} />);
    expect(screen.queryByRole("button", { name: "Artifact Billing options · div" })).toBeNull();
    expect(screen.getByText("Artifact Billing options · div")).toBeTruthy();
    dock = null;
    render(<Cited citation={part} jump={true} />);
    expect(screen.getAllByText("Artifact Billing options · div")).toHaveLength(2);
    expect(screen.queryByRole("button", { name: "Artifact Billing options · div" })).toBeNull();
  });

  it("draws a Keep in mind note's excerpt as Markdown, a message's as plain text", () => {
    const { container, rerender } = render(
      <Cited
        citation={{
          excerpt: "**Move the server**\n- needs `go`",
          source: { id: "H", kind: "note", level: "NONE" },
        }}
      />,
    );
    expect(container.querySelector("blockquote strong")?.textContent).toBe("Move the server");
    expect(container.querySelector("blockquote li code")?.textContent).toBe("go");
    rerender(<Cited citation={{ ...citation, excerpt: "**kept**" }} />);
    expect(container.querySelector("blockquote")?.textContent).toBe("**kept**");
  });

  it("edits the note in place in the composer", async () => {
    const onComment = vi.fn();
    render(
      <Cited citation={{ ...citation, comment: "why?" }} onComment={onComment} remove={() => {}} />,
    );
    const box = screen.getByRole("textbox", { name: /Your note on the citation/u });
    expect((box as HTMLTextAreaElement).value).toBe("why?");
    await userEvent.type(box, "!");
    expect(onComment).toHaveBeenLastCalledWith("why?!");
  });
});

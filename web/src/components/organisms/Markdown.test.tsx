import { BLOCK, type TokenBlocks } from "@overlord/core/files/highlight/protocol";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { Markdown, type MarkdownImage } from "./Markdown";

/** What the highlight worker has answered: none, as in jsdom, until a test says. */
const answered = vi.hoisted(() => ({ blocks: null as TokenBlocks | null }));

vi.mock("@/lib/highlight/useHighlight", () => ({
  useHighlight: () => answered.blocks,
}));

const Thumb: MarkdownImage = ({ name, src }) => <img alt={name} src={src} />;

/** The `path` the image route is asked for by a thumbnail's picture. */
function routed(img: HTMLElement): string | null {
  const src = img.getAttribute("src") ?? "";
  const url = new URL(src, "http://workspace.test");
  return url.pathname === "/api/files/read" ? url.searchParams.get("path") : null;
}

describe("Markdown images", () => {
  it("draws a picture on the host, by path or file:// URL, from the image route", () => {
    render(
      <Markdown
        image={Thumb}
        text={"![shot](/tmp/a%20b.png) ![other](file:///Users/octocat/x.png) ![](/tmp/c.png)"}
      />,
    );
    const thumbs = screen.getAllByRole("img");
    expect(thumbs.map(routed)).toEqual(["/tmp/a b.png", "/Users/octocat/x.png", "/tmp/c.png"]);
    expect(thumbs.map((img) => img.getAttribute("alt"))).toEqual(["shot", "other", "Image"]);
  });

  it("never fetches an outside image: it is a link to it", () => {
    render(<Markdown image={Thumb} text="![chart](https://example.com/c.png?d=secret)" />);
    expect(screen.queryByRole("img")).toBeNull();
    expect(screen.getByRole("link", { name: "chart" }).getAttribute("href")).toBe(
      "https://example.com/c.png?d=secret",
    );
  });
});

describe("Markdown in the chat, with no file open", () => {
  it("leaves a relative picture a link and a relative link a link to a tab, as written", () => {
    render(
      <Markdown image={Thumb} text={"![shot](assets/a.png) [notes](docs/n.md) [top](#top)"} />,
    );
    expect(screen.queryByRole("img")).toBeNull();
    for (const [name, href] of [
      ["shot", "assets/a.png"],
      ["notes", "docs/n.md"],
      ["top", "#top"],
    ] as const) {
      const link = screen.getByRole("link", { name });
      expect(link.getAttribute("href")).toBe(href);
      expect(link.getAttribute("target")).toBe("_blank");
    }
  });
});

describe("Markdown fences", () => {
  it("colours each line from the block it falls in, and draws a line no block holds plain", () => {
    const lines = Array.from({ length: BLOCK + 2 }, (_, i) => `l${i}`);
    // Block 0 answered its first line only; block 1 its first line, which is line `BLOCK` of the fence.
    answered.blocks = [[[["ONE", 4]]], [[["TWO", 4]]]];
    try {
      render(
        <Markdown highlight={true} image={Thumb} text={`\`\`\`ts\n${lines.join("\n")}\n\`\`\``} />,
      );
      const code = screen.getByText("ONE").closest("code");
      if (code === null) {
        throw new Error("the fence has no code element");
      }
      const shown = (code.textContent ?? "").split("\n");
      expect(shown).toHaveLength(BLOCK + 3);
      expect(shown[0]).toBe("ONE");
      expect(shown[1]).toBe("l1");
      expect(shown[BLOCK - 1]).toBe(`l${BLOCK - 1}`);
      expect(shown[BLOCK]).toBe("TWO");
      expect(shown[BLOCK + 1]).toBe(`l${BLOCK + 1}`);
      expect(shown[BLOCK + 2]).toBe("");
      const coloured = [...code.querySelectorAll('span[style*="--hl-token-keyword"]')];
      expect(coloured.map((span) => span.textContent)).toEqual(["ONE", "TWO"]);
    } finally {
      answered.blocks = null;
    }
  });

  it("keeps a fence's text and inline code with highlight on, plain without a worker", () => {
    render(
      <Markdown highlight={true} image={Thumb} text={"Run `bun x`:\n\n```ts\nconst a = 1;\n```"} />,
    );
    const code = screen.getByText("const a = 1;", { exact: false });
    expect(code.tagName).toBe("CODE");
    expect(code.textContent).toBe("const a = 1;\n");
    expect(code.querySelector('span[style*="--hl-"]')).toBeNull();
    expect(screen.getByText("bun x").tagName).toBe("CODE");
  });

  it("gives a fence's code element only its own attributes, without highlight", () => {
    render(<Markdown image={Thumb} text={"```ts\nx\n```"} />);
    const code = screen.getByText("x", { exact: false });
    expect(code.tagName).toBe("CODE");
    expect(code.hasAttribute("node")).toBe(false);
  });
});

describe("Markdown code blocks", () => {
  it("copies a block's text without its closing newline, and says it copied", async () => {
    // `setup` puts its own clipboard on the page; the copy is read from it.
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, "writeText");
    render(<Markdown image={Thumb} text={"```sh\nbun x\nbun y\n```"} />);
    await user.click(screen.getByRole("button", { name: "Copy code" }));
    expect(writeText).toHaveBeenCalledWith("bun x\nbun y");
    expect(await screen.findByRole("button", { name: "Copied" })).toBeTruthy();
  });

  it.each([false, true])(
    "shows and copies a trailing blank line (tokens ready: %s)",
    async (ready) => {
      const user = userEvent.setup();
      const writeText = vi.spyOn(navigator.clipboard, "writeText");
      answered.blocks = ready ? [[[["const x = 1;", 4]]]] : null;
      try {
        const { container } = render(
          <Markdown highlight={true} image={Thumb} text={"```ts\nconst x = 1;\n\n\n```"} />,
        );
        expect(container.querySelector("pre code")?.textContent).toBe("const x = 1;\n\n\n");
        await user.click(screen.getByRole("button", { name: "Copy code" }));
        expect(writeText).toHaveBeenCalledWith("const x = 1;\n\n");
      } finally {
        answered.blocks = null;
      }
    },
  );
});

describe("Markdown file fragments", () => {
  it("scrolls to the duplicate heading named by the link, only in its own document", async () => {
    const user = userEvent.setup();
    const { container } = render(
      <>
        <Markdown dir="/first" image={Thumb} text={"## Part\n\n## Part-2"} />
        <Markdown
          dir="/second"
          image={Thumb}
          text={"[Second part](#part-2)\n\n## Part\n\n## Part-1\n\n## Part"}
        />
      </>,
    );
    const parts = screen.getAllByRole("heading", { name: /^Part$/u });
    const target = parts[2];
    if (target === undefined) {
      throw new Error("the duplicate heading did not render");
    }
    const scroll = vi.fn();
    Object.defineProperty(target, "scrollIntoView", { value: scroll });
    await user.click(screen.getByRole("link", { name: "Second part" }));
    expect(scroll).toHaveBeenCalledWith({ block: "start" });
    expect(container.querySelectorAll('[data-anchor="part-2"]')).toHaveLength(2);
  });
});

describe("Markdown safety", () => {
  for (const streaming of [false, true]) {
    it(`gives a javascript:, data: or vbscript: link no usable href${streaming ? ", streaming" : ""}`, () => {
      const { container } = render(
        <Markdown
          image={Thumb}
          streaming={streaming}
          text={
            "[a](javascript:alert(1)) [b](data:text/html,<b>x</b>) [c](vbscript:msgbox(1)) [d](JAVASCRIPT:alert(2))"
          }
        />,
      );
      const links = [...container.querySelectorAll("a")];
      expect(links.map((a) => a.textContent)).toEqual(["a", "b", "c", "d"]);
      for (const a of links) {
        expect(a.getAttribute("href") ?? "", a.textContent ?? "").toBe("");
      }
    });

    it(`keeps raw <script> and <img onerror> as text${streaming ? ", streaming" : ""}`, () => {
      const { container } = render(
        <Markdown
          image={Thumb}
          streaming={streaming}
          text={'<script>window.hit = 1</script>\n\n<img src=x onerror="window.hit = 2">'}
        />,
      );
      expect(container.querySelector("script")).toBeNull();
      expect(container.querySelector("img")).toBeNull();
      expect(container.textContent).toContain("<script>window.hit = 1</script>");
      expect(container.textContent).toContain('<img src=x onerror="window.hit = 2">');
    });
  }
});

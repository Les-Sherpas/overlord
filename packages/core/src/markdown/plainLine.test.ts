import { describe, expect, it } from "vitest";
import { plainLine } from "./plainLine";

describe("plainLine", () => {
  it("drops block and inline syntax and joins lines with a middle dot", () => {
    const note =
      "## Headline\n\n- **done**: #157 merged, see [the PR](https://x.test/p)\n- `cargo test` green\n\n1. next _step_";
    expect(plainLine(note)).toBe(
      "Headline · done: #157 merged, see the PR · cargo test green · next step",
    );
  });

  it("strips bold and keeps the emoji of a pinned status note", () => {
    expect(
      plainLine("**Mac VM pool: nearly done (FloppySagan, DappledFeynman)**\n- ✅ PR #9 merged"),
    ).toBe("Mac VM pool: nearly done (FloppySagan, DappledFeynman) · ✅ PR #9 merged");
  });

  it("drops inline code marks, double-backtick ones included", () => {
    expect(plainLine("run `just check` then ``a b``")).toBe("run just check then a b");
  });

  it("keeps a link's label and a bare URL, drops an image to its alt text", () => {
    expect(plainLine("[docs](https://x.test/d) <https://x.test/a_b> ![shot](a.png)")).toBe(
      "docs https://x.test/a_b shot",
    );
  });

  it("strips nested bullets, numbers, quotes and task boxes at any depth", () => {
    expect(
      plainLine(
        "- top\n  - child\n      - deep\n    1. numbered\n> - quoted\n- [x] done\n- [ ] todo",
      ),
    ).toBe("top · child · deep · numbered · quoted · done · todo");
  });

  it("keeps a fenced block's code and drops its fences", () => {
    expect(plainLine("run:\n```sh\nls -la\n```")).toBe("run: · ls -la");
  });

  it("keeps snake_case words and bare URLs whole", () => {
    expect(plainLine("see my_var_name at https://x.test/a_b_c")).toBe(
      "see my_var_name at https://x.test/a_b_c",
    );
  });

  it("skips empty lines and is empty for blank text", () => {
    expect(plainLine("a\n\n \n\nb")).toBe("a · b");
    expect(plainLine(" \n\n ")).toBe("");
  });
});

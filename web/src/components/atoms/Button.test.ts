import { describe, expect, it } from "vitest";
import { type ButtonSize, buttonVariants } from "@/components/atoms/Button";

const BOXED_SIZES: readonly ButtonSize[] = ["inline", "dense", "control", "hero"];

describe("Button sizes", () => {
  it("make every boxed size a 44px target under a coarse pointer", () => {
    for (const size of BOXED_SIZES) {
      for (const iconOnly of [false, true]) {
        const classes = buttonVariants({ size, iconOnly });
        // `control` reads `--header-control-h`, which the token raises to 44px on touch (tokens.css).
        const touch =
          size === "control" ? /\b(?:h|size)-header-control\b/u : /pointer-coarse:(?:h|size)-11\b/u;
        expect(classes, `${size}${iconOnly ? " icon-only" : ""}`).toMatch(touch);
      }
    }
  });

  it("lets a caller's class win over the variant's", () => {
    expect(buttonVariants({ variant: "outline", className: "bg-warn-soft" })).toContain(
      "bg-warn-soft",
    );
    expect(buttonVariants({ variant: "outline", className: "bg-warn-soft" })).not.toContain(
      "bg-card",
    );
  });

  it("gives `row` and `bare` no box, so the caller's layout is the whole look", () => {
    expect(buttonVariants({ variant: "bare" })).not.toContain("rounded-lg");
    expect(buttonVariants({ variant: "row" })).not.toContain("h-header-control");
  });
});

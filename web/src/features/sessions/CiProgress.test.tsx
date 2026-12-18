import type { CheckRun, LinkChecks } from "@overlord/api/client/types.gen";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { CiProgress } from "./CiProgress";

afterEach(cleanup);

const NOW_S = Math.floor(Date.now() / 1000);

function run(name: string, state: CheckRun["state"], usual: number | null = null): CheckRun {
  return {
    finished: state === "passed" || state === "failed" ? NOW_S - 30 : null,
    name,
    started: state === "queued" ? null : NOW_S - 60,
    state,
    usual,
  };
}

function checksOf(runs: CheckRun[]): LinkChecks {
  return { fail: [], head: "h", ignored: 0, pass: 0, pending: 0, runs };
}

describe("a compact CI progress", () => {
  it("says the time left when known and never also the time elapsed", () => {
    render(
      <CiProgress
        checks={checksOf([run("fmt", "passed"), run("rust", "running", 600)])}
        compact
        kind="branch"
      />,
    );
    const text = screen.getByRole("button").textContent ?? "";
    expect(text).toContain("1/2");
    expect(text).toMatch(/~\d+m left/u);
    expect(text).not.toMatch(/\d+s\b(?!.*left)/u);
  });

  it("says the time elapsed when no estimate is known", () => {
    render(
      <CiProgress
        checks={checksOf([run("fmt", "passed"), run("rust", "running")])}
        compact
        kind="branch"
      />,
    );
    expect(screen.getByRole("button").textContent).toMatch(/1\/2.*1m/u);
  });

  it("names the one failed check, and counts several", () => {
    const { rerender } = render(
      <CiProgress
        checks={checksOf([run("fmt", "passed"), run("lint", "failed")])}
        compact
        kind="branch"
      />,
    );
    expect(screen.getByRole("button").textContent).toContain("lint failed");
    rerender(
      <CiProgress
        checks={checksOf([run("web", "failed"), run("lint", "failed")])}
        compact
        kind="branch"
      />,
    );
    expect(screen.getByRole("button").textContent).toContain("2 failed");
  });
});

describe("a CI progress by kind", () => {
  it.each([
    ["branch", "branch CI", "info", "bg-primary"],
    ["main", "main CI", "accent", "bg-accent-foreground"],
    ["queue", "queue build", "purple", "bg-purple"],
  ] as const)(
    "labels a %s bar %s and tones it from its own tokens",
    (kind, label, variant, fill) => {
      render(<CiProgress checks={checksOf([run("rust", "running")])} kind={kind} still />);
      const bar = screen.getByRole("button");
      expect(bar.getAttribute("data-kind")).toBe(kind);
      expect(bar.getAttribute("aria-label")).toContain(label);
      const chip = bar.querySelector('[data-slot="ci-kind"]');
      expect(chip?.textContent).toBe(label);
      expect(chip?.getAttribute("data-variant")).toBe(variant);
      expect(bar.querySelector('[data-state="running"]')?.className).toContain(fill);
    },
  );
});

import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { TargetLine } from "./TargetLine";

const IDLE = { activity: null, busy: false, startedAt: null, stopped: false } as const;
const BUSY = { activity: "bash: just test", busy: true, startedAt: null, stopped: false } as const;

describe("the line over the composer", () => {
  it("names the recipient and its state at the desk", () => {
    const { container } = render(<TargetLine session="Lead" turn={IDLE} />);
    expect(container.textContent).toBe("ToLeadbetween turns");
  });

  it("is not drawn on a phone between turns, where the head already says it", () => {
    const { container } = render(<TargetLine phone session="Lead" turn={IDLE} />);
    expect(container.textContent).toBe("");
  });

  it("says only what the agent is doing on a phone while a turn runs", () => {
    const { container } = render(<TargetLine phone session="Lead" turn={BUSY} />);
    expect(container.textContent).toBe("bash: just test");
  });
});

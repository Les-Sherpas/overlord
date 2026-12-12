import type { ToolRun } from "@overlord/core/chat/fold";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ToolCall } from "./ToolCall";

const run = (args: unknown): ToolRun => ({
  args,
  background: false,
  done: true,
  images: [],
  isError: false,
  name: "write",
  result: "ok",
});

const draw = (line: string, error: boolean, args: unknown) =>
  render(<ToolCall error={error} images={[]} line={line} result="ok" run={run(args)} />);

describe("a write to another agent", () => {
  it("draws as the IRC line `me → agent`, closed", () => {
    draw("write: agent://75372", false, { content: "done\nnext", path: "agent://75372" });
    const line = screen.getByRole("button", { name: "Message from me to agent 75372: done next" });
    expect(line.getAttribute("aria-expanded")).toBe("false");
  });

  it("stays a tool call when it failed, or when it is a file write", () => {
    const failed = draw("write: agent://75372", true, { content: "x" });
    expect(screen.queryByRole("button", { name: /^Message from/u })).toBeNull();
    expect(screen.getByRole("button", { name: /write: agent:\/\/75372/u })).toBeDefined();
    failed.unmount();
    draw("write: src/a.ts", false, { content: "x", path: "src/a.ts" });
    expect(screen.queryByRole("button", { name: /^Message from/u })).toBeNull();
    expect(screen.getByRole("button", { name: /write: src\/a\.ts/u })).toBeDefined();
  });
});

describe("a tool call", () => {
  it("opens by itself when it failed, so the failure is in view; a call that went well stays closed", () => {
    const failed = render(
      <ToolCall error images={[]} line="bash: just test" result="1 failed" run={undefined} />,
    );
    expect(screen.getByRole("button", { name: /^bash: just test failed/u }).ariaExpanded).toBe(
      "true",
    );
    expect(screen.getByText("1 failed", { selector: "p" })).toBeDefined();
    failed.unmount();
    render(<ToolCall error={false} images={[]} line="bash: ls" result="ok" run={undefined} />);
    expect(screen.getByRole("button", { name: "bash: ls" }).ariaExpanded).toBe("false");
  });

  it("draws a short one-line result as plain text and a long one in a box", async () => {
    const user = userEvent.setup();
    const { container } = render(
      <ToolCall error={false} images={[]} line="bash: ls" result={"a\nb"} run={undefined} />,
    );
    await user.click(screen.getByRole("button", { name: "bash: ls" }));
    expect(container.querySelector("pre")?.textContent).toBe("a\nb");
  });
});

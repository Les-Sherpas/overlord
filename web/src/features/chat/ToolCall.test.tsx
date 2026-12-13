import type { ToolRun } from "@overlord/core/chat/fold";
import type { IrcSent } from "@overlord/core/chat/irc";
import { IrcNamesContext } from "@overlord/core/chat/ircNames";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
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

/** Ann's chat, in a workspace where Lead's omp runs as pid 75372. */
const annsChat = ({ children }: { readonly children: ReactNode }) => (
  <IrcNamesContext.Provider value={{ pids: new Map([[75372, "Lead"]]), self: "Ann" }}>
    {children}
  </IrcNamesContext.Provider>
);

const draw = (line: string, error: boolean, sent: IrcSent | null) =>
  render(<ToolCall error={error} images={[]} line={line} result="ok" run={run({})} sent={sent} />, {
    wrapper: annsChat,
  });

describe("a write to another agent", () => {
  it("draws as the IRC line `Ann → Lead`, closed, the recipient named by the session its pid is", () => {
    draw("write: agent://75372", false, { pid: 75372, text: "done\nnext" });
    const line = screen.getByRole("button", { name: "Message from Ann to Lead: done next" });
    expect(line.getAttribute("aria-expanded")).toBe("false");
  });

  it("names a pid no session of the workspace holds as `agent <pid>`", () => {
    draw("write: agent://4242", false, { pid: 4242, text: "hi" });
    expect(
      screen.getByRole("button", { name: "Message from Ann to agent 4242: hi" }),
    ).toBeDefined();
  });

  it("addressed by name draws as the same IRC line, the recipient named as written", () => {
    draw("write: agent://ReviewOverlord52", false, {
      name: "ReviewOverlord52",
      text: "Review #58.",
    });
    expect(
      screen.getByRole("button", { name: "Message from Ann to ReviewOverlord52: Review #58." }),
    ).toBeDefined();
    expect(screen.queryByText(/write/u)).toBeNull();
  });

  it("addressed by name and failed stays a tool call naming its recipient", () => {
    draw("write: agent://ReviewOverlord52", true, { name: "ReviewOverlord52", text: "x" });
    expect(screen.queryByRole("button", { name: /^Message from/u })).toBeNull();
    expect(screen.getByRole("button", { name: /^write: ReviewOverlord52/u })).toBeDefined();
  });

  it("without its words stays a tool call naming its recipient by the pid it has no more", () => {
    render(
      <ToolCall
        error={false}
        images={[]}
        line="write: agent://75372"
        result="ok"
        run={undefined}
        sent={null}
      />,
      { wrapper: annsChat },
    );
    expect(screen.getByRole("button", { name: "write: agent://75372" })).toBeDefined();
  });

  it("stays a tool call naming its recipient when it failed, or when it is a file write", () => {
    const failed = draw("write: agent://75372", true, { pid: 75372, text: "x" });
    expect(screen.queryByRole("button", { name: /^Message from/u })).toBeNull();
    expect(screen.getByRole("button", { name: /^write: Lead/u })).toBeDefined();
    expect(screen.queryByText(/75372/u)).toBeNull();
    failed.unmount();
    draw("write: src/a.ts", false, null);
    expect(screen.queryByRole("button", { name: /^Message from/u })).toBeNull();
    expect(screen.getByRole("button", { name: /write: src\/a\.ts/u })).toBeDefined();
  });
});

describe("a tool call", () => {
  it("opens by itself when it failed, so the failure is in view; a call that went well stays closed", () => {
    const failed = render(
      <ToolCall
        error
        images={[]}
        line="bash: just test"
        result="1 failed"
        run={undefined}
        sent={null}
      />,
    );
    expect(screen.getByRole("button", { name: /^bash: just test failed/u }).ariaExpanded).toBe(
      "true",
    );
    expect(screen.getByText("1 failed", { selector: "p" })).toBeDefined();
    failed.unmount();
    render(
      <ToolCall
        error={false}
        images={[]}
        line="bash: ls"
        result="ok"
        run={undefined}
        sent={null}
      />,
    );
    expect(screen.getByRole("button", { name: "bash: ls" }).ariaExpanded).toBe("false");
  });

  it("draws a short one-line result as plain text and a long one in a box", async () => {
    const user = userEvent.setup();
    const { container } = render(
      <ToolCall
        error={false}
        images={[]}
        line="bash: ls"
        result={"a\nb"}
        run={undefined}
        sent={null}
      />,
    );
    await user.click(screen.getByRole("button", { name: "bash: ls" }));
    expect(container.querySelector("pre")?.textContent).toBe("a\nb");
  });
});

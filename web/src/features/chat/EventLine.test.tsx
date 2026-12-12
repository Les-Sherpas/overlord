import { type OpenRows, OpenRowsContext, openRows } from "@overlord/core/chat/openRows";
import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { InfoIcon } from "lucide-react";
import { describe, expect, it } from "vitest";
import { EventLine } from "./EventLine";

const body = <p>the whole message</p>;

describe("an event line", () => {
  it("is a plain line, not a tab stop, when it has nothing to open", () => {
    render(<EventLine detail="Compacted the session" icon={<InfoIcon />} />);
    expect(screen.queryByRole("button")).toBeNull();
    expect(screen.getByText("Compacted the session")).toBeDefined();
  });

  it("is one toggle over the whole line, named by its words and never by its icon or time", async () => {
    const user = userEvent.setup();
    render(
      <EventLine
        body={body}
        detail="rebase, then the gate"
        icon={<InfoIcon />}
        lead="Thinking"
        time={<time>9:50 AM</time>}
      />,
    );
    const line = screen.getByRole("button", { name: "Thinking rebase, then the gate" });
    expect(line.getAttribute("aria-expanded")).toBe("false");
    // A closed body that is not findable is not drawn at all.
    expect(screen.queryByText("the whole message")).toBeNull();
    await user.click(line);
    expect(line.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText("the whole message")).toBeDefined();
    expect(line.getAttribute("aria-controls")).toBe(
      screen.getByText("the whole message").closest("[id]")?.id,
    );
  });

  it("opens and closes from the keyboard", async () => {
    const user = userEvent.setup();
    render(<EventLine body={body} icon={<InfoIcon />} lead="Thinking" />);
    await user.tab();
    await user.keyboard("{Enter}");
    expect(screen.getByRole("button").getAttribute("aria-expanded")).toBe("true");
    await user.keyboard(" ");
    expect(screen.getByRole("button").getAttribute("aria-expanded")).toBe("false");
  });

  it("keeps a findable body in the page while closed, and opens when the browser's find reaches it", () => {
    render(<EventLine body={body} findable icon={<InfoIcon />} lead="Message" />);
    const text = screen.getByText("the whole message");
    expect(text.closest("[hidden]")?.getAttribute("hidden")).toBe("until-found");
    act(() => {
      text.closest("[hidden]")?.dispatchEvent(new Event("beforematch"));
    });
    expect(screen.getByRole("button").getAttribute("aria-expanded")).toBe("true");
    expect(text.closest("[hidden]")).toBeNull();
  });

  it("opens by itself when told, until closed by hand", async () => {
    const user = userEvent.setup();
    render(<EventLine body={body} defaultOpen icon={<InfoIcon />} lead="bash" />);
    expect(screen.getByRole("button").getAttribute("aria-expanded")).toBe("true");
    await user.click(screen.getByRole("button"));
    expect(screen.getByRole("button").getAttribute("aria-expanded")).toBe("false");
  });

  it("says its words once: an opened line drops the detail its body repeats", async () => {
    const user = userEvent.setup();
    render(<EventLine body={body} detail="excerpt" detailInBody icon={<InfoIcon />} lead="Hi" />);
    expect(screen.getByRole("button").textContent).toContain("excerpt");
    await user.click(screen.getByRole("button"));
    expect(screen.getByRole("button").textContent).not.toContain("excerpt");
  });
});

describe("an event line whose detail is all there is", () => {
  it("toggles between one cut line and its words in full, with no body of its own", async () => {
    const user = userEvent.setup();
    render(<EventLine detail="a long notice" icon={<InfoIcon />} wraps />);
    const line = screen.getByRole("button", { name: "a long notice" });
    expect(line.getAttribute("aria-expanded")).toBe("false");
    expect(line.getAttribute("aria-controls")).toBeNull();
    expect(screen.getByText("a long notice").className).toContain("truncate");
    await user.click(line);
    expect(line.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText("a long notice").className).not.toContain("truncate");
  });
});

describe("the open state of the transcript's lines", () => {
  const draw = (rows: OpenRows) =>
    render(
      <OpenRowsContext.Provider value={rows}>
        <EventLine body={body} icon={<InfoIcon />} lead="One" openKey="k1" />
        <EventLine body={<p>inside</p>} icon={<InfoIcon />} lead="Two" openKey="k2" />
      </OpenRowsContext.Provider>,
    );
  const states = () => screen.getAllByRole("button").map((b) => b.getAttribute("aria-expanded"));

  it("follows the Details switch on every line, until one is opened or closed by hand", async () => {
    const user = userEvent.setup();
    draw(openRows(true));
    expect(states()).toEqual(["true", "true"]);
    await user.click(screen.getByRole("button", { name: "One" }));
    expect(states()).toEqual(["false", "true"]);
  });

  it("keeps a line's state under its key when it is drawn again", async () => {
    const user = userEvent.setup();
    const rows = openRows(false);
    const first = draw(rows);
    await user.click(screen.getByRole("button", { name: "Two" }));
    first.unmount();
    draw(rows);
    expect(states()).toEqual(["false", "true"]);
  });
});

import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { stubMatchMedia } from "@/test/matchMedia";
import { PendingDock } from "./PendingDock";

const CONTENT = <p>The approval's whole command</p>;

/** An item that opens a dialog of its own, as an ask's row opens the ask's form. */
function AskItem() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button onClick={() => setOpen(true)} type="button">
        Answer Lead
      </button>
      <Dialog onOpenChange={setOpen} open={open}>
        <DialogContent>
          <DialogTitle>How should the release go out?</DialogTitle>
        </DialogContent>
      </Dialog>
    </>
  );
}

/** Whether `text` is drawn: in the page and inside nothing hidden. */
function drawn(text: string): boolean {
  const node = screen.queryByText(text);
  return node !== null && node.closest("[hidden]") === null;
}

describe("PendingDock", () => {
  it("on a phone is one bar with the count, and its items stay out of the page until it is tapped", async () => {
    stubMatchMedia(true);
    render(
      <PendingDock count={5} line="2 asks · Ann stalled · 2 approvals">
        {CONTENT}
      </PendingDock>,
    );
    const bar = screen.getByRole("button", { name: /^Needs you: 2 asks/u });
    expect(bar.textContent).toContain("5");
    expect(drawn("The approval's whole command")).toBe(false);
    await userEvent.click(bar);
    const sheet = await screen.findByRole("dialog");
    expect(within(sheet).getByText("The approval's whole command")).toBeTruthy();
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(drawn("The approval's whole command")).toBe(false);
  });

  it("draws nothing while nothing waits, at any size", () => {
    for (const phone of [true, false]) {
      stubMatchMedia(phone);
      const { container, unmount } = render(
        <PendingDock count={0} line="">
          {CONTENT}
        </PendingDock>,
      );
      expect(container.textContent).toBe("");
      unmount();
    }
  });

  it("at the desk is one bar too, whose items open under it and close again in one tap", async () => {
    stubMatchMedia(false);
    render(
      <PendingDock count={5} line="2 asks · 3 approvals">
        {CONTENT}
      </PendingDock>,
    );
    const bar = screen.getByRole("button", { name: /^Needs you: 2 asks · 3 approvals\. Show/u });
    expect(bar.getAttribute("aria-expanded")).toBe("false");
    expect(drawn("The approval's whole command")).toBe(false);
    await userEvent.click(bar);
    expect(bar.getAttribute("aria-expanded")).toBe("true");
    const region = screen.getByRole("region", { name: "What needs you" });
    expect(within(region).getByText("The approval's whole command")).toBeTruthy();
    await userEvent.click(bar);
    expect(drawn("The approval's whole command")).toBe(false);
  });

  for (const phone of [true, false]) {
    it(`${phone ? "on a phone" : "at the desk"} folds under a dialog an item opens, so closing it gives the whole chat back`, async () => {
      stubMatchMedia(phone);
      render(
        <PendingDock count={1} line="1 ask">
          <AskItem />
        </PendingDock>,
      );
      await userEvent.click(screen.getByRole("button", { name: /^Needs you: 1 ask/u }));
      await userEvent.click(await screen.findByRole("button", { name: "Answer Lead" }));
      const form = await screen.findByRole("dialog", { name: "How should the release go out?" });
      await waitFor(() => expect(drawn("Answer Lead")).toBe(false));
      await userEvent.click(within(form).getByRole("button", { name: "Close" }));
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      expect(drawn("Answer Lead")).toBe(false);
    });
  }
});

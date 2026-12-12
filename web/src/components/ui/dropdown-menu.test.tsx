import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "./dropdown-menu";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

/** A menu with one submenu, whose trigger carries an explanation under its name, as a touch menu draws it. */
function Postpone({ label }: { readonly label?: string }) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger>Actions</DropdownMenuTrigger>
      <DropdownMenuContent>
        <DropdownMenuItem>Done</DropdownMenuItem>
        <DropdownMenuSub>
          <DropdownMenuSubTrigger {...(label === undefined ? {} : { label })}>
            Postpone<span>Hide this todo for a while.</span>
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent>
            <DropdownMenuItem>1 hour</DropdownMenuItem>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** Opens the menu, then its submenu's sheet; answers the sheet. */
async function openSheet(): Promise<HTMLElement> {
  await userEvent.click(screen.getByRole("button", { name: "Actions" }));
  // A finger's tap, as a phone opens it: no hover first.
  await userEvent.pointer({
    keys: "[TouchA]",
    target: await screen.findByRole("menuitem", { name: /Postpone/u }),
  });
  await screen.findByRole("menuitem", { name: "1 hour" });
  const sheet = document.querySelector<HTMLElement>("[data-slot=dropdown-menu-sub-content]");
  if (sheet === null) throw new Error("no submenu sheet");
  return sheet;
}

describe("DropdownMenu on a phone", () => {
  it("heads a submenu's sheet with its trigger's `label`, not every word the trigger draws", async () => {
    stubMatchMedia(true);
    render(<Postpone label="Postpone" />);
    const sheet = await openSheet();
    expect(sheet.firstElementChild?.textContent).toBe("Postpone");
  });

  it("heads a submenu's sheet with its trigger's text when it has no `label`", async () => {
    stubMatchMedia(true);
    render(<Postpone />);
    const sheet = await openSheet();
    expect(sheet.firstElementChild?.textContent).toBe("PostponeHide this todo for a while.");
  });

  it("closes the whole menu on one tap outside a submenu's sheet", async () => {
    stubMatchMedia(true);
    render(<Postpone />);
    await openSheet();
    const backdrops = document.querySelectorAll<HTMLElement>("[data-slot=dropdown-menu-backdrop]");
    expect(backdrops).toHaveLength(2);
    await userEvent.pointer({ keys: "[TouchA]", target: backdrops[1] as HTMLElement });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  });
});

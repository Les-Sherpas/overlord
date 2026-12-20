import type { Builtins } from "@overlord/core/chat/useBuiltins";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { AttachMenu, ChatViewItems, MoreMenu } from "./ComposerMenus";

function builtins(): Builtins {
  return { run: vi.fn() } as unknown as Builtins;
}

const VIEW = (
  <ChatViewItems details={false} onDetails={vi.fn()} project="/w" session="Lead" terminal={false} />
);

async function open(name: string) {
  await userEvent.setup().click(screen.getByRole("button", { name }));
}

describe("the composer's … door", () => {
  it("is not drawn for a stopped session when it has no view to offer", () => {
    const { container } = render(<MoreMenu builtins={builtins()} live={false} stopped />);
    expect(container.textContent).toBe("");
  });

  it("offers only the chat's view on a phone while the session is stopped", async () => {
    render(<MoreMenu builtins={builtins()} live={false} stopped view={VIEW} />);
    await open("More chat actions");
    expect(await screen.findByRole("menuitemcheckbox", { name: "Details" })).toBeTruthy();
    expect(screen.queryByRole("menuitem", { name: /Rewind/u })).toBeNull();
  });

  it("keeps the view usable and greys the conversation's actions while the session does not answer", async () => {
    render(<MoreMenu builtins={builtins()} live={false} stopped={false} view={VIEW} />);
    await open("More chat actions");
    expect(
      (await screen.findByRole("menuitemcheckbox", { name: "Navigator" })).getAttribute(
        "aria-disabled",
      ),
    ).toBeNull();
    expect(screen.getByRole("menuitem", { name: /Rewind/u }).getAttribute("aria-disabled")).toBe(
      "true",
    );
  });

  it("holds the Navigator, Details and the system prompt at the desk, with Terminal left to the head", async () => {
    render(<MoreMenu builtins={builtins()} live stopped={false} view={VIEW} />);
    await open("More chat actions");
    expect(await screen.findByRole("menuitemcheckbox", { name: "Navigator" })).toBeTruthy();
    expect(screen.getByRole("menuitemcheckbox", { name: "Details" })).toBeTruthy();
    expect(screen.queryByRole("menuitem", { name: "Open a terminal" })).toBeNull();
  });

  it("offers Open a terminal where the head has no Terminal button", async () => {
    render(
      <MoreMenu
        builtins={builtins()}
        live
        stopped={false}
        view={
          <ChatViewItems details={false} onDetails={vi.fn()} project="/w" session="Lead" terminal />
        }
      />,
    );
    await open("More chat actions");
    expect(await screen.findByRole("menuitem", { name: "Open a terminal" })).toBeTruthy();
  });

  it("switches Details from its row", async () => {
    const onDetails = vi.fn();
    render(
      <MoreMenu
        builtins={builtins()}
        live
        stopped={false}
        view={
          <ChatViewItems
            details
            onDetails={onDetails}
            project="/w"
            session="Lead"
            terminal={false}
          />
        }
      />,
    );
    await open("More chat actions");
    await userEvent.setup().click(await screen.findByRole("menuitemcheckbox", { name: "Details" }));
    expect(onDetails).toHaveBeenCalledWith(false, expect.anything());
  });
});

describe("the composer's attach door", () => {
  it("words overlordd's upload cap in whole megabytes", async () => {
    render(<AttachMenu disabled={false} onPick={vi.fn()} />);
    const door = screen.getByRole("button", { name: "Attach a file" });
    await userEvent.hover(door);
    expect((await screen.findByRole("tooltip")).textContent).toBe(
      "Attach an image, a video or any file up to 100 MB (or paste or drop one)",
    );
    await userEvent.unhover(door);
    await open("Attach a file");
    expect((await screen.findByRole("menuitem", { name: /File or video/u })).textContent).toBe(
      "File or videoup to 100 MB",
    );
  });
});

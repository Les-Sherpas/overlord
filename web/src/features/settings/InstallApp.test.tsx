import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { captureInstallPrompt } from "@/pwa";
import { stubMatchMedia } from "@/test/matchMedia";
import { InstallApp } from "./InstallApp";

beforeAll(() => {
  captureInstallPrompt();
});

afterEach(() => {
  window.dispatchEvent(new Event("appinstalled"));
  vi.unstubAllGlobals();
});

/** The browser offers to install; the owner answers `outcome`. */
function offer(outcome: "accepted" | "dismissed"): void {
  const event = new Event("beforeinstallprompt", { cancelable: true });
  Object.assign(event, {
    prompt: () => Promise.resolve(),
    userChoice: Promise.resolve({ outcome }),
  });
  act(() => {
    window.dispatchEvent(event);
  });
}

describe("the Install app pane", () => {
  it("says the app is installed when it runs as one", () => {
    stubMatchMedia(true);
    render(<InstallApp />);
    expect(screen.getByText(/running as an installed app/u)).toBeTruthy();
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("opens the browser's install dialog where the browser offered one", async () => {
    render(<InstallApp />);
    offer("dismissed");
    await userEvent.click(screen.getByRole("button", { name: "Install Overlord" }));
    expect((await screen.findByRole("status")).textContent).toMatch(/Not installed/u);
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("points an iPhone at Safari's Share menu", () => {
    vi.stubGlobal("navigator", {
      ...navigator,
      userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0)",
    });
    render(<InstallApp />);
    expect(screen.getByText(/tap Share, then Add to Home Screen/u)).toBeTruthy();
  });

  it("points any other browser at its own install action", () => {
    render(<InstallApp />);
    expect(screen.getByText(/browser's install action/u)).toBeTruthy();
  });
});

import { builtinTheme } from "@overlord/core/theme/builtins";
import { exportThemeYaml } from "@overlord/core/theme/themeExport";
import { CUSTOM_THEMES_KEY } from "@overlord/core/theme/themeStore";
import type { Theme } from "@overlord/core/theme/themeTokens";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { colourThemesNow, keepColourTheme } from "./colourTheme";
import { ThemeSection } from "./ThemeSection";

const DUSK = `name: Dusk\ntokens:\n  dark:\n    primary: "#b48cf2"\n`;

function file(text: string, name = "dusk.yaml"): File {
  return new File([text], name, { type: "text/yaml" });
}

async function importing(text: string): Promise<void> {
  await userEvent.upload(screen.getByTestId("theme-file"), file(text));
}

function pendingText(file: File): (result: string | Error) => void {
  let finish: (result: string | Error) => void;
  vi.spyOn(file, "text").mockReturnValue(
    new Promise((resolve, reject) => {
      finish = (result) => {
        if (typeof result === "string") {
          resolve(result);
        } else {
          reject(result);
        }
      };
    }),
  );
  return (result) => finish(result);
}

beforeEach(() => {
  render(<ThemeSection />);
});

afterEach(() => {
  localStorage.clear();
  vi.restoreAllMocks();
});

describe("ThemeSection", () => {
  it("chooses a built-in theme from the select", async () => {
    await userEvent.click(screen.getByRole("combobox"));
    await userEvent.click(await screen.findByRole("option", { name: "Soft green" }));
    await waitFor(() => expect(colourThemesNow().active.id).toBe("soft-green"));
    expect((screen.getByRole("button", { name: "Remove" }) as HTMLButtonElement).disabled).toBe(
      true,
    );
  });

  it("imports a theme, switches to it and lists it", async () => {
    await importing(DUSK);
    await waitFor(() => expect(colourThemesNow().active.id).toBe("dusk"));
    expect(colourThemesNow().active.dark.primary).toBe("#b48cf2");
    await waitFor(() => expect(screen.getByRole("status").textContent).toContain("Imported Dusk"));
    expect((screen.getByRole("button", { name: "Remove" }) as HTMLButtonElement).disabled).toBe(
      false,
    );
  });

  it("shows each problem of a rejected file with its line, and keeps what was chosen", async () => {
    await importing(
      "name: Bad\ntokens:\n  dark:\n    primary: url(https://evil.example/x)\n    nope: '#fff'\n",
    );
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText("dusk.yaml was not imported")).toBeTruthy();
    expect(alert.textContent).toContain("line 4, tokens.dark.primary:");
    expect(alert.textContent).toContain('line 5, tokens.dark.nope: unknown token "nope"');
    expect(colourThemesNow().active.id).toBe("blue");
    expect(localStorage.getItem(CUSTOM_THEMES_KEY)).toBeNull();
  });

  it("does not apply an older file that finishes reading last", async () => {
    const slow = file(DUSK, "slow.yaml");
    const finishRead = pendingText(slow);
    const input = screen.getByTestId("theme-file");
    await userEvent.upload(input, slow);
    await userEvent.upload(input, file(DUSK.replace("Dusk", "Dawn"), "latest.yaml"));
    expect(await screen.findByText("Imported Dawn and switched to it.")).toBeTruthy();

    await act(async () => finishRead(DUSK));

    expect(colourThemesNow().active.id).toBe("dawn");
    expect(colourThemesNow().customs.map((theme) => theme.id)).toEqual(["dawn"]);
  });

  it("reports an unreadable file and lets the user retry it", async () => {
    const unreadable = file(DUSK);
    vi.spyOn(unreadable, "text").mockRejectedValueOnce(
      new DOMException("Unavailable", "NotReadableError"),
    );

    await userEvent.upload(screen.getByTestId("theme-file"), unreadable);

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("dusk.yaml was not imported");
    expect(alert.textContent).toContain("This browser could not read the file.");
    expect(colourThemesNow().active.id).toBe("blue");

    await userEvent.upload(screen.getByTestId("theme-file"), unreadable);
    expect(await screen.findByText("Imported Dusk and switched to it.")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("does not show a read failure from a superseded file", async () => {
    const slow = file(DUSK, "slow.yaml");
    const finishRead = pendingText(slow);
    await userEvent.upload(screen.getByTestId("theme-file"), slow);
    await importing(DUSK);
    expect(await screen.findByText("Imported Dusk and switched to it.")).toBeTruthy();

    await act(async () => finishRead(new DOMException("Unavailable", "NotReadableError")));

    expect(screen.queryByRole("alert")).toBeNull();
    expect(colourThemesNow().active.id).toBe("dusk");
  });

  it("confirms replacement of a theme added while the file is being read", async () => {
    const incoming = file(DUSK);
    const finishRead = pendingText(incoming);
    const existing = builtinTheme("monochrome");
    if (existing === undefined) {
      throw new Error("Missing built-in monochrome theme");
    }
    await userEvent.upload(screen.getByTestId("theme-file"), incoming);
    act(() => {
      keepColourTheme({ ...existing, id: "dusk", name: "Dusk" });
    });
    await act(async () => finishRead(DUSK));

    expect(await screen.findByText("Replace Dusk?")).toBeTruthy();
    expect(colourThemesNow().active.dark.primary).toBe(existing.dark.primary);
  });

  it("asks before replacing an imported theme of the same name", async () => {
    await importing(DUSK);
    await waitFor(() => expect(colourThemesNow().customs).toHaveLength(1));
    await importing(DUSK.replace("#b48cf2", "#8855dd"));
    expect(await screen.findByText("Replace Dusk?")).toBeTruthy();
    expect(colourThemesNow().active.dark.primary).toBe("#b48cf2");
    await userEvent.click(screen.getByRole("button", { name: "Replace" }));
    await waitFor(() => expect(colourThemesNow().active.dark.primary).toBe("#8855dd"));
    expect(colourThemesNow().customs).toHaveLength(1);
    expect(screen.queryByText("Replace Dusk?")).toBeNull();
  });

  it("refuses a built-in's name", async () => {
    await importing(exportThemeYaml(builtinTheme("monochrome") as Theme));
    expect((await screen.findByRole("alert")).textContent).toContain("is a built-in theme");
  });

  it("removes an imported theme and goes back to blue", async () => {
    await importing(DUSK);
    await waitFor(() => expect(colourThemesNow().active.id).toBe("dusk"));
    await userEvent.click(screen.getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(colourThemesNow().active.id).toBe("blue"));
    expect(colourThemesNow().customs).toEqual([]);
  });

  it("downloads the theme in use as YAML, named by its id", async () => {
    const urls: Blob[] = [];
    vi.spyOn(URL, "createObjectURL").mockImplementation((blob) => {
      urls.push(blob as Blob);
      return "blob:theme";
    });
    const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => undefined);
    const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (
      this: HTMLAnchorElement,
    ) {
      expect(this.download).toBe("blue.yaml");
    });
    await userEvent.click(screen.getByRole("button", { name: "Export YAML" }));
    expect(click).toHaveBeenCalledOnce();
    expect(revoke).not.toHaveBeenCalled();
    expect(await urls[0]?.text()).toBe(exportThemeYaml(builtinTheme("blue") as Theme));
  });
});

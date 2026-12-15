import { builtinTheme } from "@overlord/core/theme/builtins";
import { exportThemeYaml } from "@overlord/core/theme/themeExport";
import { CUSTOM_THEMES_KEY } from "@overlord/core/theme/themeStore";
import type { Theme } from "@overlord/core/theme/themeTokens";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { colourThemesNow } from "./colourTheme";
import { ThemeSection } from "./ThemeSection";

const DUSK = `name: Dusk\ntokens:\n  dark:\n    primary: "#b48cf2"\n`;

function file(text: string, name = "dusk.yaml"): File {
  return new File([text], name, { type: "text/yaml" });
}

async function importing(text: string): Promise<void> {
  await userEvent.upload(screen.getByTestId("theme-file"), file(text));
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

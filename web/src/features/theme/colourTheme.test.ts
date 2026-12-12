import { builtinTheme } from "@overlord/core/theme/builtins";
import {
  ACTIVE_THEME_KEY,
  APPLIED_THEME_KEY,
  CUSTOM_THEMES_KEY,
  MAX_CUSTOM_THEMES,
} from "@overlord/core/theme/themeStore";
import type { Theme } from "@overlord/core/theme/themeTokens";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  applyColourTheme,
  colourThemesNow,
  keepColourTheme,
  removeColourTheme,
  selectColourTheme,
} from "./colourTheme";

const mono = builtinTheme("monochrome") as Theme;
const dusk: Theme = { ...mono, id: "dusk", name: "Dusk" };

afterEach(() => {
  localStorage.clear();
});

describe("the stored colour theme", () => {
  it("is blue until another is chosen, and forgets the key when blue is chosen again", () => {
    expect(colourThemesNow().active.id).toBe("blue");
    selectColourTheme("soft-green");
    expect(colourThemesNow().active.id).toBe("soft-green");
    expect(localStorage.getItem(ACTIVE_THEME_KEY)).toBe("soft-green");
    selectColourTheme("blue");
    expect(localStorage.getItem(ACTIVE_THEME_KEY)).toBeNull();
  });

  it("ignores a choice that names no theme", () => {
    selectColourTheme("sepia");
    expect(colourThemesNow().active.id).toBe("blue");
    expect(localStorage.getItem(ACTIVE_THEME_KEY)).toBeNull();
  });

  it("keeps an imported theme and switches to it; removing it goes back to blue", () => {
    expect(keepColourTheme(dusk)).toBeNull();
    expect(colourThemesNow().active).toEqual(dusk);
    expect(colourThemesNow().customs).toEqual([dusk]);
    removeColourTheme("dusk");
    expect(colourThemesNow().customs).toEqual([]);
    expect(colourThemesNow().active.id).toBe("blue");
    expect(localStorage.getItem(CUSTOM_THEMES_KEY)).toBeNull();
  });

  it("removes a custom theme that is not the active one without changing the active theme", () => {
    keepColourTheme(dusk);
    selectColourTheme("monochrome");
    removeColourTheme("dusk");
    expect(colourThemesNow().active.id).toBe("monochrome");
  });

  it("refuses a theme past the limit, and one the browser cannot store", () => {
    for (let i = 0; i < MAX_CUSTOM_THEMES; i++) {
      keepColourTheme({ ...dusk, id: `t${i}`, name: `t${i}` });
    }
    expect(keepColourTheme(dusk)).toBe("full");
    localStorage.clear();
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("full");
    });
    expect(keepColourTheme(dusk)).toBe("storage");
    vi.restoreAllMocks();
  });

  it("drops a stored theme that has a value that is not a colour", () => {
    const tampered = { ...dusk, light: { ...dusk.light, ring: "url(https://evil.example)" } };
    localStorage.setItem(CUSTOM_THEMES_KEY, JSON.stringify([tampered]));
    localStorage.setItem(ACTIVE_THEME_KEY, "dusk");
    expect(colourThemesNow().customs).toEqual([]);
    expect(colourThemesNow().active.id).toBe("blue");
  });
});

describe("drawing the colour theme", () => {
  it("sets a custom property per token for the scheme shown, and swaps it with the scheme", () => {
    const root = document.createElement("html");
    applyColourTheme(mono, root);
    expect(root.style.getPropertyValue("--background")).toBe(mono.light.background);
    root.classList.add("dark");
    applyColourTheme(mono, root);
    expect(root.style.getPropertyValue("--background")).toBe(mono.dark.background);
    expect(root.style.getPropertyValue("--reading-link")).toBe(mono.dark["reading-link"]);
  });

  it("draws nothing for blue, clears what another theme drew, and keeps the cache theme.js reads", () => {
    const root = document.createElement("html");
    applyColourTheme(mono, root);
    expect(JSON.parse(localStorage.getItem(APPLIED_THEME_KEY) ?? "null").dark["--background"]).toBe(
      mono.dark.background,
    );
    applyColourTheme(builtinTheme("blue") as Theme, root);
    expect(root.getAttribute("style") ?? "").toBe("");
    expect(localStorage.getItem(APPLIED_THEME_KEY)).toBeNull();
  });
});

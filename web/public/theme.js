// next-themes applies the class after hydration; this runs before the first paint. A file, not an inline script: the
// HTML's CSP admits only same-origin scripts.
(() => {
  try {
    const stored = localStorage.getItem("overlord-theme");
    const system = matchMedia("(prefers-color-scheme: dark)").matches;
    const dark = stored === "dark" || ((stored === "system" || stored === null) && system);
    document.documentElement.classList.toggle("dark", dark);
    document.documentElement.style.colorScheme = dark ? "dark" : "light";
    // The colour theme the app last drew (features/theme/colourTheme.ts), for this scheme: one custom property per
    // token. setProperty takes a value as data, never as CSS, and only a colour is let through.
    const applied = localStorage.getItem("overlord-colour-theme-applied");
    const set = applied === null ? {} : (JSON.parse(applied)[dark ? "dark" : "light"] ?? {});
    for (const [name, value] of Object.entries(set)) {
      if (
        /^--[a-z0-9-]+$/.test(name) &&
        typeof value === "string" &&
        CSS.supports("color", value)
      ) {
        document.documentElement.style.setProperty(name, value);
      }
    }
  } catch {
    // Storage refused or unreadable: the stylesheet's colours stand.
  }
  // The window's chrome (an installed app's title bar, a phone's status bar) follows the theme the page draws, which
  // the owner may have picked against the system's: the class decides, now and on every switch. A colour theme's own
  // background replaces the stylesheet's.
  const chrome = () => {
    const dark = document.documentElement.classList.contains("dark");
    const themed = document.documentElement.style.getPropertyValue("--background").trim();
    for (const meta of document.querySelectorAll('meta[name="theme-color"]')) {
      meta.removeAttribute("media");
      meta.setAttribute("content", themed || (dark ? "#0e1014" : "#e9ebef"));
    }
  };
  chrome();
  new MutationObserver(chrome).observe(document.documentElement, {
    attributeFilter: ["class", "style"],
  });
})();

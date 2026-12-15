/** The dock's toggle as the keyboard types it: ⌥⌘B on a Mac, Ctrl+Alt+B elsewhere (`DockProvider` reads either). */
export const DOCK_SHORTCUT =
  typeof navigator !== "undefined" && /Mac|iPhone|iPad/u.test(navigator.platform)
    ? "⌥⌘B"
    : "Ctrl+Alt+B";

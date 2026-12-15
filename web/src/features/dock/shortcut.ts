import { MAC_BY_PLATFORM } from "@/lib/keys";

/** The dock's toggle as the keyboard types it: ⌥⌘B on a Mac, Ctrl+Alt+B elsewhere (`DockProvider` reads either). */
export const DOCK_SHORTCUT = MAC_BY_PLATFORM ? "⌥⌘B" : "Ctrl+Alt+B";

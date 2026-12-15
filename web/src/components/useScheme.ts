import type { Scheme } from "@overlord/core/artifacts/kit/messages";
import { useTheme } from "next-themes";

/**
 * The app's scheme as drawn now: next-themes' resolved theme, undefined until it is known (never a guess). Without a
 * theme provider (a story, a test: next-themes' default context lists no themes) the app draws light.
 */
export function useScheme(): Scheme | undefined {
  const { resolvedTheme, themes } = useTheme();
  if (themes.length === 0) {
    return "light";
  }
  return resolvedTheme === "dark" || resolvedTheme === "light" ? resolvedTheme : undefined;
}

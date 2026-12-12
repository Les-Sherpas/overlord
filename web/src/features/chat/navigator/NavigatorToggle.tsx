import type { Reading } from "@overlord/core/reading/reading";
import { MapIcon, TableOfContentsIcon } from "lucide-react";
import { Toggle } from "@/components/ui/toggle";
import { setReading, useReading } from "@/features/reading/reading";
import { readStored, writeStored } from "@/lib/storage";

/** Where the browser remembers which navigator the toggle brings back. */
const LAST_KEY = "chat.navigator";

/** The navigator the user last had, `contents` before they have had one. */
function lastMode(): Exclude<Reading["navigator"], "off"> {
  const stored = readStored(LAST_KEY);
  return stored === "minimap" ? "minimap" : "contents";
}

/**
 * The navigator's switch: whether the conversation shows its navigator, the icon of the one the switch brings back, and
 * the switch. Off hides it, on brings back the one the user last had; Settings → Reading picks which.
 */
export function useNavigatorSwitch() {
  const { navigator } = useReading();
  const Icon =
    (navigator === "off" ? lastMode() : navigator) === "minimap" ? MapIcon : TableOfContentsIcon;
  const set = (on: boolean) => {
    if (on) {
      setReading({ navigator: lastMode() });
    } else {
      writeStored(LAST_KEY, navigator);
      setReading({ navigator: "off" });
    }
  };
  return { Icon, on: navigator !== "off", set };
}

/** The chat head's navigator toggle: pressed while the conversation shows its navigator, with its icon. */
export function NavigatorToggle() {
  const { Icon, on, set } = useNavigatorSwitch();
  return (
    <Toggle
      aria-label="Navigator"
      className="w-header-control px-0 text-muted-foreground"
      onPressedChange={set}
      pressed={on}
      size="header"
      title="Navigator"
      variant="outline"
    >
      <Icon aria-hidden="true" />
    </Toggle>
  );
}

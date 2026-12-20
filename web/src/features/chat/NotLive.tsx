import { Tip } from "@/components/atoms/Tooltip";
/** What the owner can rely on while the chat's event stream is down. */
export const NOT_LIVE_WHY =
  "This chat is not receiving updates, so it may be behind what the session said or did. It keeps trying to reconnect on its own.";

/**
 * The desk header's notice that the chat's live stream is down, in words, with the reason as its tooltip. A phone's header
 * has no room for it: there the status chip carries a dot, and a tap on it opens the reason (`StateChip`), which a touch
 * screen of any width reaches too.
 */
export function NotLive() {
  return (
    <Tip text={NOT_LIVE_WHY}>
      <span className="text-warn">Live updates paused</span>
    </Tip>
  );
}

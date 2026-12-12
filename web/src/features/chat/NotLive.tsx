import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";

/** What the owner can rely on while the chat's event stream is down. */
const WHY =
  "This chat is not receiving updates, so it may be behind what the session said or did. It keeps trying to reconnect on its own.";

/**
 * The header's notice that the chat's live stream is down. At the desk it says it in full, with the reason as its tooltip.
 * A phone has no tooltip and little room, so there it is two words that open the reason on a tap (a "paused" alone read
 * as the session paused).
 */
export function NotLive() {
  return (
    <>
      <span className="text-warn max-sm:hidden" title={WHY}>
        Live updates paused
      </span>
      <Popover>
        <PopoverTrigger
          className="-my-2 inline-flex items-center px-1 py-2 text-warn underline decoration-dotted underline-offset-4 sm:hidden pointer-coarse:min-h-11"
          type="button"
        >
          Not live
        </PopoverTrigger>
        <PopoverContent align="end" className="w-64 text-xs text-pretty">
          {WHY}
        </PopoverContent>
      </Popover>
    </>
  );
}

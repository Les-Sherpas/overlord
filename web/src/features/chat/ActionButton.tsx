import { type Delivery, deliveryWord } from "@overlord/core/chat/delivery";
import { cn } from "cn";
import {
  ArrowUpIcon,
  ClockIcon,
  CornerDownLeftIcon,
  CornerDownRightIcon,
  SquareIcon,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { HintKey } from "./ComposerHint";
import { cardsText } from "./cards.i18n";

/** Each destination's glyph, wherever the composer draws it: the action, the sigil, the line under the bar. */
export const DELIVERY_ICONS = {
  queue: ClockIcon,
  steer: CornerDownRightIcon,
  stop: SquareIcon,
} as const;

/** The action's own look per destination: Stop & send and Queue sit on the card, Steer and Send on the primary fill. */
const LOOKS: Record<Delivery | "new", string> = {
  new: "",
  queue: "bg-card text-foreground ring-1 ring-border-strong ring-inset hover:bg-muted",
  steer: "",
  stop: "bg-destructive-soft text-destructive ring-1 ring-destructive-border ring-inset hover:bg-destructive-soft",
};

/**
 * The bar's one action: idle, a `Send` with Enter's key; while a turn runs, the checked destination's own word, its icon
 * and Enter's key — so the label says what the key will do. Disabled (nothing to send, or an attachment still being
 * prepared) it takes the muted fill and its title carries the reason. It carries `data-composer-send` for `focusSend`
 * (`composerFocus.ts`), which finds the action that can send now.
 */
export function ActionButton({
  armed,
  blocked,
  holding,
  onPress,
  route,
}: {
  /** Stop & send with nothing to send: its first press happened and waits for the second, which stops the turn. */
  readonly armed: boolean;
  readonly blocked: boolean;
  /** Why a prompt with an image or file in the making waits; null when nothing does. */
  readonly holding: string | null;
  /** The checked destination while a turn runs; null when idle. */
  readonly route: Delivery | null;
  /** What the press does for the checked destination: send, or stop (Stop & send with an empty box). */
  readonly onPress: () => void;
}) {
  const word = route === null ? cardsText("send") : deliveryWord(route);
  const Icon = route === null ? ArrowUpIcon : DELIVERY_ICONS[route];
  return (
    <Button
      aria-label={armed ? cardsText("stopNow") : word}
      className={cn(
        // A finger's 44px square at least: a narrow row leaves it its icon alone.
        "shrink-0 text-[length:calc(12.5px*var(--type-scale))] font-semibold pointer-coarse:min-w-11 disabled:border-transparent disabled:bg-muted disabled:text-subtle-foreground disabled:opacity-100",
        LOOKS[route ?? "new"],
        armed && "ring-3 ring-destructive/30",
      )}
      data-composer-send=""
      disabled={blocked}
      onClick={onPress}
      // A finger's press leaves the focus in the box: the keyboard stays up for the next message, and the layout that
      // hangs on that focus (the tab bar standing down) does not move Send from under the finger between down and up.
      onPointerDown={(event) => {
        if (event.pointerType !== "mouse") {
          event.preventDefault();
        }
      }}
      size="compact"
      title={holding ?? cardsText("withEnter", { word })}
      // i18n-ignore: variant names
      variant={route === "queue" || route === "stop" ? "outline" : "default"}
    >
      <Icon aria-hidden="true" />
      {/* On touch the route chooser beside it names a running turn's destination: the action keeps its glyph. */}
      <span className={cn("@max-[460px]:hidden", route !== null && "pointer-coarse:hidden")}>
        {word}
      </span>
      <HintKey className={cn("@max-[600px]:hidden", route === null && "bg-primary-foreground/16")}>
        <CornerDownLeftIcon aria-hidden="true" className="size-3" />
      </HintKey>
    </Button>
  );
}

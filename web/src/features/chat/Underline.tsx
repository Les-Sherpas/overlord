import {
  type Delivery,
  deliverySaid,
  deliveryShort,
  deliveryWord,
} from "@overlord/core/chat/delivery";
import { cn } from "cn";
import { InfoIcon, PlayIcon, TriangleAlertIcon } from "lucide-react";
import type { ReactNode } from "react";
import { DELIVERY_ICONS } from "./ActionButton";
import { HintKey } from "./ComposerHint";
import { composerText } from "./composer.i18n";
import { INVERT } from "./keys";

const LINE = "flex min-w-0 items-center gap-2 px-1 pt-1.5 text-xs text-muted-foreground";

/**
 * The one line under the bar, its words a live region that stays mounted so a screen reader hears each change. In order: a
 * failure (`role=alert`, with Dismiss; a message that did not go stays in the box, so Enter sends it again), else why
 * nothing can be sent, that an image is still being prepared, or that a stop is armed, else what Enter will do: the
 * destination in words, `Ctrl+Enter`'s (`⌘Enter`'s) inversion and `Esc` twice, with the editor's other keys on the right where there
 * is room. On a touch screen Enter is a new line and the button sends (`composerKeys.ts`): the line says what sending
 * does while a turn runs, and is not drawn while idle, when the button's arrow says it all.
 */
export function Underline({
  armLine,
  disabled,
  error,
  holding,
  id,
  idleKeys,
  onDismiss,
  route,
}: {
  /** What a first stop press waits for; null when none is armed. */
  readonly armLine: string | null;
  /** Why nothing can be sent now; null when it can. */
  readonly disabled: string | null;
  /** A refusal of a send or an attach, under the box. */
  readonly error: string | null;
  /** Why a prompt with an image or file in the making waits; null when nothing does. */
  readonly holding: string | null;
  /** The box describes itself by this line (`aria-describedby`). */
  readonly id: string;
  /** The editor's other keys, drawn on the idle line's right. */
  readonly idleKeys: ReactNode;
  readonly onDismiss: () => void;
  /** The checked destination while a turn runs; null when idle. */
  readonly route: Delivery | null;
}) {
  const notice = disabled ?? armLine ?? holding;
  const Icon = route === null ? PlayIcon : DELIVERY_ICONS[route];
  if (error !== null) {
    return (
      <div className={LINE} id={id}>
        <span className="flex min-w-0 flex-1 items-center gap-1.5 text-destructive" role="alert">
          <TriangleAlertIcon aria-hidden="true" className="size-3.5 shrink-0" />
          {/* A phone has no tooltip: there the reason wraps on up to two lines. */}
          <span
            className="min-w-0 truncate pointer-coarse:line-clamp-2 pointer-coarse:break-words pointer-coarse:whitespace-normal"
            title={error}
          >
            {error}
          </span>
        </span>
        <button
          className="h-5.5 shrink-0 rounded-sm bg-card px-1.75 text-[length:calc(11.5px*var(--type-scale))] font-medium whitespace-nowrap text-foreground ring-1 ring-border ring-inset hover:bg-muted pointer-coarse:h-11"
          onClick={onDismiss}
          type="button"
        >
          {composerText("dismiss")}
        </button>
      </div>
    );
  }
  return (
    <div className={cn(LINE, notice === null && route === null && "pointer-coarse:hidden")} id={id}>
      {/* Mounted before it speaks, so a screen reader announces each change: the destination, a held send, a stop. */}
      <span className="flex min-w-0 items-center gap-1.5" role="status">
        {notice !== null ? (
          <>
            <InfoIcon aria-hidden="true" className="size-3.5 shrink-0" />
            <span
              className={
                disabled === null ? "min-w-0 text-pretty" : "min-w-0 text-pretty text-warn"
              }
            >
              {notice}
            </span>
          </>
        ) : (
          <>
            <Icon aria-hidden="true" className="size-3.5 shrink-0" />
            {route === null ? (
              <span className="truncate">
                {composerText.rich("enterStarts", {
                  b: (inner) => <b className="font-semibold text-foreground">{inner}</b>,
                })}
              </span>
            ) : (
              <span className="truncate pointer-coarse:whitespace-normal">
                {/* Enter is a new line on touch: there the line says what the button's send does, in full, on as
                    many lines as it takes. */}
                <span className="pointer-coarse:hidden">{composerText("enterThen")}</span>
                <span className="hidden pointer-coarse:inline">{composerText("sendingThen")}</span>
                <b className="font-semibold text-foreground">
                  <span className="pointer-fine:@max-[540px]:hidden">{deliverySaid(route)}</span>
                  <span className="hidden pointer-fine:@max-[540px]:inline">
                    {deliveryShort(route)}
                  </span>
                </b>
                <span className="sr-only">{` (${deliveryWord(route)})`}</span>
              </span>
            )}
          </>
        )}
      </span>
      <span className="flex-1" />
      {notice !== null ? null : (
        <span
          className={cn(
            "flex shrink-0 items-center gap-1 text-subtle-foreground @max-[540px]:hidden",
            // A running turn's sentence says where Enter goes; its key legend waits until the line has room for both.
            route !== null && "@max-[736px]:hidden",
          )}
        >
          {route === null ? (
            idleKeys
          ) : (
            <>
              <HintKey>
                {INVERT}
                {composerText("enterKey")}
              </HintKey>{" "}
              {composerText(route === "queue" ? "steersInstead" : "queuesInstead")}
              <span aria-hidden="true">·</span>{" "}
              {composerText.rich("escTwice", { key: <HintKey>{composerText("escKey")}</HintKey> })}
            </>
          )}
        </span>
      )}
    </div>
  );
}

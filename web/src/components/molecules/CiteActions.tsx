import { cn } from "cn";
import type { LucideIcon } from "lucide-react";
import type { CSSProperties } from "react";
import { Button } from "@/components/atoms/Button";
import { CLIP } from "@/lib/cite/geometry";

/** One button of the row: its icon, its words and what pressing it does. */
export type CiteAction = {
  readonly icon: LucideIcon;
  readonly label: string;
  readonly onPress: () => void;
};

/**
 * The row of buttons over a pick in a frame of text (a selection in the chat's log, a part of an artifact's page): Cite
 * and whatever sits beside it, centred on `place`'s `left` and standing at its `top` or `bottom`, clipped to the frame's
 * box (`CLIP`) so it never draws past it. `away` hides it while the pick is scrolled out of view. `holdSelection` keeps
 * a press from dropping the page's selection before the click reads it. Escape on a button calls `onCancel`, and stops
 * there.
 */
export function CiteActions({
  actions,
  place,
  away = false,
  holdSelection = false,
  onCancel,
}: {
  readonly actions: readonly CiteAction[];
  readonly place: CSSProperties;
  readonly away?: boolean;
  readonly holdSelection?: boolean;
  readonly onCancel?: () => void;
}) {
  return (
    <div className={CLIP}>
      <div
        className={cn(
          "pointer-events-auto absolute flex -translate-x-1/2 gap-1.5",
          away && "invisible",
        )}
        data-slot="cite-actions"
        inert={away}
        style={place}
      >
        {actions.map(({ icon: Icon, label, onPress }) => (
          <Button
            className="shadow-md pointer-coarse:h-11"
            key={label}
            onClick={onPress}
            onKeyDown={
              onCancel === undefined
                ? undefined
                : (event) => {
                    if (event.key === "Escape") {
                      event.stopPropagation();
                      onCancel();
                    }
                  }
            }
            onPointerDown={holdSelection ? (event) => event.preventDefault() : undefined}
            size="dense"
            variant="outline"
          >
            <Icon aria-hidden="true" />
            {label}
          </Button>
        ))}
      </div>
    </div>
  );
}

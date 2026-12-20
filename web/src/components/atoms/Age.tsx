import { agoPast } from "@overlord/core/time";
import { cn } from "cn";
import { withTip } from "@/components/atoms/Tooltip";

/**
 * How long ago `at` was, `3h ago`, in tabular figures that never wrap; nothing when `at` is unknown. `stale` turns it
 * warn and semibold (it has waited too long); `verb` is said to a screen reader before it ("asked 3h ago"). `label`
 * replaces the wording for a caller that words its own age (`asked 3d ago`, `30 Oct`).
 */
export function Age({
  at,
  now,
  stale = false,
  verb,
  label,
  className,
  title,
  ...props
}: Omit<React.ComponentProps<"span">, "children" | "title"> & {
  readonly title?: string | undefined;
  readonly at: string | number | null;
  readonly now: number;
  readonly stale?: boolean;
  readonly verb?: string;
  readonly label?: string;
}) {
  const age = label ?? agoPast(at, now);
  return age === ""
    ? null
    : withTip(
        title,
        <span
          className={cn(
            "shrink-0 whitespace-nowrap tabular-nums",
            stale && "font-semibold text-warn",
            className,
          )}
          data-slot="age"
          {...props}
        >
          {verb === undefined ? null : <span className="sr-only">{verb} </span>}
          {age}
        </span>,
      );
}

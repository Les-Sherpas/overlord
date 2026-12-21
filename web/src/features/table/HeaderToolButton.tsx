import { cn } from "cn";
import type { ComponentProps, ReactNode } from "react";
import { Button } from "@/components/atoms/Button";
import { COMPACT_ICON } from "./compact";

/**
 * A page's own tool in the header's toolbar: the label in full from `@3xl` (the primary fill when `primary`, else the
 * outline), and under it the header icon button's bordered box holding the icon alone. A `primary` tool keeps its colour
 * as the icon's tone; the fill steps aside, since an icon painted in the fill's colour is a blank square.
 * `icon` is hidden from `@3xl`; `label` stays as the accessible name when compact.
 */
export function HeaderToolButton({
  icon,
  label,
  primary = false,
  className,
  ...props
}: Omit<ComponentProps<typeof Button>, "children" | "size" | "variant" | "title"> & {
  readonly icon: ReactNode;
  readonly label: string;
  readonly primary?: boolean;
}) {
  return (
    <Button
      className={cn(
        COMPACT_ICON,
        primary &&
          "@max-3xl/toolbar:border-border @max-3xl/toolbar:bg-card @max-3xl/toolbar:text-primary @max-3xl/toolbar:hover:border-border-strong @max-3xl/toolbar:hover:bg-muted @max-3xl/toolbar:hover:text-primary",
        className,
      )}
      size="control"
      title={label}
      variant={primary ? "default" : "outline"}
      {...props}
    >
      <span aria-hidden="true" className="inline-flex @3xl/toolbar:hidden">
        {icon}
      </span>
      <span className="@max-3xl/toolbar:sr-only">{label}</span>
    </Button>
  );
}

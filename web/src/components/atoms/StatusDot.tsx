import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "cn";
import { Tip } from "@/components/atoms/Tooltip";

const statusDotVariants = cva("inline-flex shrink-0", {
  compoundVariants: [
    { class: "ring-3 ring-ok-core/30", halo: true, tone: "ok" },
    { class: "ring-3 ring-info-core/30", halo: true, tone: "info" },
    { class: "ring-3 ring-warn-core/30", halo: true, tone: "warn" },
    { class: "ring-3 ring-destructive-core/30", halo: true, tone: "destructive" },
    { class: "border border-warn", rim: true, tone: "warn" },
  ],
  defaultVariants: {
    halo: false,
    pulse: false,
    rim: false,
    shape: "round",
    size: "md",
    tone: "muted",
  },
  variants: {
    halo: { false: "", true: "" },
    pulse: { false: "", true: "animate-pulse" },
    rim: { false: "", true: "" },
    shape: { round: "rounded-full", square: "rounded-xs" },
    size: { md: "size-2", sm: "size-1.5" },
    tone: {
      destructive: "bg-destructive-core",
      half: "border border-subtle-foreground bg-[linear-gradient(to_right,var(--subtle-foreground)_50%,transparent_50%)]",
      hollow: "border border-subtle-foreground",
      info: "bg-info-core",
      muted: "bg-subtle-foreground",
      neutral: "bg-border-strong",
      none: "",
      ok: "bg-ok-core",
      primary: "bg-primary",
      warn: "bg-warn-core",
    },
  },
});

type StatusDotProps = Omit<React.ComponentProps<"span">, "children" | "title"> &
  VariantProps<typeof statusDotVariants>;

/**
 * A small state mark told apart by fill as well as colour: filled tones, `hollow` for "not answered yet", `half` for
 * "starting", `none` for an empty slot that keeps the dot's width. `shape="square"` is the legend swatch. `halo` adds a
 * soft ring for a state that is active or calls for you, `rim` a darker edge so a warn dot holds on a light row, and
 * `pulse` a slow beat (the global reduced-motion rule stills it). It is decorative unless the caller names it
 * (`role="img"`, `aria-label`).
 */
export function StatusDot({
  className,
  tone,
  shape,
  size,
  halo,
  rim,
  pulse,
  title,
  ...props
}: StatusDotProps & { readonly title?: string }) {
  return (
    <Tip text={title}>
      <span
        aria-hidden={props["aria-label"] === undefined ? true : undefined}
        className={cn(statusDotVariants({ halo, pulse, rim, shape, size, tone }), className)}
        data-slot="status-dot"
        {...props}
      />
    </Tip>
  );
}

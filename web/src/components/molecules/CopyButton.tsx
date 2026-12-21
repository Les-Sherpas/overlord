import { CheckIcon, CopyIcon } from "lucide-react";
import type { ComponentProps, ReactNode } from "react";
import { Button } from "@/components/atoms/Button";
import { useCopy } from "@/lib/copy";

/**
 * A button that copies `text` (or what `text()` returns when pressed) and says "Copied" for a moment: its icon becomes
 * a check and its accessible name "Copied". `label` names what is copied ("the details"): the name "Copy the details"
 * and the failure notice "Couldn't copy the details". `children` is a visible word beside the icon; without it
 * the button is an icon button (`iconOnly`) of `size`.
 */
export function CopyButton({
  text,
  label,
  size = "dense",
  variant = "outline",
  className,
  children,
}: {
  readonly text: string | (() => string);
  readonly label: string;
  readonly size?: ComponentProps<typeof Button>["size"];
  readonly variant?: ComponentProps<typeof Button>["variant"];
  readonly className?: string;
  readonly children?: ReactNode;
}) {
  const { copied, copy } = useCopy(`Couldn't copy ${label}`);
  const name = copied ? "Copied" : `Copy ${label}`;
  return (
    <Button
      aria-label={name}
      className={className}
      onClick={() => copy(typeof text === "function" ? text() : text)}
      iconOnly={children === undefined}
      size={size}
      title={name}
      variant={variant}
    >
      {copied ? <CheckIcon aria-hidden="true" /> : <CopyIcon aria-hidden="true" />}
      {children === undefined ? null : copied ? "Copied" : children}
    </Button>
  );
}

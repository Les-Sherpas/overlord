/**
 * A story's frame, so stories of one kind are drawn at one size: the chat's reading column at three widths, each kept
 * inside a narrow window.
 */

import type { Decorator } from "@storybook/react-vite";
import { cn } from "cn";

const COLUMN = {
  narrow: "w-[min(36rem,90vw)]",
  text: "w-[min(40rem,90vw)]",
  wide: "w-[min(48rem,90vw)]",
} as const;

/** The story in the chat's reading surface (`.reading`), `width` wide; `className` adds to the column. */
export function withReading(width: keyof typeof COLUMN = "text", className?: string): Decorator {
  return (Story) => (
    <div className={cn("reading", COLUMN[width], className)}>
      <Story />
    </div>
  );
}

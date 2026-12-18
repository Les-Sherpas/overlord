import { cva } from "class-variance-authority";

/** A chip's tone name: the neutral grey, the accent (a task, Mimic's auto router), info (a skill, a fallback), warn. */
export type ChipToneName = "neutral" | "accent" | "info" | "warn";

/**
 * A chip's fill and edge, one triplet per tone, for every chip of the chat: a sent message's, the model chip, the
 * composer's marks. `frame="ring"` draws the edge inside the box; `frame="halo"` draws a halo of the fill then the edge
 * outside it (`shadow-chip-halo`), for a mark that can take no padding because its label sits where the textarea draws it.
 */
export const chipTone = cva("", {
  defaultVariants: { frame: "ring", tone: "neutral" },
  variants: {
    frame: { halo: "shadow-chip-halo", ring: "ring-1 ring-inset" },
    tone: {
      accent:
        "bg-accent ring-accent-border [--chip-edge:var(--accent-border)] [--chip-fill:var(--accent)]",
      info: "bg-info-soft ring-info-border [--chip-edge:var(--info-border)] [--chip-fill:var(--info-soft)]",
      neutral: "bg-muted ring-border [--chip-edge:var(--border)] [--chip-fill:var(--muted)]",
      warn: "bg-warn-soft ring-warn-border [--chip-edge:var(--warn-border)] [--chip-fill:var(--warn-soft)]",
    },
  },
});

/** A tone's ink: the icon's colour in a sent chip, the text's on a tinted model chip. */
export const CHIP_INK: Readonly<Record<ChipToneName, string>> = {
  accent: "text-accent-foreground",
  info: "text-info",
  neutral: "text-muted-foreground",
  warn: "text-warn",
};

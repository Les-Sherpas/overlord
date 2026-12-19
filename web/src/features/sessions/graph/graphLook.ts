import type { Attention } from "@overlord/core/sessions/attention";
import type { TaskGraphEdgeKind } from "@overlord/core/sessions/taskGraph";
import type { TaskStatusKey } from "@overlord/core/sessions/taskStatus";

/** A dot's colour class: one per status tone the chip uses, hollow for a task nobody has started. */
export type DotLook = "danger" | "warn" | "ok" | "info" | "purple" | "muted" | "hollow";

export function lookOf(status: TaskStatusKey): DotLook {
  switch (status) {
    case "stuck":
    case "checks-red":
      return "danger";
    case "you":
    case "idle":
    case "guard":
      return "warn";
    case "working":
      return "ok";
    case "checks":
    case "merge":
    case "condition":
      return "info";
    case "review":
    case "changes":
      return "purple";
    case "not-started":
      return "hollow";
    case "task":
    case "parked":
    case "done":
      return "muted";
    default:
      return status satisfies never;
  }
}

/** The status tone's `-core` swatch; purple has no core token, its text tone stands in. */
export const LOOK_FILL: Readonly<Record<DotLook, string>> = {
  danger: "var(--danger-core)",
  hollow: "none",
  info: "var(--info-core)",
  muted: "var(--subtle-foreground)",
  ok: "var(--ok-core)",
  purple: "var(--purple)",
  warn: "var(--warn-core)",
};

/** The same tone's text colour as the outline, so a light-theme amber or green dot still reaches 3:1. */
export const LOOK_STROKE: Readonly<Record<DotLook, string>> = {
  danger: "var(--destructive)",
  hollow: "var(--muted-foreground)",
  info: "var(--info)",
  muted: "var(--muted-foreground)",
  ok: "var(--ok)",
  purple: "var(--purple)",
  warn: "var(--warn)",
};

/** The attention ring's colour; `info` (asking you) is drawn dashed, the others solid. */
export const RING_STROKE: Readonly<Record<Attention, string>> = {
  destructive: "var(--destructive)",
  info: "var(--info)",
  warn: "var(--warn)",
};

/** Dash pattern per edge kind: a second cue besides the arrowhead. */
export const EDGE_DASH: Readonly<Record<TaskGraphEdgeKind, string | undefined>> = {
  blocked: "1 3",
  continues: "1 4",
  depends: undefined,
  merges: "6 3",
};

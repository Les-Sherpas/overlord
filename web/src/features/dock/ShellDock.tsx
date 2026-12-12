import type { ReactNode } from "react";
import { DockProvider } from "./DockProvider";

/**
 * The dock's provider around the shell, always mounted so the shell's tree never remounts when the workspaces arrive;
 * `enabled` (a workspace overlordd records) says whether there is a dock to draw and to toggle.
 */
export function ShellDock({
  enabled,
  project,
  workspace,
  main,
  children,
}: {
  readonly enabled: boolean;
  readonly project: string;
  /** The workspace's name; null while it has none. */
  readonly workspace: string | null;
  readonly main: string | null;
  readonly children: ReactNode;
}) {
  return (
    // Keyed by workspace: another workspace restores its own tabs, width and fold.
    <DockProvider
      enabled={enabled}
      key={project}
      main={main}
      project={project}
      workspace={workspace}
    >
      {children}
    </DockProvider>
  );
}

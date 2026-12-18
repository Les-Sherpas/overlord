import { sessionLink, usePanel } from "@overlord/core/panel/context";
import { cn } from "cn";
import type { ReactNode } from "react";
import { followInApp } from "@/lib/links";
import { ROW_FOCUS } from "@/lib/rowFocus";

/**
 * A session's name as a link to its chat: a plain click opens it in the app, a modified or middle click is the
 * browser's own (a new tab).
 */
export function SessionLink({
  session,
  className,
  children,
}: {
  readonly session: string;
  readonly className?: string;
  readonly children: ReactNode;
}) {
  const { hrefOf, open, project } = usePanel();
  const link = sessionLink(session, project);
  const href = hrefOf(link);
  return (
    <a
      className={cn(ROW_FOCUS, className)}
      href={href}
      onClick={(event) => followInApp(event, () => open(link))}
    >
      {children}
    </a>
  );
}

import type { ReactNode } from "react";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";

/** What a list page says in place of its table when there is no row to draw. */
export interface TableEmptyContent {
  /** A lucide icon element. */
  readonly icon: ReactNode;
  readonly title: string;
  readonly description: ReactNode;
  /** The one action that fills the page, drawn as a button under the description. */
  readonly action?: ReactNode;
}

/**
 * The empty state of every list page: an icon, a title, what to do about it and, optionally, the action that does it,
 * centred on both axes in the room the page leaves, with no card around it (the page's column is at least as tall as its area, and this fills what is left
 * under the header and the toolbar).
 */
export function TableEmpty({ icon, title, description, action }: TableEmptyContent) {
  return (
    <Empty className="min-h-64">
      <EmptyHeader className="max-w-md">
        <EmptyMedia variant="icon">{icon}</EmptyMedia>
        <EmptyTitle>{title}</EmptyTitle>
        <EmptyDescription>{description}</EmptyDescription>
      </EmptyHeader>
      {action === undefined ? null : <EmptyContent>{action}</EmptyContent>}
    </Empty>
  );
}

/** An inline command or verb in an empty state's description. */
export function Code({ children }: { readonly children: ReactNode }) {
  return <code className="rounded bg-muted px-1 py-0.5 font-mono text-xs">{children}</code>;
}

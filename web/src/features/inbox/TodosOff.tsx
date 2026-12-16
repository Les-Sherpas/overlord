import type { Vocab } from "@overlord/api/vocab";
import { word } from "@overlord/core/vocab";
import { Link } from "@tanstack/react-router";
import { InboxIcon } from "lucide-react";
import { PageHeader } from "@/components/page/PageHeader";
import { buttonVariants } from "@/components/ui/button";
import { TableEmpty } from "@/features/table/TableEmpty";

/**
 * The Inbox (or `title`'s page, the Messages) while the todos are off, with the one switch that brings them back: Vigie's, their only store, else the
 * workspace's own Show Todos once Vigie is on. No list is read and no todo is drawn.
 */
export function TodosOff({
  project,
  vocab,
  vigie,
  title = "Inbox",
}: {
  readonly title?: string;
  readonly project: string;
  readonly vocab: Vocab;
  readonly vigie: boolean;
}) {
  const many = word(vocab, "todo", { many: true });
  return (
    <>
      <PageHeader title={title} />
      <TableEmpty
        action={
          <Link
            className={buttonVariants({ variant: "outline" })}
            search={{ project, section: vigie ? "panel" : "vigie" }}
            to="/settings"
          >
            Turn on in Settings
          </Link>
        }
        description={
          vigie
            ? `The ${many} are hidden in the Panel settings.`
            : `Vigie holds the ${many}, and it is switched off.`
        }
        icon={<InboxIcon />}
        title={`The ${many} are off`}
      />
    </>
  );
}

import type { Vocab } from "@overlord/api/vocab";
import type { PanelLink } from "@overlord/core/panel/context";
import { word } from "@overlord/core/vocab";
import { InboxIcon } from "lucide-react";
import { FeatureOff } from "@/components/organisms/FeatureOff";
import { PageHeader } from "@/components/organisms/PageHeader";

/**
 * The Messages page while the todos are off, with the one switch that brings them back: Vigie's, their only store,
 * else the workspace's own Show Todos once Vigie is on. No list is read and no todo is drawn.
 */
export function TodosOff({
  project,
  vocab,
  vigie,
  hrefOf,
  open,
}: {
  readonly hrefOf: (link: PanelLink) => string;
  readonly open: (link: PanelLink) => void;
  readonly project: string;
  readonly vocab: Vocab;
  readonly vigie: boolean;
}) {
  const many = word(vocab, "todo", { many: true });
  return (
    <>
      <PageHeader title="Messages" />
      <FeatureOff
        description={
          vigie
            ? `The ${many} are hidden in the Panel settings.`
            : `Vigie holds the ${many}, and it is switched off.`
        }
        icon={<InboxIcon />}
        hrefOf={hrefOf}
        label="Turn on in Settings"
        open={open}
        settings={{
          search: { project, section: vigie ? "panel" : "integrations" },
          to: "/settings",
        }}
        title={`The ${many} are off`}
      />
    </>
  );
}

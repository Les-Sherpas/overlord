import type { AskJson } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import type { PanelLink } from "@overlord/core/panel/context";
import { word } from "@overlord/core/vocab";
import { useRouter } from "@tanstack/react-router";
import { focusComposer } from "@/components/cite/composerFocus";
import { AskRow } from "@/features/asks/AskRow";
import { NeedsBand } from "@/features/asks/NeedsBand";
import { WorkspacePage } from "@/features/asks/WorkspacePage";

/**
 * The questions of this chat's own session that its conversation holds no card for (a worker's blocking form), in the warn
 * band the home's strip uses, over the message box: one plain choice is answered in a tap (the focus then goes to the message
 * box, the row having left), any other opens the ask dialog.
 * `all` is every ask the snapshot holds, so the dialog knows an ask answered elsewhere is settled. The page stays mounted
 * with none, so the dialog of the last ask outlives its row.
 */
export function OwnerAsks({
  asks,
  all,
  project,
  vocab,
}: {
  readonly asks: readonly AskJson[];
  readonly all: readonly AskJson[];
  readonly project: string;
  readonly vocab: Vocab;
}) {
  const router = useRouter();
  return (
    <WorkspacePage
      asks={all}
      hrefOf={(link: PanelLink) => router.buildLocation(link).href}
      open={(link: PanelLink) => void router.navigate(link)}
      project={project}
      queue={asks}
      vocab={vocab}
    >
      {asks.length === 0 ? null : (
        <NeedsBand
          label="Needs you"
          line={`${asks.length} ${word(vocab, "ask", { count: asks.length })}`}
          noun="what needs you"
          rows={asks.map((ask, i) => (
            <AskRow
              ask={ask}
              first={i === 0}
              key={ask.id}
              named={false}
              onAnswered={() => focusComposer()}
            />
          ))}
        />
      )}
    </WorkspacePage>
  );
}

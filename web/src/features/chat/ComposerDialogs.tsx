import type { Builtins } from "@overlord/core/chat/useBuiltins";
import { ConfirmDialog } from "@/components/organisms/ConfirmDialog";
import { CompactDialog } from "@/features/usage/CompactDialog";
import { TreeDialog } from "./TreeDialog";

/**
 * The dialogs the composer's own commands open: `/compact`'s yes; the yes a `/new` waits on when the session holds a
 * ticket, whose context its agent then loses; and the tree's rewind.
 */
export function ComposerDialogs({
  builtins,
  onEditorText,
  onRewound,
  project,
  session,
}: {
  readonly builtins: Builtins;
  /** A rewound message, as the agent holds it (its chips as wire text), goes back in the box. */
  readonly onEditorText: (editorText: string) => void;
  readonly onRewound: () => void;
  readonly project: string;
  readonly session: string;
}) {
  return (
    <>
      <CompactDialog session={session} compact={builtins.compact} />
      <ConfirmDialog
        confirmLabel="Start new"
        description={`${session} loses its context for ${builtins.newConversation.ticket}: it starts over from its brief.`}
        onConfirm={builtins.newConversation.confirm}
        onOpenChange={builtins.newConversation.setConfirming}
        open={builtins.newConversation.confirming}
        title={`Start a new conversation with ${session}?`}
      />
      <ConfirmDialog
        confirmLabel="Open anyway"
        description={`${session} is still live. Two omp processes writing one conversation can corrupt it: type in the terminal only while ${session} runs no turn, and do not prompt ${session} here meanwhile.`}
        destructive={true}
        onConfirm={builtins.resume.confirm}
        onOpenChange={builtins.resume.setOpen}
        open={builtins.resume.open}
        title={`Resume ${session}'s conversation in a terminal?`}
      />
      <TreeDialog
        session={session}
        onEditorText={onEditorText}
        onOpenChange={builtins.tree.setOpen}
        onRewound={onRewound}
        open={builtins.tree.open}
        project={project}
      />
    </>
  );
}

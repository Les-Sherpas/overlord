import { sessionTreeQuery } from "@overlord/api/chat/query";
import { useNavigateTree } from "@overlord/api/chat/writes";
import { messageOf } from "@overlord/api/errors";
import { useQuery } from "@tanstack/react-query";
import { chatText } from "./chat.i18n";
import { type TreeRow, treeRows } from "./tree";

type SessionTreeSettings = {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** A rewind to one of the user's messages hands its text back, as the agent holds it. */
  readonly onEditorText: (text: string) => void;
  /** The agent's leaf moved: the conversation drawn must be read again from it. */
  readonly onRewound: () => void;
};

/**
 * The session tree (`GET /tree`, read while `open`) to move the session to another point, as `/tree` does: `rewind` on a
 * line calls `POST /tree/navigate` and closes; a user message rewinds past it and hands its text to `onEditorText`.
 * The latest line is where the session is: it only closes.
 */
export function useSessionTree(
  session: string,
  project: string,
  { open, onEditorText, onOpenChange, onRewound }: SessionTreeSettings,
) {
  const read = { path: { id: session }, query: { project } };
  const tree = useQuery({
    enabled: open,
    ...sessionTreeQuery(read),
    select: (data) => treeRows(data.nodes, data.leafId),
    staleTime: 0,
  });
  const navigate = useNavigateTree(session, project, ({ cancelled, editorText }) => {
    if (cancelled) {
      return;
    }
    onRewound();
    if (typeof editorText === "string") {
      onEditorText(editorText);
    }
    onOpenChange(false);
  });
  const pending = navigate.isPending;
  let error: string | null = null;
  if (navigate.error !== null) {
    error = messageOf(navigate.error);
  } else if (navigate.data?.cancelled === true) {
    error = chatText("rewindCancelled");
  }

  /** The dialog opened or closed: a closed one forgets its last rewind's failure. */
  const change = (next: boolean): void => {
    navigate.reset();
    onOpenChange(next);
  };

  return {
    change,
    /** Why the rewind failed or was cancelled; null when it did not. */
    error,
    /** The id of the message the rewind in flight goes to. */
    going: pending ? navigate.variables.body.entryId : null,
    /** The tree is not read yet. */
    loading: tree.isPending,
    /** The tree was read and holds no message to rewind to. */
    empty: tree.data?.length === 0,
    loadError: tree.error === null ? null : messageOf(tree.error),
    pending,
    rewind: (row: TreeRow) =>
      // The latest message is where the conversation already is: nothing to move, only to close.
      row.leaf ? change(false) : navigate.mutate({ body: { entryId: row.id }, ...read }),
    rows: tree.data ?? [],
  };
}

import { useSessionTree } from "@overlord/core/chat/useSessionTree";
import { cn } from "cn";
import { ErrorLine } from "@/components/ErrorLine";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Spinner } from "@/components/ui/spinner";
import { transcriptText } from "./transcript.i18n";

const STEP = "step";

/**
 * The session tree (`GET /tree`) to move the session to another point, as `/tree` does: one click on a line calls
 * `POST /tree/navigate` and closes; a user message rewinds past it and hands its text back to the composer. There is no
 * confirm step: the branch left behind stays in the tree, one click away. The latest line is where the session is: it
 * only closes.
 */
export function TreeDialog({
  session,
  project,
  open,
  onOpenChange,
  onEditorText,
  onRewound,
}: {
  readonly session: string;
  readonly project: string;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly onEditorText: (text: string) => void;
  readonly onRewound: () => void;
}) {
  const { change, empty, error, going, loadError, loading, pending, rewind, rows } = useSessionTree(
    session,
    project,
    { onEditorText, onOpenChange, onRewound, open },
  );

  return (
    <Dialog onOpenChange={change} open={open}>
      <DialogContent className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>{transcriptText("rewindTitle", { session })}</DialogTitle>
          <DialogDescription>{transcriptText("rewindBody")}</DialogDescription>
        </DialogHeader>
        {loading ? (
          <p className="text-sm text-muted-foreground" role="status">
            {transcriptText("readingConversation")}
          </p>
        ) : null}
        <ul
          aria-label={transcriptText("messages")}
          className="max-h-[60svh] overflow-y-auto text-sm"
        >
          {rows.map((row) => (
            <li key={row.id} style={{ paddingLeft: `${row.depth}rem` }}>
              <button
                aria-busy={going === row.id}
                aria-current={row.leaf ? STEP : undefined}
                className={cn(
                  "flex w-full items-baseline gap-2 rounded-md px-2 py-1 text-left hover:bg-muted disabled:hover:bg-transparent pointer-coarse:py-3",
                  row.active ? "text-foreground" : "text-muted-foreground",
                  going === row.id && "bg-accent text-accent-foreground disabled:hover:bg-accent",
                )}
                disabled={pending}
                onClick={() => rewind(row)}
                title={row.leaf ? transcriptText("leafTitle") : undefined}
                type="button"
              >
                <span className="w-20 shrink-0 truncate text-xs">
                  {row.role === "user" ? transcriptText("toSession", { session }) : session}
                </span>
                <span className="min-w-0 truncate">{row.text}</span>
                {row.label === undefined ? null : <Badge variant="outline">{row.label}</Badge>}
                {row.leaf ? <Badge variant="info">{transcriptText("latestBadge")}</Badge> : null}
                {going === row.id ? (
                  <Spinner aria-hidden="true" className="size-3.5 shrink-0 self-center" />
                ) : null}
                {row.active ? null : (
                  <span className="ml-auto shrink-0 text-xs">{transcriptText("otherBranch")}</span>
                )}
              </button>
            </li>
          ))}
        </ul>
        {empty ? (
          <p className="text-sm text-muted-foreground">{transcriptText("noRewind")}</p>
        ) : null}
        {loadError === null ? null : (
          <ErrorLine>{transcriptText("couldntRead", { error: loadError })}</ErrorLine>
        )}
        {error === null ? null : <ErrorLine>{error}</ErrorLine>}
        <DialogFooter>
          <DialogClose render={<Button variant="outline" />}>
            {transcriptText("cancel")}
          </DialogClose>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

import type { Profile } from "@overlord/api/client/types.gen";
import type { Pending } from "@overlord/core/prompts/promptSave";
import {
  type ConfirmWords,
  namedRoles,
  problemText,
  refuses,
  ruleChanges,
  sessionsText,
} from "@overlord/core/prompts/roles";
import { useId, useState } from "react";
import { Callout } from "@/components/panel/Callout";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { confirmChangeText } from "./ConfirmChange.i18n";

function Fact({ term, children }: { readonly term: string; readonly children: React.ReactNode }) {
  return (
    <div className="contents">
      <dt className="text-muted-foreground text-xs leading-5">{term}</dt>
      <dd className="min-w-0 text-pretty text-sm">{children}</dd>
    </div>
  );
}

function idList(ids: readonly string[]): string {
  return ids.length === 0 ? confirmChangeText("none") : ids.join(", ");
}

/**
 * The confirm of a change (a part's edit, a fork, a promotion, a deletion, a role's stack): which roles it changes,
 * which sessions are told now, at their next dispatch and at their next start, the rules it adds, changes and removes,
 * the diff as the first role reads it, and the warnings its checks found. `words` asks the question and names the
 * button after who the change reaches; it is not red, since the part's history can undo the change. A write that
 * failed since says why, over what saving does now.
 */
export function ConfirmChange({
  pending,
  words,
  titles,
  busy,
  onConfirm,
  onCancel,
}: {
  readonly pending: Pending | null;
  readonly words: (pending: Pending) => ConfirmWords;
  readonly titles: Readonly<Partial<Record<Profile, string>>>;
  readonly busy: boolean;
  readonly onConfirm: (note: string) => void;
  readonly onCancel: () => void;
}) {
  const [note, setNote] = useState("");
  const [shown, setShown] = useState(pending);
  // A confirm closed (written or cancelled) forgets its note; a re-preview after a failed write keeps it.
  if (pending !== shown) {
    setShown(pending);
    if (pending === null) {
      setNote("");
    }
  }
  const noteId = useId();
  if (pending === null) {
    return null;
  }
  const { blast, failure } = pending;
  const roles = blast.roles.map((r) => r.role);
  const asked = words(pending);
  const rules = ruleChanges(blast);
  const first = blast.roles[0];
  const refusing = blast.problems.some(refuses);
  return (
    <Dialog onOpenChange={(open) => (open ? null : onCancel())} open={true}>
      <DialogContent className="flex max-h-[min(92dvh,52rem)] flex-col sm:max-w-[min(48rem,calc(100%-2rem))]">
        <DialogHeader>
          <DialogTitle>{asked.title}</DialogTitle>
          <DialogDescription>{confirmChangeText("sessionsAsOfNow")}</DialogDescription>
        </DialogHeader>
        <div className="flex min-h-0 flex-col gap-3 overflow-y-auto">
          {failure === null ? null : (
            <Callout className="max-w-none" title={confirmChangeText("notSaved")} tone="fault">
              {confirmChangeText("saveNow", { failure })}
            </Callout>
          )}
          <dl className="grid grid-cols-[max-content_minmax(0,1fr)] gap-x-4 gap-y-2">
            <Fact term={confirmChangeText("roles")}>
              {roles.length === 0 ? confirmChangeText("noRoleChanges") : namedRoles(roles, titles)}
            </Fact>
            <Fact term={confirmChangeText("sessions")}>
              {sessionsText(blast)}
              {blast.sessions.toldNow.length === 0 ? null : (
                <span className="block text-muted-foreground text-xs">
                  {confirmChangeText("toldNow", { names: blast.sessions.toldNow.join(", ") })}
                </span>
              )}
            </Fact>
            <Fact term={confirmChangeText("rulesTerm")}>
              {confirmChangeText("rules", {
                added: idList(rules.added),
                changed: idList(rules.changed),
                removed: idList(rules.removed),
              })}
            </Fact>
            <Fact term={confirmChangeText("checks")}>
              {blast.problems.length === 0 ? (
                confirmChangeText("noProblem")
              ) : (
                <ul className="flex flex-col gap-1">
                  {blast.problems.map((p) => (
                    <li key={`${p.role}:${p.kind}:${p.detail}`}>
                      {confirmChangeText(refuses(p) ? "refused" : "warning")}
                      {problemText(p, titles)}
                    </li>
                  ))}
                </ul>
              )}
            </Fact>
          </dl>
          {first === undefined || first.textDiff === "" ? null : (
            <section
              aria-label={confirmChangeText("diffLabel")}
              className="flex min-h-0 flex-col gap-1"
            >
              <p className="text-muted-foreground text-xs">
                {confirmChangeText("diffAs", { role: titles[first.role] ?? first.role })}
              </p>
              <pre className="max-h-72 overflow-auto rounded-md border bg-muted p-2 font-mono text-xs leading-relaxed">
                {first.textDiff}
              </pre>
            </section>
          )}
          {pending.change.on === "stack" ? null : (
            // A role's stack keeps no note: its revision records who saved it.
            <div className="flex flex-col gap-1">
              <label className="text-muted-foreground text-xs" htmlFor={noteId}>
                {confirmChangeText("note")}
              </label>
              <Input id={noteId} onChange={(e) => setNote(e.target.value)} value={note} />
            </div>
          )}
        </div>
        <DialogFooter>
          <Button onClick={onCancel} variant="outline">
            {confirmChangeText("cancel")}
          </Button>
          <Button disabled={busy || refusing} onClick={() => onConfirm(note)}>
            {asked.button}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

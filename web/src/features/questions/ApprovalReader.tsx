import { askIsStale } from "@overlord/core/questions/waiting";
import { cn } from "cn";
import { CheckIcon, CopyIcon } from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/atoms/Alert";
import { Button } from "@/components/atoms/Button";
import { CiteItem } from "@/features/dashboard/CiteItem";
import { useHeldFailure } from "@/features/readers/heldAnswers";
import type { ReaderControls } from "@/features/readers/ReaderPush";
import { useCopy } from "@/lib/copy";
import { waitedWords } from "./askKind";
import type { QuestionEntry } from "./questionEntries";
import { BOX, GoneActions, type ReaderContext } from "./ReaderParts";

/** The call as shown on the approval, with a copy of the displayed text. */
function ApprovalCall({
  command,
  redacted,
}: {
  readonly command: string;
  readonly redacted: boolean;
}) {
  const { copied, copy } = useCopy("Couldn't copy the call");
  const label = redacted ? "Redacted call" : "Exact call";
  return (
    <section aria-label={label} className="flex min-w-0 flex-col gap-1.5">
      <div className="flex items-center justify-between gap-2">
        <h3 className="text-2xs font-semibold tracking-wider text-muted-foreground uppercase">
          {label}
        </h3>
        <Button onClick={() => copy(command)} size="inline" type="button" variant="ghost">
          {copied ? <CheckIcon aria-hidden="true" /> : <CopyIcon aria-hidden="true" />}
          {copied ? "Copied" : "Copy"}
        </Button>
      </div>
      <code className="block max-h-48 overflow-y-auto rounded-md bg-muted px-3 py-2 font-mono text-xs break-all whitespace-pre-wrap">
        {command}
      </code>
      {redacted ? (
        <p className="text-xs text-muted-foreground">
          Arguments shown for review, not for pasting into a shell.
        </p>
      ) : null}
    </section>
  );
}

/** An approval's reader: why it asks, the exact call, where it runs and what the owner's yes binds. */
export function ApprovalBody({
  entry,
  context,
}: {
  readonly entry: QuestionEntry & { readonly kind: "user" | "node" };
  readonly context: ReaderContext;
}) {
  const failure = useHeldFailure("questions", entry.id);
  const { card } = entry;
  const stale = entry.requested !== null && askIsStale({ created: entry.requested }, context.now);
  const egress = entry.kind === "user" && entry.card.commandKind === "egress";
  return (
    <div className="flex min-w-0 flex-col gap-4 font-sans text-sm leading-relaxed">
      {stale ? (
        <div className={cn(BOX, "border-warn-border bg-warn-soft text-warn")} data-stale="">
          Asked {waitedWords(entry.requested, context.now)} ago. {entry.asker} may have moved on
          since;{" "}
          {egress
            ? "allowing still grants access to the secret."
            : "approving still lets the call run once."}
        </div>
      ) : null}
      {failure === null ? null : (
        <Alert variant="destructive">
          <AlertTitle>Your answer didn't land</AlertTitle>
          <AlertDescription className="text-pretty">{failure}</AlertDescription>
        </Alert>
      )}
      {card.why === "" ? null : <p className="max-w-[68ch] text-pretty">{card.why}</p>}
      {egress ? (
        <p className="max-w-[68ch] text-pretty">{card.command}</p>
      ) : (
        <ApprovalCall command={card.command} redacted={entry.kind === "user"} />
      )}
      {entry.kind === "node" && entry.card.outcome !== null ? (
        <p className="max-w-[68ch] text-pretty text-warn">{entry.card.outcome}</p>
      ) : null}
      <p className="max-w-[68ch] text-pretty text-muted-foreground">{card.note}</p>
      {entry.kind === "node" ? (
        <p className="max-w-[68ch] text-pretty text-muted-foreground">
          Bound to the command's digest{" "}
          <code className="font-mono text-xs">{entry.card.commandDigest.short}…</code>
          {entry.card.scriptDigest === null ? null : (
            <>
              ; the session says its script is{" "}
              <code className="font-mono text-xs">{entry.card.scriptDigest.short}…</code>, which
              nothing checks.
            </>
          )}
        </p>
      ) : null}
    </div>
  );
}

/** The action bar of an approval: Approve (Approve and run on a node), Deny where it can still be denied, Cite. */
export function ApprovalActions({
  entry,
  context,
  controls,
}: {
  readonly entry: QuestionEntry & { readonly kind: "user" | "node" };
  readonly context: ReaderContext;
  readonly controls: ReaderControls;
}) {
  const { answers, now } = context;
  if (controls.gone) {
    return (
      <>
        <GoneActions controls={controls} />
        <CiteItem item={entry.item} />
      </>
    );
  }
  const stale = entry.requested !== null && askIsStale({ created: entry.requested }, now);
  const node = entry.kind === "node" ? entry.card : null;
  const decide = (approve: boolean) =>
    entry.kind === "user"
      ? answers.decideUser(entry.card, approve)
      : answers.decideNode(entry.card, approve);
  return (
    <>
      <Button
        data-reader-primary={stale ? undefined : ""}
        disabled={node !== null && !node.open}
        onClick={() => decide(true)}
        size="dense"
        type="button"
        variant={stale ? "outline" : "default"}
      >
        {entry.kind === "user" ? "Approve" : "Approve and run"}
      </Button>
      {node !== null && !node.deniable ? null : (
        <Button
          disabled={node !== null && !node.open}
          onClick={() => decide(false)}
          size="dense"
          type="button"
          variant="outline"
        >
          Deny
        </Button>
      )}
      <CiteItem item={entry.item} />
    </>
  );
}

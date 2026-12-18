import type { Vocab } from "@overlord/api/vocab";
import type { Glance } from "@overlord/core/inbox/glance";
import { word } from "@overlord/core/vocab";
import { StatSegment, StatStrip } from "@/components/molecules/StatStrip";
import { plural } from "@/lib/plural";

/**
 * The line over the Inbox table that answers the owner's first question before they read a row, as Tasks' pulse does:
 * how many todos need them, and how many of those ask them something or have failed, each in the tone its row wears.
 * Both classes read as what the todos do ("asking you", "failed"), not as their state's word, which is no count's noun.
 * A class with nothing in it draws nothing; nothing needing them says so in neutral words. On a phone it is a bare
 * line, without its frame or the noun, so it stays one line and the first todo stays high.
 */
export function InboxGlance({ glance, vocab }: { readonly glance: Glance; readonly vocab: Vocab }) {
  const { needs, asking, failed } = glance;
  return (
    <StatStrip
      bare
      label="Messages at a glance"
      lead={
        needs === 0 ? (
          `No ${word(vocab, "todo", { many: true })} need you`
        ) : (
          <>
            {needs} <span className="max-md:sr-only">{word(vocab, "todo", { count: needs })} </span>
            {plural(needs, "needs", "need")} you
          </>
        )
      }
    >
      <StatSegment count={asking} label="asking you" tone="info" />
      <StatSegment count={failed} label="failed" tone="destructive" />
    </StatStrip>
  );
}

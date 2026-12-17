import type { Vocab } from "@overlord/api/vocab";
import type { Glance } from "@overlord/core/inbox/glance";
import { word } from "@overlord/core/vocab";
import { Segment } from "@/features/sessions/Pulse";
import { glanceText } from "./Glance.i18n";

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
    <section
      aria-label={glanceText("label")}
      className="flex min-h-8 flex-wrap items-center gap-x-5 gap-y-1 rounded-md border bg-card px-3 py-1.5 text-xs text-muted-foreground max-md:min-h-0 max-md:gap-x-3 max-md:border-0 max-md:bg-transparent max-md:p-0"
    >
      <span className="text-foreground tabular-nums">
        {needs === 0
          ? glanceText("none", { todos: word(vocab, "todo", { many: true }) })
          : glanceText.rich("needs", {
              needs,
              noun: (inner) => <span className="max-md:sr-only">{inner}</span>,
              todo: word(vocab, "todo", { count: needs }),
            })}
      </span>
      <ul className="flex flex-wrap items-center gap-x-4 gap-y-1 max-md:gap-x-3">
        <Segment count={asking} label={glanceText("asking")} tone="bg-info-core" />
        <Segment count={failed} label={glanceText("failed")} tone="bg-destructive-core" />
      </ul>
    </section>
  );
}

import { useMimicCard } from "@overlord/core/settings/mimic";
import { Callout } from "@/components/panel/Callout";
import { Badge } from "@/components/ui/badge";
import { ConnectClaudeAccount } from "../usage/ConnectClaudeAccount";
import { mimicCardText } from "./MimicCard.i18n";

/**
 * The Models page's Mimic card: where Mimic is, whether it answers with its key, the models it lists and when it was
 * last read. Mimic not answering, or not set up, is a callout saying what to do; Mimic with no Claude account is the
 * sign-in that connects one.
 */
export function MimicCard({ project }: { readonly project: string }) {
  const card = useMimicCard(project);
  if (card.kind === "failed") {
    return (
      <Callout title={mimicCardText("notRead")} tone="fault">
        {card.message}
      </Callout>
    );
  }
  if (card.kind === "loading") {
    return <p className="text-muted-foreground text-sm">{mimicCardText("asking")}</p>;
  }
  const { checked, flags: extra, look, state } = card;
  return (
    <section
      // i18n-ignore: a product name
      aria-label="Mimic"
      className="flex flex-col gap-3 rounded-xl border bg-card px-4 py-3 text-sm"
    >
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        {/* i18n-ignore: a product name */}
        <h3 className="font-medium">Mimic</h3>
        {/* Running is said in neutral words: a tone in Settings is only a callout's (DESIGN.md). */}
        {look.tone === "ok" ? <span className="text-muted-foreground">{look.badge}</span> : null}
        <span className="ml-auto text-muted-foreground text-xs tabular-nums">{checked}</span>
      </div>
      {look.tone === "ok" ? (
        <p className="max-w-[65ch] text-pretty text-muted-foreground" role="status">
          {look.says}
        </p>
      ) : state.status === "no-account" ? (
        <ConnectClaudeAccount project={project} />
      ) : (
        <Callout className="max-w-[65ch]" title={look.badge} tone="fault">
          <p>{look.says}</p>
          <p>{look.fix}</p>
        </Callout>
      )}
      {state.url === undefined ? null : <p className="font-mono text-xs">{state.url}</p>}
      {state.detail === undefined || state.status === "no-account" ? null : (
        <p className="text-pretty text-muted-foreground text-xs">{state.detail}</p>
      )}
      {extra.length === 0 ? null : (
        <ul className="flex flex-wrap gap-1.5">
          {extra.map((f) => (
            <li key={f}>
              <Badge variant="secondary">{f}</Badge>
            </li>
          ))}
        </ul>
      )}
      <div className="flex flex-wrap items-center gap-1.5">
        <span className="mr-1.5 text-muted-foreground">{mimicCardText("models")}</span>
        {state.models.map((m) => (
          <Badge font="mono" key={m} variant="outline">
            {m}
          </Badge>
        ))}
      </div>
    </section>
  );
}

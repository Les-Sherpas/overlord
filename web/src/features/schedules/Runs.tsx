import { describeSchedule } from "@overlord/core/schedules/cron";

/** A cron expression in words, else as written in mono. */
export function Runs({ expression }: { readonly expression: string }) {
  const words = describeSchedule(expression);
  return words === null ? (
    <code className="font-mono text-muted-foreground text-xs">{expression}</code>
  ) : (
    <span className="text-muted-foreground">{words}</span>
  );
}

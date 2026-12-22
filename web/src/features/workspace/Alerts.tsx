import { promptSession } from "@overlord/api/sessions/actions";
import { dismissAlerts } from "@overlord/api/workspace/alerts";
import { usePanel } from "@overlord/core/panel/context";
import { capitalise } from "@overlord/core/text";
import { agoPast } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import type { Alert, Remedy } from "@overlord/core/workspace/alerts";
import { cn } from "cn";
import { ChevronDownIcon, HourglassIcon, XIcon } from "lucide-react";
import {
  Fragment,
  type ReactNode,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { Button } from "@/components/atoms/Button";
import { SessionLink } from "@/components/atoms/SessionLink";
import { NeedsBand } from "@/components/molecules/NeedsBand";
import { ClearsWhen } from "@/features/blockers/ClearsWhen";
import { SUMMARY } from "@/lib/rowFocus";
import { useIsMobile } from "@/lib/useIsMobile";

/** What goes before the `i`th of `count` names: nothing, ", " or " and " before the last. */
function joiner(i: number, count: number): string {
  if (i === 0) {
    return "";
  }
  return i === count - 1 ? " and " : ", ";
}

/**
 * "w1", "w1 and Ann", "w1, Ann and Bob": each name a link to its chat, 44px tall on touch, followed by the title of the
 * task it runs where `tasks` names one ("Gus (Bust the asset cache)"), as the Tasks table names tasks, never sessions.
 */
export function sessionNames(
  sessions: readonly string[],
  tasks: Readonly<Record<string, string>> = {},
): ReactNode {
  return sessions.map((session, i) => (
    <Fragment key={session}>
      {joiner(i, sessions.length)}
      <SessionLink session={session} className="font-medium underline underline-offset-2">
        {session}
      </SessionLink>
      {tasks[session] === undefined ? null : ` (${tasks[session]})`}
    </Fragment>
  ));
}

/**
 * The one remedy an alert offers: asking the main session, after a confirm, to do it. It shows the verb alone ("Restart Gus"),
 * with no trailing ellipsis that reads as a cut label, wrapping rather than running off a phone's edge; it is named in
 * full ("Ask the main session to restart Gus…") and the confirm says who is asked. The Sessions panel's banner, the home's Needs you strip
 * and a stopped session's chat all offer it through this.
 */
export function AskMain({
  main,
  remedy,
  primary = false,
}: {
  readonly main: string;
  readonly remedy: Remedy;
  /** The remedy is the primary action of a reader's action bar: solid, and the one ⌘↵ presses (`data-reader-primary`). */
  readonly primary?: boolean;
}) {
  const { project, prompt, vocab } = usePanel();
  const role = word(vocab, "main-session");
  return (
    <Button
      aria-label={`Ask the ${role} to ${remedy.verb}…`}
      // `shrink min-w-0` over the button's own `shrink-0`: a long remedy ("Restart Ann, Bob, … and Hal") wraps inside
      // the row instead of pushing Dismiss off a phone's edge.
      className="h-auto min-h-7 min-w-0 shrink py-1 text-left whitespace-normal pointer-coarse:h-auto pointer-coarse:min-h-11"
      onClick={() =>
        prompt({
          act: () => ({
            failed: `ask the ${role} to ${remedy.verb}`,
            label: `asked the ${role} to ${remedy.verb}`,
            run: () => promptSession(project, main, remedy.message),
          }),
          confirm: "Ask",
          description: `${main} gets it after its current turn and decides what to do; nothing changes until it acts.`,
          fields: [],
          title: `Ask the ${role} to ${remedy.verb}?`,
        })
      }
      data-reader-primary={primary ? "" : undefined}
      size="dense"
      variant={primary ? "default" : "outline"}
    >
      {capitalise(remedy.verb)}
    </Button>
  );
}

/**
 * When an alert's condition held, in one line under it: since when, when the fact says, and the read that last saw it
 * (`since 12m ago · held 4s ago`).
 */
function heldLine(alert: Alert, readAt: number, now: number): string {
  const since = agoPast(alert.since, now);
  const held = `held ${agoPast(readAt, now)}`;
  return since === "" ? held : `since ${since} · ${held}`;
}

/**
 * One alert: what happened and what it means, the system's own text behind Details, then what clears it and when it
 * last held, as a Blockers card says it, then its one remedy (`AskMain`) and Dismiss after it, both under the text on a
 * phone, so neither sits at the edge a thumb scrolls past. On a phone the row keeps to what happened and its actions on
 * one line: what it means joins the system's text behind a Details toggle in that line, opening under it, so an alert
 * costs the table as little of the screen as it can.
 */
function AlertRow({
  alert,
  main,
  now,
  readAt,
}: {
  readonly alert: Alert;
  readonly main: string | null;
  readonly now: number;
  readonly readAt: number;
}) {
  const { act, project } = usePanel();
  const phone = useIsMobile();
  const [more, setMore] = useState(false);
  const moreId = useId();
  const label = `${alert.sessions.join(", ")} ${alert.what}`.trim();
  const why = alert.why === "" ? null : alert.why;
  const detail =
    alert.detail === null ? null : <p className="font-mono break-all">{alert.detail}</p>;
  const folds = phone && (why !== null || detail !== null);
  return (
    <li className="flex items-start gap-2 py-1.5">
      <div className="flex min-w-0 flex-1 flex-col gap-1 sm:flex-row sm:items-start sm:gap-2">
        <div className="flex min-w-0 flex-1 flex-col py-0.5">
          <p className="text-pretty break-words">
            {alert.sessions.length === 0 ? null : <>{sessionNames(alert.sessions, alert.tasks)} </>}
            {alert.what}
            {why === null || phone ? null : `: ${why}`}
          </p>
          <p className="flex min-w-0 flex-wrap items-center gap-x-2 text-xs text-muted-foreground tabular-nums">
            <ClearsWhen icon={HourglassIcon} label={alert.clears} />
            <span aria-hidden="true">·</span>
            <span>{heldLine(alert, readAt, now)}</span>
          </p>
          {detail === null || phone ? null : (
            <details className="text-xs">
              <summary className={SUMMARY}>Details</summary>
              <div className="pt-1">{detail}</div>
            </details>
          )}
        </div>
        <div className="flex min-w-0 items-start gap-1 sm:max-w-1/2 sm:shrink-0">
          {main === null || alert.remedy === null ? null : (
            <AskMain main={main} remedy={alert.remedy} />
          )}
          {folds ? (
            <Button
              aria-controls={moreId}
              aria-expanded={more}
              className="pointer-coarse:h-11"
              onClick={() => setMore(!more)}
              size="dense"
              variant="ghost"
            >
              Details
              <ChevronDownIcon
                className={cn("transition-transform", more && "rotate-180")}
                data-icon="inline-end"
              />
            </Button>
          ) : null}
          <Button
            aria-label={`Dismiss until it recurs: ${label}`}
            className="ml-auto pointer-coarse:size-11"
            onClick={() =>
              act({
                failed: `dismiss the alert ${label}`,
                label: `dismissed: ${label} (shown again if it recurs)`,
                run: () => dismissAlerts(project, alert.keys),
              })
            }
            size="dense"
            iconOnly
            title="Dismiss until it recurs"
            variant="ghost"
          >
            <XIcon />
          </Button>
        </div>
        {folds ? (
          <div className="flex flex-col gap-1 pb-1 text-xs" hidden={!more} id={moreId}>
            {why === null ? null : <p className="text-pretty">{capitalise(why)}.</p>}
            {detail}
          </div>
        ) : null}
      </div>
    </li>
  );
}

function activeKeys(alerts: readonly Alert[]): Set<string> {
  const keys = new Set<string>();
  for (const alert of alerts) {
    for (const key of alert.keys) {
      keys.add(key);
    }
  }
  return keys;
}

/**
 * The alerts that need the owner, in the warn band the home's Needs you strip is drawn in (`NeedsBand`), every alert
 * blocking, most severe first (`readAlerts`): the first open with its remedy, the rest folded on a phone to one line
 * naming each ("Gus stopped · builds paused") until the band is opened, so the table's first row still starts high on the
 * screen. An alert arriving between polls is said aloud once, through a polite live region that stays mounted.
 * `main` is the main session each remedy asks; null while the workspace has none, and then alerts offer only Dismiss.
 * `readAt` is when the snapshot the alerts were read from was fetched: each held then.
 */
export function Alerts({
  alerts,
  main,
  now,
  readAt,
}: {
  readonly alerts: readonly Alert[];
  readonly main: string | null;
  readonly now: number;
  readonly readAt: number;
}) {
  const present = useRef<Set<string> | null>(null);
  const [announcement, announce] = useState("");
  // Compare committed snapshots, including recovery; polling the same episode stays quiet.
  useEffect(() => {
    const previous = present.current;
    const next = activeKeys(alerts);
    present.current = next;
    if (previous === null) {
      return;
    }
    const fresh = alerts.filter((a) => a.keys.some((k) => !previous.has(k)));
    if (fresh.length === 0) {
      if (next.size < previous.size) {
        announce("");
      }
    } else {
      const text = `New ${fresh.length === 1 ? "alert" : "alerts"}: ${fresh.map((a) => a.short).join(", ")}`;
      // Two successive new alerts can have different keys but the same spoken words.
      announce((current) => (current === text ? `${text}\u00a0` : text));
    }
  }, [alerts]);
  return (
    <>
      <p aria-atomic="true" aria-live="polite" className="sr-only">
        {announcement}
      </p>
      {alerts.length === 0 ? null : (
        <NeedsBand
          folded={true}
          label="Alerts"
          line={alerts.map((a) => a.short).join(" · ")}
          noun="every alert"
          rows={alerts.map((a) => (
            <AlertRow alert={a} key={a.keys.join(" ")} main={main} now={now} readAt={readAt} />
          ))}
        />
      )}
    </>
  );
}

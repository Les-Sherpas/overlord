import { promptSession } from "@overlord/api/sessions/actions";
import { dismissAlerts } from "@overlord/api/workspace/alerts";
import { usePanel } from "@overlord/core/panel/context";
import { capitalise } from "@overlord/core/text";
import { word } from "@overlord/core/vocab";
import type { Alert, Remedy } from "@overlord/core/workspace/alerts";
import { cn } from "cn";
import { ChevronDownIcon, XIcon } from "lucide-react";
import {
  Fragment,
  type ReactNode,
  useEffect,
  useEffectEvent,
  useId,
  useRef,
  useState,
} from "react";
import { SUMMARY } from "@/components/panel/Section";
import { SessionLink } from "@/components/panel/SessionLink";
import { Button } from "@/components/ui/button";
import { useIsMobile } from "@/components/ui/use-mobile";
import { NeedsBand } from "@/features/asks/NeedsBand";
import { workspaceText } from "./workspace.i18n";

/** What goes before the `i`th of `count` names: nothing, ", " or " and " before the last. */
function joiner(i: number, count: number): string {
  if (i === 0) {
    return "";
  }
  return workspaceText(i === count - 1 ? "and" : "comma");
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
export function AskMain({ main, remedy }: { readonly main: string; readonly remedy: Remedy }) {
  const { project, prompt, vocab } = usePanel();
  const role = word(vocab, "main-session");
  return (
    <Button
      aria-label={workspaceText("askLabel", { role, verb: remedy.verb })}
      // `shrink min-w-0` over the button's own `shrink-0`: a long remedy ("Restart Ann, Bob, … and Hal") wraps inside
      // the row instead of pushing Dismiss off a phone's edge.
      className="h-auto min-h-7 min-w-0 shrink py-1 text-left whitespace-normal pointer-coarse:h-auto pointer-coarse:min-h-11"
      onClick={() =>
        prompt({
          act: () => ({
            failed: workspaceText("askFailed", { role, verb: remedy.verb }),
            label: workspaceText("asked", { role, verb: remedy.verb }),
            run: () => promptSession(project, main, remedy.message),
          }),
          confirm: workspaceText("ask"),
          description: workspaceText("askWhat", { main }),
          fields: [],
          title: workspaceText("askTitle", { role, verb: remedy.verb }),
        })
      }
      size="sm"
      variant="outline"
    >
      {capitalise(remedy.verb)}
    </Button>
  );
}

/**
 * One alert: what happened and what it means, the system's own text behind Details, then its one remedy (`AskMain`)
 * and Dismiss after it, both under the text on a phone, so neither sits at the edge a thumb scrolls past. On a phone
 * the row keeps to what happened and its actions on one line: what it means joins the system's text behind a Details
 * toggle in that line, opening under it, so an alert costs the table as little of the screen as it can.
 */
function AlertRow({ alert, main }: { readonly alert: Alert; readonly main: string | null }) {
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
            {why === null || phone ? null : workspaceText("whySuffix", { why })}
          </p>
          {detail === null || phone ? null : (
            <details className="text-xs">
              <summary className={SUMMARY}>{workspaceText("details")}</summary>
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
              size="sm"
              variant="ghost"
            >
              {workspaceText("details")}
              <ChevronDownIcon
                className={cn("transition-transform", more && "rotate-180")}
                data-icon="inline-end"
              />
            </Button>
          ) : null}
          <Button
            aria-label={workspaceText("dismissLabel", { label })}
            className="ml-auto pointer-coarse:size-11"
            onClick={() =>
              act({
                failed: workspaceText("dismissFailed", { label }),
                label: workspaceText("dismissed", { label }),
                run: () => dismissAlerts(project, alert.keys),
              })
            }
            size="icon-sm"
            title={workspaceText("dismiss")}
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

/**
 * The alerts that need the owner, in the warn band the home's Needs you strip is drawn in (`NeedsBand`), every alert
 * blocking, most severe first (`readAlerts`): the first open with its remedy, the rest folded on a phone to one line
 * naming each ("Gus stopped · Eve stuck") until the band is opened, so the table's first row still starts high on the
 * screen. An alert arriving between polls is said aloud once, through a polite live region that stays mounted.
 * `main` is the main session each remedy asks; null while the workspace has none, and then alerts offer only Dismiss.
 */
export function Alerts({
  alerts,
  main,
}: {
  readonly alerts: readonly Alert[];
  readonly main: string | null;
}) {
  const heard = useRef(new Set(alerts.flatMap((a) => a.keys)));
  const [announcement, announce] = useState("");
  const keys = alerts.map((a) => a.keys.join(" ")).join("\n");
  // The latest alerts, read when their keys change: `alerts` itself is rebuilt every render.
  const hear = useEffectEvent(() => {
    const fresh = alerts.filter((a) => a.keys.some((k) => !heard.current.has(k)));
    for (const a of alerts) {
      for (const k of a.keys) {
        heard.current.add(k);
      }
    }
    if (fresh.length > 0) {
      announce(
        workspaceText("newAlerts", {
          alerts: fresh.map((a) => a.short).join(", "),
          n: fresh.length,
        }),
      );
    }
  });
  useEffect(() => {
    // No key, nothing to hear.
    if (keys !== "") {
      hear();
    }
  }, [keys]);
  return (
    <>
      <p aria-live="polite" className="sr-only">
        {announcement}
      </p>
      {alerts.length === 0 ? null : (
        <NeedsBand
          folded={true}
          label={workspaceText("alerts")}
          line={alerts.map((a) => a.short).join(" · ")}
          noun={workspaceText("everyAlert")}
          rows={alerts.map((a) => <AlertRow alert={a} key={a.keys.join(" ")} main={main} />)}
        />
      )}
    </>
  );
}

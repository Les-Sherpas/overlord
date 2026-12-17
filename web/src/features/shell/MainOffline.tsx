import { ago } from "@overlord/core/time";
import { Link } from "@tanstack/react-router";
import { OctagonXIcon, XIcon } from "lucide-react";
import { useRef, useState } from "react";
import { Button, buttonVariants } from "@/components/ui/button";
import { shellText } from "./shell.i18n";

/**
 * The app's one banner about the main session: drawn while no rpc child holds its home (`status.main_bound` false), so nothing
 * gets dispatched, answered or merged. Messages between a session and the main one never raise it. "Since" is
 * when this visit first saw the main session gone, the snapshot carrying no time for it.
 */
export function MainOffline({
  home,
  main,
  mainWord,
  project,
  now,
}: {
  /** The page is the home, the main session's chat already: no link to it. */
  readonly home: boolean;
  readonly main: string;
  /** The vocabulary's word for the main, for the link. */
  readonly mainWord: string;
  readonly project: string;
  readonly now: number;
}) {
  const since = useRef(now);
  const [dismissed, setDismissed] = useState(false);
  if (dismissed) {
    return null;
  }
  return (
    <div
      className="flex items-center gap-3 border-b border-destructive-border bg-destructive-soft px-4 py-1 text-sm text-destructive"
      role="alert"
    >
      <OctagonXIcon aria-hidden="true" className="size-4 shrink-0" />
      <p className="min-w-0 flex-1 truncate">
        <span className="font-semibold">{shellText("mainOffline", { main })}</span>
        {now - since.current < 60_000
          ? ""
          : shellText("mainOfflineSince", { ago: ago(since.current, now) })}
        {/* One line (DESIGN.md rule one): on a phone the why is read aloud only, at the desk it is cut to the line. */}
        <span className="max-md:sr-only">{shellText("mainOfflineWhy")}</span>
      </p>
      {home ? null : (
        <Link
          className={buttonVariants({
            className: "pointer-coarse:h-11",
            size: "sm",
            variant: "outline",
          })}
          search={{ project }}
          to="/"
        >
          {shellText("open", { what: mainWord })}
        </Link>
      )}
      <Button
        aria-label={shellText("dismissSession")}
        className="shrink-0"
        onClick={() => setDismissed(true)}
        size="icon-sm"
        title={shellText("dismiss")}
        variant="ghost"
      >
        <XIcon aria-hidden="true" />
      </Button>
    </div>
  );
}

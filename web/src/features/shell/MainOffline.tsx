import { ago } from "@overlord/core/time";
import { Link } from "@tanstack/react-router";
import { OctagonXIcon } from "lucide-react";
import { useRef, useState } from "react";
import { buttonVariants } from "@/components/atoms/Button";
import { Banner } from "@/components/molecules/Banner";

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
    <Banner
      action={
        home ? null : (
          <Link
            className={buttonVariants({
              className: "pointer-coarse:h-11",
              size: "dense",
              variant: "outline",
            })}
            search={{ project }}
            to="/"
          >
            Open {mainWord}
          </Link>
        )
      }
      detail=": its session isn't running, so nothing gets dispatched, answered or merged."
      dismissLabel="Dismiss the session warning"
      icon={OctagonXIcon}
      lead={`${main} is offline${now - since.current < 60_000 ? "" : `, since ${ago(since.current, now)}`}`}
      onDismiss={() => setDismissed(true)}
      tone="fault"
    />
  );
}

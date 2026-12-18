import { messageOf } from "@overlord/api/errors";
import { isUnreachable } from "@overlord/core/shell/unreachable";
import { type ErrorComponentProps, useRouter } from "@tanstack/react-router";
import { useEffect } from "react";
import { Button } from "@/components/atoms/Button";
import { RouteError } from "@/components/organisms/RouteError";
import { Gate } from "@/components/templates/Gate";

/** How often the page asks again on its own while the Mac stays out of reach. */
export const RETRY_MS = 15_000;

/**
 * The first page an owner opens when the app shell loaded (from the service worker's cache, or a browser that kept it)
 * but overlordd did not answer who is signed in: what is wrong in words, and a retry. It retries on its own once the
 * device is back online and every `RETRY_MS`, so a Mac that wakes up draws the app without a tap.
 */
export function Unreachable({
  error,
  onRetry,
}: {
  readonly error: unknown;
  readonly onRetry: () => void;
}) {
  useEffect(() => {
    window.addEventListener("online", onRetry);
    const timer = window.setInterval(onRetry, RETRY_MS);
    return () => {
      window.removeEventListener("online", onRetry);
      window.clearInterval(timer);
    };
  }, [onRetry]);
  const offline = !navigator.onLine;
  const detail = messageOf(error);
  return (
    <Gate
      description={
        offline
          ? "This device is offline. Overlord opens as soon as it is back on a network."
          : "Your Mac didn't answer: it may be asleep, off the network, or overlordd may be stopped. Overlord opens as soon as it answers."
      }
      footer={offline || detail === "" ? undefined : detail}
      title="Overlord can't reach your Mac"
    >
      <Button onClick={onRetry} variant="outline">
        Try again
      </Button>
    </Gate>
  );
}

/**
 * What the signed-in layout draws when its session check fails: the unreachable page when overlordd never answered,
 * else the routes' usual error with its retry.
 */
export function AuthedError(props: ErrorComponentProps) {
  const router = useRouter();
  const { error, reset } = props;
  if (!isUnreachable(error)) {
    return <RouteError {...props} />;
  }
  return (
    <Unreachable
      error={error}
      onRetry={() => {
        reset();
        void router.invalidate();
      }}
    />
  );
}

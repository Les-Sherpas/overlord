import { cn } from "cn";

/**
 * The only way a card's HTML is drawn: in a frame that runs its scripts and nothing else. `sandbox="allow-scripts"`
 * alone gives it an opaque origin, so it reads none of this app's storage or cookies and cannot reach its DOM or submit
 * forms, and the CSP closes the network (no `connect-src`, so `default-src 'none'` applies; images only inline). The
 * buttons are never in the body: the host draws them outside the frame (`ActionCard`).
 */
const CARD_CSP =
  "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data: blob:";

export function ActionCardBody({
  html,
  title,
  className,
}: {
  readonly html: string;
  readonly title: string;
  readonly className?: string;
}) {
  return (
    <iframe
      className={cn("h-80 w-full resize-y rounded-md border bg-white", className)}
      referrerPolicy="no-referrer"
      sandbox="allow-scripts"
      srcDoc={`<meta http-equiv="Content-Security-Policy" content="${CARD_CSP}">${html}`}
      title={title}
    />
  );
}

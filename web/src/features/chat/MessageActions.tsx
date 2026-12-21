import { type CiteSource, useComposer } from "@overlord/core/chat/cite";
import { cn } from "cn";
import { TextQuoteIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import { PinMessageButton } from "@/features/pins/PinMessageButton";
import { TicketFromMessageButton } from "./TicketFromMessage";

/** The data a message's row carries for the selection's Cite (`CiteSelection`) and a citation's jump to it. */
export function citeData(source: CiteSource): Record<string, string> {
  return {
    "data-cite-author": source.author,
    ...(source.at === null ? {} : { "data-cite-at": String(source.at) }),
    ...(source.key === null ? {} : { "data-cite-key": source.key }),
  };
}

/**
 * Cite the whole message: shown on hover or keyboard focus of its row. Not drawn on touch, where nothing hovers and an
 * unseen 44px button over the reply's first line would catch a scrolling thumb: a selection's Cite does it there
 * (`CiteSelection`).
 */
function CiteWhole({
  className,
  excerpt,
  source,
}: {
  readonly className?: string;
  readonly excerpt: string;
  readonly source: CiteSource;
}) {
  const { cite } = useComposer();
  return (
    <Button
      aria-label="Cite this message"
      className={cn(
        "opacity-0 group-focus-within/msg:opacity-100 group-hover/msg:opacity-100 pointer-coarse:hidden",
        className,
      )}
      onClick={() => cite({ excerpt, source })}
      size="inline"
      iconOnly
      title="Cite this message in your reply"
      variant="outline"
    >
      <TextQuoteIcon />
    </Button>
  );
}

/**
 * What can be done with a whole message: cite it, pin it, spin it off as a ticket. A message with no entry key (one not
 * yet persisted) can only be cited: a pin and a ticket name the message by it.
 */
export function MessageActions({
  className,
  buttonClassName = "",
  excerpt,
  lensId,
  session,
  source,
}: {
  readonly className?: string;
  readonly buttonClassName?: string;
  readonly excerpt: string;
  readonly session: string;
  readonly source: CiteSource;
  /** The lens the message carries: a pin of it keeps the lens live in the Pins list. */
  readonly lensId?: string | undefined;
}) {
  return (
    <div className={cn("flex items-center gap-1", className)}>
      <CiteWhole className={buttonClassName} excerpt={excerpt} source={source} />
      {source.key === null ? null : (
        <>
          <PinMessageButton
            at={source.at}
            author={source.author}
            className={buttonClassName}
            entryKey={source.key}
            lensId={lensId}
            session={session}
            text={excerpt}
          />
          <TicketFromMessageButton
            at={source.at}
            author={source.author}
            className={buttonClassName}
            entryKey={source.key}
            session={session}
            text={excerpt}
          />
        </>
      )}
    </div>
  );
}

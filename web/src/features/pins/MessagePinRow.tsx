import type { MessagePin } from "@overlord/api/client/types.gen";
import { USER } from "@overlord/core/chat/cite";
import { sessionLink, usePanel } from "@overlord/core/panel/context";
import type { ReactNode } from "react";
import { Button } from "@/components/atoms/Button";
import { When } from "@/components/atoms/When";
import { flashMessage } from "./flashMessage";

/** One pinned message in the Pins list: who said it and when, its text, the lens it carried, and Open and Unpin. */
export function MessagePinRow({
  pin,
  project,
  onUnpin,
  renderLens,
}: {
  readonly pin: MessagePin;
  readonly project: string;
  readonly onUnpin: (id: string) => void;
  readonly renderLens?: ((lensId: string, project: string) => ReactNode) | undefined;
}) {
  const { open } = usePanel();
  const lens = pin.lens_id === null ? null : renderLens?.(pin.lens_id, project);
  return (
    <li
      className="flex min-w-0 flex-col gap-1 border-b border-border px-3 py-2 last:border-b-0"
      data-slot="message-pin"
    >
      <div className="flex min-w-0 items-center gap-2 text-xs text-muted-foreground">
        <span className="truncate font-medium text-foreground">
          {pin.author === USER ? `You in ${pin.session}` : pin.author}
        </span>
        {pin.said_ts === null ? null : <When at={pin.said_ts} />}
      </div>
      <p className="line-clamp-3 min-w-0 whitespace-pre-wrap text-sm [overflow-wrap:anywhere]">
        {pin.text}
      </p>
      {lens}
      <div className="flex justify-end gap-1">
        <Button
          onClick={() => {
            open(sessionLink(pin.session, project));
            flashMessage(pin.entry_key);
          }}
          size="inline"
          variant="ghost"
        >
          Open
        </Button>
        <Button onClick={() => onUnpin(pin.id)} size="inline" variant="ghost">
          Unpin
        </Button>
      </div>
    </li>
  );
}

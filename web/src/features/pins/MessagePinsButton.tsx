import { snapshotQuery } from "@overlord/api/snapshot";
import { useMessagePins, usePinMessage } from "@overlord/core/chat/useMessagePins";
import type { PanelLink } from "@overlord/core/panel/context";
import { useQuery } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import { PinIcon } from "lucide-react";
import type { ReactNode } from "react";
import { useState } from "react";
import { HeaderMenuButton } from "@/components/organisms/HeaderMenuButton";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";
import { MessagePinRow } from "./MessagePinRow";

/**
 * The page head's Pins button, drawn by `PageHeader` after Blockers: the messages the user pinned in this workspace,
 * newest first. Drawn only while there is one; it opens a dropdown under the button, a sheet from the bottom edge on a
 * phone. `renderLens` draws a pin that carried a lens, given the lens id and the workspace, under its row; without it the pin shows its text alone.
 */
export function MessagePinsButton({
  renderLens,
}: {
  readonly renderLens?: ((lensId: string, project: string) => ReactNode) | undefined;
}) {
  const dock = useDockOrNull();
  return dock === null ? null : <MessagePinsMenu project={dock.project} renderLens={renderLens} />;
}

function MessagePinsMenu({
  project,
  renderLens,
}: {
  readonly project: string;
  readonly renderLens?: ((lensId: string, project: string) => ReactNode) | undefined;
}) {
  const router = useRouter();
  const pins = useMessagePins(project);
  const { unpin } = usePinMessage(project);
  const panel = useQuery(snapshotQuery(project)).data;
  const [open, setOpen] = useState(false);
  const count = pins?.length ?? 0;
  if (pins === null || panel === undefined) {
    return null;
  }
  return (
    <WorkspacePage
      hrefOf={(link: PanelLink) => router.buildLocation(link).href}
      open={(link: PanelLink) => void router.navigate(link)}
      project={project}
      vocab={panel.vocab}
    >
      <HeaderMenuButton
        count={count}
        hidden={count === 0}
        icon={<PinIcon aria-hidden="true" />}
        label={count === 1 ? "1 pin" : `${count} pins`}
        onOpenChange={setOpen}
        open={open}
        title="Pins"
      >
        <ul className="flex min-w-0 flex-col">
          {pins.map((pin) => (
            <MessagePinRow
              key={pin.id}
              onUnpin={unpin}
              pin={pin}
              project={project}
              renderLens={renderLens}
            />
          ))}
        </ul>
      </HeaderMenuButton>
    </WorkspacePage>
  );
}

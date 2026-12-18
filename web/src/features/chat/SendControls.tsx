import type { Delivery } from "@overlord/core/chat/delivery";
import { ActionButton } from "./ActionButton";
import { RouteChooser, RouteControl } from "./RouteControl";

/** The route (a phone's chooser, else the control) and the one action whose label is the destination. */
export function SendControls({
  armed,
  blocked,
  busy,
  holding,
  live,
  onPress,
  phone,
  route,
  setRoute,
}: {
  /** The Stop button's first press is armed: its second stops the turn. */
  readonly armed: boolean;
  readonly blocked: boolean;
  readonly busy: boolean;
  readonly holding: string | null;
  readonly live: boolean;
  readonly onPress: () => void;
  readonly phone: boolean;
  readonly route: Delivery | null;
  readonly setRoute: (route: Delivery) => void;
}) {
  return (
    <>
      {phone ? (
        <RouteChooser busy={busy} disabled={!live} onChange={setRoute} value={route} />
      ) : (
        <RouteControl busy={busy} disabled={!live} onChange={setRoute} value={route} />
      )}
      <span className="ml-1.5" />
      <ActionButton
        armed={armed}
        blocked={blocked}
        holding={holding}
        onPress={onPress}
        route={route}
      />
    </>
  );
}

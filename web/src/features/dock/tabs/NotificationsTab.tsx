import { Centre } from "@/features/notify/Centre";
import { useDock } from "../DockProvider";

/** The Notifications tab's body: the notification centre of the dock's workspace. */
export function NotificationsTab() {
  return <Centre project={useDock().project} />;
}

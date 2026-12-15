import { popOf } from "@overlord/core/notify/notify";
import { useEffect } from "react";
import { notifications, useNotifications } from "@/lib/notify";
import { overMainChat, PopUp } from "./PopUp";
import { FloatingWork } from "./WorkSlot";

/** Each announcement in its live region; the same words said twice differ by a trailing space, so they are said again. */
function Announcer() {
  const { announcement } = useNotifications();
  const text =
    announcement === null ? "" : `${announcement.text}${announcement.n % 2 === 0 ? "" : "\u00a0"}`;
  return (
    <>
      <p aria-atomic="true" aria-live="polite" className="sr-only" role="status">
        {announcement?.assertive === false ? text : ""}
      </p>
      <p aria-atomic="true" aria-live="assertive" className="sr-only">
        {announcement?.assertive === true ? text : ""}
      </p>
    </>
  );
}

/**
 * The notifications' own layer, mounted once beside the router so every page has it (sign-in and enrolment too): the
 * pop-up, the work lines where no composer holds them, and the live regions. Escape closes the pop-up (it stays in the
 * centre), never everything, and never while a dialog of the page holds the keyboard.
 */
export function NotifyLayer() {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) {
        return;
      }
      if (
        overMainChat() ||
        document.querySelector('[role="dialog"], [role="alertdialog"]:not([data-notify])') !== null
      ) {
        return;
      }
      const shown = popOf(notifications.snapshot());
      if (shown !== null) {
        notifications.dismiss(shown.entry.id);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
  return (
    <>
      <PopUp />
      <FloatingWork />
      <Announcer />
    </>
  );
}

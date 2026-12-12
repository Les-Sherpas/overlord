/** What a finger presses that takes no typing: a tap on one acts, it never needs the focus to leave the box first. */
const TAPPABLE =
  'button, a[href], [role="button"], [role="tab"], [role="menuitem"], [role="option"]';
/** A menu's trigger opens on the press itself, before anything moves: keeping the focus would stop that press. */
const OPENS_ON_PRESS = '[aria-haspopup="menu"]';
/** The chat composer's box, whose focus stands the phone's tab bar down (`Shell`'s nav). */
const BOX = "[data-composer] textarea";

/**
 * While the composer's box has the focus on touch, a finger's press on a control keeps it there: the press would blur
 * the box, the tab bar would come back and push everything above it 57px up between the finger's down and up, and the
 * tap would land on whatever slid under it. The click still fires; a menu it opens takes the focus itself once open.
 * Typing fields and menu triggers are left alone: a tap there moves the focus, or opens the menu, as it should. Returns the uninstall.
 */
export function installSteadyTaps(doc: Document = document): () => void {
  const onPointerDown = (event: PointerEvent) => {
    const box = doc.activeElement;
    if (
      event.pointerType === "mouse" ||
      !(box instanceof HTMLTextAreaElement) ||
      !box.matches(BOX)
    ) {
      return;
    }
    const target = event.target;
    const control = target instanceof Element && target !== box ? target.closest(TAPPABLE) : null;
    if (control !== null && !control.matches(OPENS_ON_PRESS)) {
      event.preventDefault();
    }
  };
  doc.addEventListener("pointerdown", onPointerDown, true);
  return () => doc.removeEventListener("pointerdown", onPointerDown, true);
}

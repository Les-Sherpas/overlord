import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect } from "vitest";

/**
 * The × beside the dock tab named `tab`: the button after it, hidden from assistive tech (the focused tab's Delete is
 * its keyboard path), so found from its tab, and checked to say `tip` on hover.
 */
export async function closeOfTab(tab: string | RegExp, tip: string | RegExp): Promise<HTMLElement> {
  const close = screen.getByRole("tab", { name: tab }).nextElementSibling;
  expect(close).toBeInstanceOf(HTMLButtonElement);
  const button = close as HTMLButtonElement;
  await userEvent.hover(button);
  expect((await screen.findByRole("tooltip", { name: tip })).textContent).toMatch(tip);
  return button;
}

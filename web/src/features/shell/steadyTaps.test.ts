import { fireEvent } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { installSteadyTaps } from "./steadyTaps";

let uninstall = () => {};

afterEach(() => {
  uninstall();
  document.body.innerHTML = "";
});

function setup() {
  document.body.innerHTML =
    '<div data-composer=""><textarea></textarea><button type="button"><span>Model</span></button><input /><button aria-haspopup="menu" type="button">More</button></div>';
  uninstall = installSteadyTaps();
  const box = document.querySelector("textarea") as HTMLTextAreaElement;
  const chip = document.querySelector("span") as HTMLElement;
  const field = document.querySelector("input") as HTMLInputElement;
  const menu = document.querySelector('[aria-haspopup="menu"]') as HTMLElement;
  return { box, chip, field, menu };
}

/** Whether a press of `pointerType` on `el` keeps its default (fireEvent returns false once prevented). */
const pressKeepsDefault = (el: Element, pointerType: string) =>
  fireEvent.pointerDown(el, { pointerType });

describe("installSteadyTaps", () => {
  it("keeps the box's focus through a finger's press on a control, so nothing moves under it", () => {
    const { box, chip } = setup();
    box.focus();
    expect(pressKeepsDefault(chip, "touch")).toBe(false);
  });

  it("leaves a mouse, a typing field, a menu trigger and a box without the focus alone", () => {
    const { box, chip, field, menu } = setup();
    box.focus();
    expect(pressKeepsDefault(chip, "mouse")).toBe(true);
    expect(pressKeepsDefault(field, "touch")).toBe(true);
    expect(pressKeepsDefault(menu, "touch")).toBe(true);
    box.blur();
    expect(pressKeepsDefault(chip, "touch")).toBe(true);
  });
});

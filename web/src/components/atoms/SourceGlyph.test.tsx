import { sourceLabel } from "@overlord/core/sources";
import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import gmail from "@/assets/source-icons/gmail.svg";
import imessage from "@/assets/source-icons/imessage.svg";
import slack from "@/assets/source-icons/slack.svg";
import whatsapp from "@/assets/source-icons/whatsapp.svg";
import { SourceGlyph } from "./SourceGlyph";

/** The picture a mark draws, by its accessible name. */
function pictureOf(name: string): string | null {
  return screen.getByRole("img", { name }).querySelector("img")?.getAttribute("src") ?? null;
}

describe("a source's mark", () => {
  it("draws each service's own logo, named by the source", () => {
    render(
      <>
        <SourceGlyph channel="slack" icon={null} />
        <SourceGlyph channel="gmail-work" icon={null} />
        <SourceGlyph channel="whatsapp" icon={null} />
        <SourceGlyph channel="imessage" icon={null} />
      </>,
    );
    expect(pictureOf("Slack")).toBe(slack);
    expect(pictureOf("Gmail (work)")).toBe(gmail);
    expect(pictureOf("WhatsApp")).toBe(whatsapp);
    expect(pictureOf("iMessage")).toBe(imessage);
  });

  it("tells the two Gmail mailboxes apart by their corner letter on the one logo", () => {
    render(
      <>
        <SourceGlyph channel="gmail-work" icon={null} />
        <SourceGlyph channel="gmail-perso" icon={null} />
      </>,
    );
    const work = screen.getByRole("img", { name: "Gmail (work)" });
    const perso = screen.getByRole("img", { name: "Gmail (personal)" });
    expect(pictureOf("Gmail (work)")).toBe(pictureOf("Gmail (personal)"));
    expect(work.textContent).toBe("W");
    expect(perso.textContent).toBe("P");
  });

  it("draws an uploaded icon in place of the logo, without the corner letter", () => {
    const url = "/api/sources/gmail-work/icon?project=%2Fw&v=0123456789abcdef";
    render(<SourceGlyph channel="gmail-work" icon={url} />);
    expect(pictureOf("Gmail (work)")).toBe(url);
    expect(screen.getByRole("img", { name: "Gmail (work)" }).textContent).toBe("");
  });

  it("draws a source this build does not know as the generic mark, named by its channel", () => {
    render(<SourceGlyph channel="telegram" icon={null} />);
    const mark = screen.getByRole("img", { name: "telegram" });
    expect(mark.querySelector("img")).toBeNull();
    expect(mark.querySelector("svg")).toBeTruthy();
    expect(sourceLabel("telegram")).toBe("telegram");
  });

  it("is left unnamed when a label beside it names the source", () => {
    render(<SourceGlyph channel="slack" decorative={true} icon={null} />);
    expect(screen.queryByRole("img", { name: "Slack" })).toBeNull();
  });
});

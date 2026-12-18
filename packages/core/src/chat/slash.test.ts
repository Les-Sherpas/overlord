import { describe, expect, it } from "vitest";
import { type Chip, chipLabel, type RefRange } from "./chips";
import { itemToken, mentionToken, parseSlash, slashToken } from "./slash";

describe("itemToken", () => {
  it("reads a `%` word at the start of the text and after a space or new line", () => {
    expect(itemToken("%t", 2)).toEqual({ query: "t", start: 0 });
    expect(itemToken("why is %Q1", 10)).toEqual({ query: "Q1", start: 7 });
    expect(itemToken("a\n%", 3)).toEqual({ query: "", start: 2 });
  });

  it("is none inside a word, after a second `%`, or beyond the caret", () => {
    expect(itemToken("50%", 3)).toBeNull();
    expect(itemToken("a%b", 3)).toBeNull();
    expect(itemToken("%t rest", 7)).toBeNull();
  });

  it("is none in code", () => {
    expect(itemToken("run `echo %t", 12)).toBeNull();
    expect(itemToken("```\n%t", 6)).toBeNull();
  });
});

describe("parseSlash", () => {
  it("reads a built-in command and its arguments", () => {
    expect(parseSlash("/compact keep tests")).toEqual({ command: "compact", args: "keep tests" });
    expect(parseSlash("/compact")).toEqual({ command: "compact", args: "" });
    expect(parseSlash("  /model sonnet ")).toEqual({ command: "model", args: "sonnet" });
    expect(parseSlash("/tree")).toEqual({ command: "tree", args: "" });
    expect(parseSlash("/new")).toEqual({ command: "new", args: "" });
    expect(parseSlash("/login")).toEqual({ command: "login", args: "" });
    expect(parseSlash("/login openai-codex")).toEqual({ command: "login", args: "openai-codex" });
    expect(parseSlash("/logout")).toEqual({ command: "logout", args: "" });
  });

  it("passes any other command through as prompt text, for the agent to expand", () => {
    expect(parseSlash("/review the diff")).toEqual({ prompt: "/review the diff" });
    expect(parseSlash("/compactly")).toEqual({ prompt: "/compactly" });
  });

  it("passes plain text through as prompt text", () => {
    expect(parseSlash("hello")).toEqual({ prompt: "hello" });
    expect(parseSlash("a /compact later")).toEqual({ prompt: "a /compact later" });
  });
});

describe("slashToken", () => {
  it("is the command typed so far while the caret is in the first word", () => {
    expect(slashToken("/", 1)).toEqual({ inline: false, query: "", start: 0 });
    expect(slashToken("/com", 4)).toEqual({ inline: false, query: "com", start: 0 });
    expect(slashToken("/compact keep", 3)).toEqual({ inline: false, query: "co", start: 0 });
  });

  it("is an inline skill word after a space or a new line", () => {
    expect(slashToken("please run /do", 14)).toEqual({ inline: true, query: "do", start: 11 });
    expect(slashToken("first\n/vo", 9)).toEqual({ inline: true, query: "vo", start: 6 });
    expect(slashToken("use / now", 5)).toEqual({ inline: true, query: "", start: 4 });
  });

  it("is null inside a word, a path, a link or code", () => {
    expect(slashToken("a/b", 3)).toBeNull();
    expect(slashToken("see src/foo", 11)).toBeNull();
    expect(slashToken("open https://x.dev/a", 20)).toBeNull();
    expect(slashToken("run `ls /us", 11)).toBeNull();
  });

  it("is null where the agent would not expand an inline skill", () => {
    // A message that opens on a command, or on a shell `!`, or already holds an inline skill, expands no other.
    expect(slashToken("/compact keep /do", 17)).toBeNull();
    expect(slashToken("!ls /do", 7)).toBeNull();
    expect(slashToken("use /skill:audit then /do", 25)).toBeNull();
  });

  it("is null once the word ends or when the text is no command", () => {
    expect(slashToken("/compact ", 9)).toBeNull();
    expect(slashToken("hi /x ", 6)).toBeNull();
    expect(slashToken("", 0)).toBeNull();
  });
});

describe("mentionToken", () => {
  it("is the path typed after an @ that starts a word", () => {
    expect(mentionToken("@", 1)).toEqual({ start: 0, query: "" });
    expect(mentionToken("read @src/ma", 12)).toEqual({ start: 5, query: "src/ma" });
  });

  it("is the folder typed so far, up to its slash, and the caret's word alone", () => {
    expect(mentionToken("open @src/", 10)).toEqual({ start: 5, query: "src/" });
    expect(mentionToken("a @docker/Dock and more", 14)).toEqual({ start: 2, query: "docker/Dock" });
  });

  it("is null inside a mail address or after a space", () => {
    expect(mentionToken("a@b", 3)).toBeNull();
    expect(mentionToken("@src ", 5)).toBeNull();
  });
});

describe("slashToken after chips", () => {
  /** `chip`'s label, tracked, then `rest`. */
  const withChip = (chip: Chip, before: string, rest: string) => {
    const label = chipLabel(chip);
    const text = before + label + rest;
    const ref: RefRange = { chip, end: before.length + label.length, start: before.length };
    return { refs: [ref], text };
  };

  it("offers no skill once the message opens on a command, or after a first skill", () => {
    const command = withChip({ kind: "command", name: "compact" }, "", " /");
    expect(slashToken(command.text, command.text.length, command.refs)).toBeNull();
    const skill = withChip(
      { command: "skill:audit", kind: "skill", name: "audit" },
      "Test ",
      " and /",
    );
    expect(slashToken(skill.text, skill.text.length, skill.refs)).toBeNull();
  });

  it("still offers one after a ticket", () => {
    const ticket = withChip({ kind: "task", task: { id: "C", slug: "c", title: "T" } }, "", " /");
    expect(slashToken(ticket.text, ticket.text.length, ticket.refs)).toEqual({
      inline: true,
      query: "",
      start: ticket.text.length - 1,
    });
  });
});

import type { Question } from "@overlord/api/client/types.gen";
import type { QuickChoice } from "../home/needs";

/** The longest note the owner may send with an answer (`MAX_NOTE` in `crates/overlord/src/lenses/rules.rs`). */
export const NOTE_MAX = 4000;

/** A choice offered as one-tap buttons only while it has this many options at most; more is read in its reader. */
const TAP_OPTIONS_MAX = 3;

/** A question's one-tap answers: a go's Go and Not now, a choice of up to three options; null for any other template. */
export function questionTaps(question: Question): readonly QuickChoice[] | null {
  switch (question.template) {
    case "go":
      return [
        { data: { action: "go" }, emphasis: "danger", label: "Go", lines: "Go" },
        { data: { action: "hold" }, label: "Not now", lines: "Not now" },
      ];
    case "choice":
      return question.options.length > TAP_OPTIONS_MAX
        ? null
        : question.options.map((option) => ({
            data: { choice: option.id },
            label: option.label,
            lines: option.label,
            ...(option.id === question.recommended ? { emphasis: "default" as const } : {}),
          }));
    default:
      return null;
  }
}

const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** What kind of answer a question takes, as its row says it: "Go · Not now", "Choice · 3 options", "Value"… */
export function questionKindLine(question: Question): string {
  switch (question.template) {
    case "go":
      return "Go · Not now";
    case "choice":
      return `Choice · ${count(question.options.length, "option", "options")}`;
    case "multi":
      return `Multi · ${count(question.decisions.length, "decision", "decisions")}`;
    case "value":
      return "Value";
    case "draft":
      return "Draft · Send · Hold";
    case "done":
      return "Done";
  }
}

/** Why `value` does not fit a value question's `input`; null when it does (the server's `QuestionInput::problem`). */
export function valueProblem(
  input: Extract<Question, { template: "value" }>["input"],
  value: string,
): string | null {
  const said = value.trim();
  if (said === "") {
    return "Enter a value.";
  }
  if (input === "number") {
    return Number.isFinite(Number(said)) ? null : "Enter a number.";
  }
  if (input === "date") {
    const match = /^(\d{4})-(\d{2})-(\d{2})$/u.exec(said);
    const date = match === null ? null : new Date(`${said}T00:00:00Z`);
    return date !== null && !Number.isNaN(date.getTime()) && date.toISOString().startsWith(said)
      ? null
      : "Enter a date as YYYY-MM-DD.";
  }
  return null;
}

const text = (data: Readonly<Record<string, unknown>>, key: string): string | null => {
  const value = data[key];
  return typeof value === "string" ? value : null;
};

/**
 * What the owner sent, in words, one line each, from the answer's `data`: "Go", "Chose: Ship", "Budget: 12", "Sent, as
 * edited"; the note last. Empty for data the template does not read.
 */
export function answerSaid(
  question: Question,
  data: Readonly<Record<string, unknown>>,
): readonly string[] {
  const label = (options: readonly { id: string; label: string }[], id: string | null) =>
    options.find((option) => option.id === id)?.label ?? id ?? "";
  const lines: string[] = [];
  switch (question.template) {
    case "go":
      lines.push(text(data, "action") === "go" ? "Go" : "Not now");
      break;
    case "choice":
      lines.push(`Chose: ${label(question.options, text(data, "choice"))}`);
      break;
    case "multi":
      for (const decision of question.decisions) {
        lines.push(`${decision.title} → ${label(decision.options, text(data, decision.id))}`);
      }
      break;
    case "value":
      lines.push(`${question.label}: ${text(data, "value") ?? ""}`);
      break;
    case "draft":
      lines.push(
        text(data, "action") === "send"
          ? text(data, "text") === question.text
            ? "Sent as drafted"
            : "Sent, edited"
          : "Held: not sent",
      );
      break;
    case "done":
      lines.push("Done");
      break;
  }
  const note = text(data, "note")?.trim() ?? "";
  return note === "" ? lines : [...lines, `Note: ${note}`];
}

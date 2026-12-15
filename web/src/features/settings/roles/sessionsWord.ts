import { NO_VOCAB } from "@overlord/api/vocab";
import { word } from "@overlord/core/vocab";

/** "1 session", "3 sessions": the count of live sessions a role or a shared part reaches, in the vocabulary's own term. */
export function sessionsWord(count: number): string {
  return `${count} ${word(NO_VOCAB, "session", { count })}`;
}

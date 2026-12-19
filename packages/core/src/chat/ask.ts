/**
 * The one rule for a retired `ask` tool form an older transcript holds (sessions now ask with `question`), shared by both
 * transcript mappings (which draw only what it accepts): the web's own copy of `form_problem` in
 * `crates/overlord/src/api/transcript.rs`. `lead-rules.test.ts` holds the copies equal on the rows they all share,
 * `crates/overlord-core/tests/fixtures/lead-rules.json`.
 */

export const ASK = "ask";
/** The longest form, in UTF-16 code units (`MAX_FORM`). */
const MAX = 65_536;
/** A control the user answers by name: what makes a form answerable. */
const NAMED = /<(?:input|select|textarea|card)\b[^>]*\bname\s*=/iu;

/** Why `html` is not shown as an ask, or null when it is. */
export function formProblem(html: string): string | null {
  const h = html.trim();
  if (h === "") {
    return "the form is empty";
  }
  if (h.length > MAX) {
    return `the form is over ${MAX} characters`;
  }
  if (!h.toLowerCase().includes("<form")) {
    return "the html holds no <form>";
  }
  if (!NAMED.test(h)) {
    return "the form has no named control";
  }
  return null;
}

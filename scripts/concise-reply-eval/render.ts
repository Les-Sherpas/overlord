/** The main session's prompt as the eval sends it: the three templates a main session reads, rendered with the default words. */
import { access, readFile } from "node:fs/promises";
import { join } from "node:path";

/** The templates, in the order the main session reads them: `<name>.toml` (a ruled prompt), else `<name>.md`. */
export const MAIN_SESSION_TEMPLATES: readonly string[] = [
  "common",
  "lead-system",
  "lead-personality",
];

/** A ruled prompt's TOML (`crates/overlord/src/swarm/prompt_doc.rs`): an optional header and footer around its rules. */
interface PromptToml {
  header?: { text: string };
  rule?: { id: string; when?: string; text: string; example?: { kind: string; text: string }[] }[];
  footer?: { text: string };
}

const LEADING_BLANK_LINES = /^(?:[ \t]*\n)+/u;
const TRAILING_BLANK_LINES = /(?:\n[ \t]*)+$/u;

/** `text` without its blank lines at either end, as `prompt_doc.rs` reads every text. */
function trimBlankLines(text: string): string {
  return text.replace(LEADING_BLANK_LINES, "").replace(TRAILING_BLANK_LINES, "");
}

/** A ruled prompt's TOML as the template `PromptDoc::template` makes of it for a user whose name is set: rules in
 * `<rule id>` tags with their examples last, a `when = "user_unnamed"` rule left out, blocks one blank line apart. */
export function ruledTemplate(toml: string): string {
  const doc = Bun.TOML.parse(toml) as PromptToml;
  const blocks: string[] = [];
  if (doc.header) {
    blocks.push(trimBlankLines(doc.header.text));
  }
  for (const rule of (doc.rule ?? []).filter((r) => r.when !== "user_unnamed")) {
    const examples = (rule.example ?? []).map((e) =>
      e.text.includes("\n")
        ? `<example kind="${e.kind}">\n${trimBlankLines(e.text)}\n</example>\n`
        : `<example kind="${e.kind}">${trimBlankLines(e.text)}</example>\n`,
    );
    blocks.push(
      `<rule id="${rule.id}">\n${trimBlankLines(rule.text)}\n${examples.join("")}</rule>`,
    );
  }
  if (doc.footer) {
    blocks.push(trimBlankLines(doc.footer.text));
  }
  return `${blocks.join("\n\n")}\n`;
}

/** The values `brief.rs` gives a workspace that renames nothing, for a user whose name is set. */
export const DEFAULT_WORDS: Readonly<Record<string, string>> = {
  USER: "Alex",
  MAIN: "FizzyMeitner",
  W: "FizzyMeitner",
  WORKSPACE: "Silver Grove",
  KEY: "/perso/overlord",
  a_session: "a session",
  a_ticket: "A ticket",
  t_main_session: "main session",
  t_orchestrator: "merge orchestrator",
  t_reviewer: "reviewer",
  t_session: "session",
  t_session_many: "sessions",
  t_ticket: "ticket",
  t_ticket_many: "tickets",
  t_workspace: "workspace",
};

const NOT_NAMED_BLOCK = /\{% if not user_named %\}[\s\S]*?\{% endif %\}\n?/gu;
const PLACEHOLDER = /\{\{ ([A-Za-z_]+) \}\}/gu;

/** `template` with `{{ NAME }}` replaced by `words`; the user-name question is dropped, as the user's name is set. Throws on any other tag or an unknown name. */
export function renderTemplate(
  template: string,
  words: Readonly<Record<string, string>> = DEFAULT_WORDS,
): string {
  const rendered = template.replace(NOT_NAMED_BLOCK, "").replace(PLACEHOLDER, (_, name: string) => {
    const value = words[name];
    if (value === undefined) {
      throw new Error(`renderTemplate: unknown placeholder {{ ${name} }}`);
    }
    return value;
  });
  const tag = /\{%.*?%\}/u.exec(rendered);
  if (tag !== null) {
    throw new Error(`renderTemplate: unsupported tag ${tag[0]}`);
  }
  return rendered;
}

/** The template `name` in `dir`, a ruled TOML prompt turned into its template, else the plain `.md`. */
async function templateOf(dir: string, name: string): Promise<string> {
  const toml = join(dir, `${name}.toml`);
  const ruled = await access(toml).then(
    () => true,
    () => false,
  );
  return ruled
    ? ruledTemplate(await readFile(toml, "utf8"))
    : readFile(join(dir, `${name}.md`), "utf8");
}

/** The main session's rendered prompt from the template directory `dir`. */
export async function mainSessionPrompt(dir: string): Promise<string> {
  const parts = await Promise.all(MAIN_SESSION_TEMPLATES.map((name) => templateOf(dir, name)));
  return parts.map((p) => renderTemplate(p).trim()).join("\n\n");
}

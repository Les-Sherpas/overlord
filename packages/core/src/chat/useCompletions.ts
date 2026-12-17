import { useDashboardItems } from "../dashboard/useDashboardItems";
import { chatText } from "./chat.i18n";
import type { EditorState } from "./editor";
import { type FileNotice, useFileMention } from "./FileMention";
import { useSlashMenu } from "./SlashMenu";
import { itemToken, mentionToken, type SlashToken, slashToken, taskToken } from "./slash";
import { itemSuggestions, type Suggestion } from "./suggestion";
import { useTaskMention } from "./TaskMention";
import { useTicketWord } from "./useTicketWord";

/** A word being typed that completions answer: where it starts and what is typed of it after its sign. */
type Token = { readonly start: number; readonly query: string };

type Completions = {
  readonly items: readonly Suggestion[];
  /** What stands in for an `@` list with no rows: that nothing matches, or why the files could not be read. */
  readonly notice: FileNotice | null;
  /** What the list is of, for screen readers. */
  readonly label: string;
  /** The `/` word at the caret: the message's first word, or a later one where the agent expands a skill; null when none. */
  readonly slash: SlashToken | null;
  /** The `@` file word at the caret, when no command is typed. */
  readonly mention: Token | null;
  /** The `$` ticket word at the caret, when neither a command nor a file is typed. */
  readonly ticket: Token | null;
  /** The `%` dashboard word at the caret, when none of the others is typed. */
  readonly item: Token | null;
  /** Where the word that opened the completions starts: their left edge sits under it. */
  readonly trigger: number;
};

/**
 * What completes the word at the caret: the agent's commands after a leading `/`, its skills after a later `/`, the session's
 * files after `@`, the workspace's tickets after `$`, the dashboard's items after `%`. None while Esc has closed them
 * for this text; `live` false while the session cannot take messages, which leaves its commands and files unread.
 */
export function useCompletions(
  session: string,
  project: string,
  { caret, dismissed, refs, text }: EditorState,
  { live, main }: { readonly live: boolean; readonly main: string | null },
): Completions {
  const open = dismissed !== text;
  const slash = slashToken(text, caret, refs);
  const mention = slash === null ? mentionToken(text, caret) : null;
  const ticket = slash === null && mention === null ? taskToken(text, caret) : null;
  const item =
    slash === null && mention === null && ticket === null ? itemToken(text, caret) : null;
  const dashboard = useDashboardItems(project, main);
  const commands = useSlashMenu(session, project, open ? slash : null, live);
  const { items: files, notice } = useFileMention(
    session,
    project,
    open ? (mention?.query ?? null) : null,
    live,
  );
  const tasks = useTaskMention(project, open ? (ticket?.query ?? null) : null);
  const tickets = useTicketWord(project, { many: true, sentence: true });
  const trigger = slash?.start ?? mention?.start ?? ticket?.start ?? item?.start ?? 0;
  if (mention !== null) {
    return {
      item,
      items: files,
      label: chatText("files"),
      mention,
      notice,
      slash,
      ticket,
      trigger,
    };
  }
  if (ticket !== null) {
    return {
      item,
      items: tasks,
      label: tickets,
      mention,
      notice: null,
      slash,
      ticket,
      trigger,
    };
  }
  if (item !== null) {
    return {
      item,
      items: open ? itemSuggestions(dashboard, item.query) : [],
      label: chatText("dashboard"),
      mention,
      notice: null,
      slash,
      ticket,
      trigger,
    };
  }
  return {
    item,
    items: commands,
    label: chatText("commands"),
    mention,
    notice: null,
    slash,
    ticket,
    trigger,
  };
}

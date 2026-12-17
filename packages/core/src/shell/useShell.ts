import type { Snapshot } from "@overlord/api/client/types.gen";
import { processesQuery } from "@overlord/api/processes/query";
import { sessionsQuery, workspacesQuery } from "@overlord/api/shell/query";
import { shown, snapshotQuery } from "@overlord/api/snapshot";
import { todosOn as todosShown, todosSummaryQuery } from "@overlord/api/todos";
import type { Vocab } from "@overlord/api/vocab";
import { useQuery } from "@tanstack/react-query";
import { openNotesCount } from "../notes/lists";
import { runningRoles } from "../roles/rows";
import { runningTickets } from "../sessions/rows";
import { sessionAttention } from "../sessions/status";
import { word } from "../vocab";
import { type MainState, mainState } from "./mainState";

/**
 * What the shell reads from the snapshot: the main session, its asks waiting on the user and whether its process is bound,
 * how many sessions are stopped or stalled, how many tickets and roles run now, the words.
 */
export type ShellView = {
  readonly attention: number;
  readonly main: string | null;
  readonly mainAsks: number;
  readonly mainBound: boolean | undefined;
  /** The open notes and documents (`openNotesCount`); null while pins are off. */
  readonly notes: number | null;
  /** The roles and jobs at work now (`runningRoles`); null while the Roles & jobs section is hidden. */
  readonly rolesRunning: number | null;
  /** The tickets running now (`runningTickets`). */
  readonly running: number;
  readonly todosOn: boolean;
  readonly vocab: Vocab;
};

function shellView(snapshot: Snapshot): ShellView {
  const panel = snapshot;
  return {
    attention: sessionAttention(panel).length,
    main: panel.table.workspace.main ?? null,
    // The main session's asks, as the Sessions panel counts them: the ones its home block says wait on the user.
    mainAsks: panel.asks.filter((a) => a.session === panel.table.workspace.main).length,
    mainBound: panel.status?.main_bound,
    notes: openNotesCount(snapshot),
    rolesRunning: shown(snapshot, "roles") ? runningRoles(panel) : null,
    running: runningTickets(panel),
    todosOn: todosShown(snapshot),
    vocab: panel.vocab,
  };
}

/** "2 sessions need attention": what the Tasks item's danger count says aloud and in its tooltip. */
function attentionLabel(count: number, vocab: Vocab): string {
  return `${count} ${word(vocab, "session", { count })} ${count === 1 ? "needs" : "need"} attention`;
}

/** What the Roles & jobs count counts, in the workspace's words, said in its tooltip. */
function rolesRunningLabel(vocab: Vocab): string {
  return `scheduled runs in progress (${word(vocab, "scout")} ${word(vocab, "scan", { many: true })}, jobs), the ${word(vocab, "orchestrator")} in a turn, ${word(vocab, "reviewer", { many: true })} reviewing`;
}

/** The non-zero counts' words, joined: "3 running · 1 session needs attention"; null when none is said. */
function joined(parts: readonly (string | null)[]): string | null {
  const said = parts.filter((p) => p !== null);
  return said.length === 0 ? null : said.join(" · ");
}

export type RailPage =
  | "/tasks"
  | "/messages"
  | "/notes"
  | "/actions"
  | "/processes"
  | "/browser"
  | "/roles"
  | "/schedules"
  | "/memory";

/**
 * A rail link: its page and word; its count (neutral) and its danger count (the sessions that need attention, 0 for
 * none), each drawn only above zero; what they say aloud (`words`, null when the bare count says it) and what the
 * tooltip says after the word (`tip`, null for the words). The icon is the view's, by `to`.
 */
export type RailLink = {
  readonly alarm: number;
  readonly count: number | null;
  readonly label: string;
  readonly tip: string | null;
  readonly to: RailPage;
  readonly words: string | null;
};

/**
 * The rail's links under the workspace, each with the count it shows: the tickets running now, with the sessions
 * stopped or stalled in the danger tone beside them; the Messages with the new todos waiting on the user; the Notes with
 * the open notes and documents of the main session and the workspace's jobs; the Actions waiting on the user, which carries no count; the processes on this Mac; the server browser, which carries no count; the
 * standing roles and jobs at work now; the schedules, which carry no count.
 *
 * The list never changes with the data: every page is always an item, so a count arriving never pushes the ones below
 * it down. A count that cannot be read is simply absent (`count: null`), and a page whose feature is off — the todos
 * with Vigie off, the processing queue switched off — keeps its item, whose page says how to turn it on.
 * `known`: overlordd records the workspace, so its counts can be read.
 */
function useRailLinks(
  project: string,
  known: boolean,
  view: ShellView | undefined,
): readonly RailLink[] {
  // No todo read, no Inbox count, until the snapshot says Vigie is on.
  const todosOn = view?.todosOn === true;
  const todos = useQuery({
    ...todosSummaryQuery(project),
    enabled: known && todosOn,
    select: (page) => page.summary.unseen_needs,
  });
  const processes = useQuery({
    ...processesQuery(project),
    enabled: known,
    select: (queue) => (queue.enabled ? queue.entries.length : null),
  });
  const attention = view?.attention ?? 0;
  const running = view?.running ?? 0;
  const rolesRunning = view?.rolesRunning ?? null;
  const vocab = view?.vocab ?? {};
  const rolesWords = rolesRunning === null || rolesRunning === 0 ? null : `${rolesRunning} running`;
  return [
    {
      alarm: attention,
      count: running,
      label: word(vocab, "ticket", { many: true, sentence: true }),
      tip: null,
      to: "/tasks",
      words: joined([
        running === 0 ? null : `${running} running`,
        attention === 0 ? null : attentionLabel(attention, vocab),
      ]),
    },
    {
      alarm: 0,
      count: todos.data ?? null,
      label: "Messages",
      tip: null,
      to: "/messages",
      words: null,
    },
    {
      alarm: 0,
      count: view?.notes ?? null,
      label: "Notes",
      tip: null,
      to: "/notes",
      words: null,
    },
    {
      alarm: 0,
      count: null,
      label: "Actions",
      tip: null,
      to: "/actions",
      words: null,
    },
    {
      alarm: 0,
      count: processes.data ?? null,
      label: "Processes",
      tip: null,
      to: "/processes",
      words: null,
    },
    {
      alarm: 0,
      count: null,
      label: "Browser",
      tip: null,
      to: "/browser",
      words: null,
    },
    {
      alarm: 0,
      count: rolesRunning,
      label: word(vocab, "special-roles", { many: true, sentence: true }),
      tip: rolesWords === null ? null : `${rolesWords}: ${rolesRunningLabel(vocab)}`,
      to: "/roles",
      words: rolesWords,
    },
    {
      alarm: 0,
      count: null,
      label: "Schedules",
      tip: null,
      to: "/schedules",
      words: null,
    },
    {
      alarm: 0,
      count: null,
      label: "Memory",
      tip: null,
      to: "/memory",
      words: null,
    },
  ];
}

/**
 * The shell's data: the workspaces overlordd records and which one `project` is, the snapshot's shell view, the
 * main session's state, and the rail's links with their counts. No poll: the change stream re-reads what overlordd says
 * changed.
 */
export function useShell(project: string) {
  const workspaces = useQuery(workspacesQuery);
  const workspace = workspaces.data?.find((r) => r.key === project);
  const known = workspace !== undefined;
  const snapshot = useQuery({ ...snapshotQuery(project), enabled: known, select: shellView });
  const sessions = useQuery({ ...sessionsQuery(project), enabled: known });
  const view = snapshot.data;
  const vocab = view?.vocab ?? {};
  const main: MainState = mainState(sessions.data, vocab, view?.mainAsks ?? 0);
  return {
    links: useRailLinks(project, known, view),
    main,
    mainWord: word(vocab, "main-session", { sentence: true }),
    sessionsRead: sessions.data !== undefined,
    view,
    vocab,
    workspace,
    workspaces,
  };
}

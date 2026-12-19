/**
 * What Settings → Plugins says when a plugin's GitHub read failed (README section 7): each typed `SuggestionProblem`
 * of a setting's suggestions as a title naming whose token failed, the cause in plain words, and the fix: the `gh`
 * command to run, or the page to open. overlordd may report the same failure once per source and per field; Settings
 * shows it once.
 */
import type { PluginGithubToken, SuggestionProblem } from "@overlord/api/client/types.gen";

/** The scope a GitHub project (V2) read needs, the one a classic token most often lacks. */
const PROJECT_SCOPE = "read:project";

/** GitHub's page that creates a classic token with the scopes a board read needs, named for the plugin. */
export const NEW_TOKEN_URL =
  "https://github.com/settings/tokens/new?scopes=repo,read:org,read:project&description=Overlord%20Chantiers";

/** The DOM id of plugin `id`'s settings in Settings → Plugins: what `openSettings` scrolls to. */
export function pluginSettingsAnchor(id: string): string {
  return `plugin-settings-${id}`;
}

/** The DOM id of plugin `id`'s GitHub token row. */
export function githubTokenAnchor(id: string): string {
  return `plugin-github-token-${id}`;
}

export type GithubProblemView = {
  /** One per distinct failure: what deduplicates them. */
  readonly key: string;
  readonly title: string;
  readonly cause: string;
  /** The command that fixes it in a terminal, when one does. */
  readonly command: string | null;
  /** The page that fixes it, and what to do there. */
  readonly link: { readonly href: string; readonly steps: string } | null;
  /** Whether giving the plugin a token of its own can fix it: not when GitHub could not be reached at all. */
  readonly tokenHelps: boolean;
  /** GitHub's or overlordd's words, each once: the details. */
  readonly message: string;
};

/** Whose token a problem names, as the title says it. */
function whoOf(token: PluginGithubToken): string {
  switch (token.kind) {
    case "app":
      return `Overlord's GitHub App ${token.name}`;
    case "account":
      return token.name == null ? "the active gh account" : token.name;
    case "plugin":
      return "this plugin's own token";
  }
}

/** `HH:MM` of epoch seconds `ts`, in the browser's time zone. */
function localTime(ts: number): string {
  const at = new Date(ts * 1000);
  return `${String(at.getHours()).padStart(2, "0")}:${String(at.getMinutes()).padStart(2, "0")}`;
}

function causeOf(problem: SuggestionProblem, timeOf: (ts: number) => string): string {
  const github = problem.github;
  switch (github?.kind) {
    case "missing_scope": {
      const scope = github.needed[0];
      return scope === undefined
        ? "its GitHub token lacks a scope this read needs"
        : `its GitHub token lacks the ${scope} scope`;
    }
    case "bad_credentials":
      return "GitHub refused its token (revoked or expired)";
    case "no_token":
      return "no GitHub token is signed in";
    case "rate_limit":
      return github.reset_ts == null
        ? "GitHub's quota is spent for now"
        : `GitHub's quota is spent until ${timeOf(github.reset_ts)}`;
    case "app_permissions":
      return `Overlord's GitHub App lacks Issues/Projects read on ${github.owner}`;
    case undefined:
      break;
  }
  switch (problem.code) {
    case "unavailable":
      return "GitHub could not be reached";
    case "rate_limited":
      return "GitHub's quota is spent for now";
    default:
      return "GitHub refused the request";
  }
}

/** The `gh` command that grants a gh account the scope it lacks; none for another token or another failure. */
function commandOf(problem: SuggestionProblem): string | null {
  if (problem.github?.kind !== "missing_scope" || problem.token.kind !== "account") {
    return null;
  }
  const refresh = `gh auth refresh -h github.com -s ${problem.github.needed[0] ?? PROJECT_SCOPE}`;
  return problem.token.name == null
    ? refresh
    : `gh auth switch -u ${problem.token.name} && ${refresh}`;
}

/**
 * Each distinct problem of `problems`, in their order, as Settings shows it. Two problems are the same when their
 * token, code and GitHub failure are; their messages are kept once each. `timeOf` formats a reset time (default: local `HH:MM`).
 */
export function githubProblems(
  problems: readonly SuggestionProblem[],
  timeOf: (ts: number) => string = localTime,
): GithubProblemView[] {
  const seen = new Map<string, { view: GithubProblemView; messages: string[] }>();
  for (const problem of problems) {
    const key = JSON.stringify([problem.token, problem.code, problem.github]);
    const known = seen.get(key);
    if (known !== undefined) {
      if (!known.messages.includes(problem.message)) {
        known.messages.push(problem.message);
      }
      continue;
    }
    const github = problem.github;
    seen.set(key, {
      messages: [problem.message],
      view: {
        cause: causeOf(problem, timeOf),
        command: commandOf(problem),
        key,
        link:
          github?.kind === "app_permissions"
            ? {
                href: `https://github.com/organizations/${encodeURIComponent(github.owner)}/settings/installations`,
                steps: "grant Issues: Read-only and Projects: Read-only in the App's permissions",
              }
            : null,
        message: problem.message,
        title: `Can't list projects for ${whoOf(problem.token)}`,
        tokenHelps: github !== null || problem.code !== "unavailable",
      },
    });
  }
  return [...seen.values()].map(({ view, messages }) => ({
    ...view,
    message: messages.join("\n"),
  }));
}

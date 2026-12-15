/**
 * The trust boundary every `.github/workflows/*.yml` keeps, so a public repository can take fork pull requests.
 * GitHub withholds the repository's secrets from a fork pull request's own runs by itself, so the workflows hold the
 * rest:
 *
 * - No job a pull request can run references a secret (`secrets.*`) or a GitHub App token (the minter,
 *   `gh-app-token.ts`, `ci-token.sh`, `.ci-tokens/`). The repository's settings keep secrets off `pull_request`;
 *   this keeps the workflows from asking for one. A job is out of a pull request's reach when its `if` names
 *   `github.event_name`, so a run that gates on the event can hold secrets.
 * - Every third-party `uses:` is pinned to a full commit SHA (40 hex digits), and every `container:` or service
 *   image is digest-pinned (`@sha256:`), so a moved tag cannot swap the code or image a pull request runs.
 * - A step that mints a GitHub App token (its `run` invokes `gh-app-token.ts`) runs the checked copy: it verifies a
 *   sha256 (`sha256sum -c` or `shasum -a 256 -c`) and runs the script under `env -i`, so nothing else in the step's
 *   environment rides along. A step that only spends a minted token (`ci-token.sh`, `.ci-tokens/`) needs no such
 *   shape; a pull request must reach neither.
 * - The release workflow (`release.yml`) restores no cache: its bytes ship to Macs and servers, so nothing a pull
 *   request's runs wrote may reach a release build.
 * - A job that references a secret, or passes secrets to a reusable workflow (`secrets:`), runs in the `release`
 *   environment, the only place the secrets live. That environment deploys from `main` and `v*` tags only, and only
 *   once Loup approves the job. A repository secret would reach the workflow of any branch, which any member with
 *   write access can push.
 * - No job puts a secret in its own `env`: every step would get it, the ones running third-party code (apt-get, a
 *   build) included. A secret goes in the `env` of the one step that spends it.
 * - The release workflow signs nothing ad hoc (`--sign -`), and the job that builds Overlord.app (`build-app.sh`)
 *   signs it with the Developer ID (`developer-id-sign.sh`), then runs, each alone on its own script line and in this
 *   order, `packaging/release/notarize.sh <app>`, `xcrun stapler validate <app>` and `spctl --assess ...`. Steps that
 *   hold those lines have no `if`, `shell` override or `continue-on-error`, no `if`/`case`/`while` line, no
 *   `set +e`, no `|| true`, no `&&`/`||`/continuation around them and no mention of `MACOS_NOTARY_*`. This is a
 *   textual check: it refuses the skip forms it knows (a branch, a wrapper script, a swallowed failure), it does not
 *   prove no other path exists. notarize.sh itself exits 1 on an empty notary secret or a non-Accepted answer, and
 *   the workflow's bash runs with `-eo pipefail`, so a missing line is what would skip it, and a missing line is
 *   refused.
 * - The release workflow attests the build provenance (`actions/attest-build-provenance`) in every job that attaches
 *   files to the release (`gh release upload`, `gh-release-asset.ts`).
 *
 * `trustViolations` names each break with its file, job or step, rule and fix; gha-trust.test.ts runs it over made-up
 * workflows and over the repository's own in the gate.
 */

const TOKEN_MARKERS = ["gh-app-token.ts", "ci-token.sh", ".ci-tokens"];
const MINT_MARKER = "gh-app-token.ts";
const SHA_PINNED_USES = /@[0-9a-f]{40}(?:\s|$|["']|#)/u;

function field(value: unknown, name: string | number): unknown {
  return typeof value === "object" && value !== null ? Reflect.get(value, name) : undefined;
}

function strings(value: unknown): string[] {
  if (typeof value === "string") {
    return [value];
  }
  return Array.isArray(value) ? value.filter((item) => typeof item === "string") : [];
}

/** A job's steps, in list form (GitHub Actions has no step map). */
function stepsOf(job: unknown): unknown[] {
  const steps = field(job, "steps");
  return Array.isArray(steps) ? steps : [];
}

/** Whether a pull request can run the job: the workflow takes pull requests and the job's `if` does not name the event. */
function reachableFromPullRequest(workflow: unknown, job: unknown): boolean {
  // The `on` key, which YAML may also have parsed as the boolean `true` — an object key is always its string.
  const triggers = field(workflow, "on") ?? field(workflow, "true");
  if (field(triggers, "pull_request") === undefined) {
    return false;
  }
  const condition = field(job, "if");
  return typeof condition !== "string" || !condition.includes("github.event_name");
}

const SECRET_TEXT = /secrets\.\w/u;
const SHA_CHECK = /sha256sum -c|shasum -a 256 -c/u;
const CACHE_USES = /^actions\/cache(?:\/restore)?@|^hirose-takuya\/cache@|rust-cache@/u;
const RELEASE_WORKFLOW_FILE = /^release\.ya?ml$/u;
const RELEASE_ENVIRONMENT = "release";
const AD_HOC_SIGN = /--sign\s+-(?:\s|$)/mu;
const APP_BUILD = "build-app.sh";
const APP_SIGN = "developer-id-sign.sh";
const APP_NOTARIZE = "notarize.sh";
const NOTARIZE_BARE = /^packaging\/release\/notarize\.sh\s+\S+$/u;
const NOTARY_LINES = [
  {
    name: "notarize.sh",
    mention: "notarize.sh",
    bare: NOTARIZE_BARE,
  },
  {
    name: "stapler validate",
    mention: "stapler validate",
    bare: /^xcrun stapler validate\s+\S+$/u,
  },
  {
    name: "spctl --assess",
    mention: "spctl --assess",
    bare: /^spctl --assess(?:\s+[^\s;&|<>]+)*(?:\s+2>&1\s*\|\s*tee\s+\S+)?$/u,
  },
];
const NOTARY_SECRET_READ = /MACOS_NOTARY_/u;
const SWALLOWED_FAILURE = /\|\|\s*(?:true|:)(?:\s*#.*)?(?:\s*[;&].*)?\s*$/u;
const SHELL_BRANCH = /^(?:if|elif|case|while|until|then)\b/u;
const LOOP_HEADER = /^for \w+ in [\w. -]+; do$/u;
const CONTINUED = /(?:\\|&&|\|\|)\s*$/u;
const ERREXIT_OFF = /\bset\s+\+e\b/u;
const RELEASE_ATTACH = /gh release upload|gh-release-asset\.ts/u;
const ATTEST_USES = /^actions\/attest-build-provenance@/u;

/** The environment a job deploys to: `environment: <name>` or `environment: { name: <name> }`. */
function environmentOf(job: unknown): unknown {
  const environment = field(job, "environment");
  return typeof environment === "object" ? field(environment, "name") : environment;
}

/** Whether `job` references a secret or hands secrets to a reusable workflow (`secrets: inherit` names none). */
function usesSecrets(job: unknown): boolean {
  return SECRET_TEXT.test(JSON.stringify(job ?? {})) || field(job, "secrets") !== undefined;
}

/** What `job` holds that a fork pull request must not get: a secret, a token, or nothing. */
function heldOf(job: unknown): string | null {
  const text = JSON.stringify(job ?? {});
  if (SECRET_TEXT.test(text)) {
    return "a secret";
  }
  const runs = stepsOf(job).map((step) => String(field(step, "run") ?? ""));
  const marker = TOKEN_MARKERS.find((name) => runs.some((run) => run.includes(name)));
  return marker === undefined ? null : `a GitHub App token (${marker})`;
}

/** Where in the job's scripts (steps then lines, in order) a line is exactly `bare` after trimming, or -1. */
function notaryPosition(job: unknown, bare: RegExp): number {
  let position = 0;
  for (const step of stepsOf(job)) {
    for (const line of String(field(step, "run") ?? "").split("\n")) {
      if (bare.test(line.trim())) {
        return position;
      }
      position += 1;
    }
  }
  return -1;
}

/** Every break of the trust boundary in `workflows` (file name → parsed YAML), one line each. */
export function trustViolations(workflows: ReadonlyMap<string, unknown>): string[] {
  const violations: string[] = [];
  for (const [file, workflow] of workflows) {
    for (const [name, job] of Object.entries(field(workflow, "jobs") ?? {})) {
      const where = `${file}: job "${name}"`;
      if (reachableFromPullRequest(workflow, job)) {
        const held = heldOf(job);
        if (held !== null) {
          violations.push(
            `${where} can run on pull_request and holds ${held}: an approved fork pull request would get it. Keep the secrets and tokens in jobs whose \`if\` names \`github.event_name\`.`,
          );
        }
      }
      if (usesSecrets(job) && environmentOf(job) !== RELEASE_ENVIRONMENT) {
        violations.push(
          `${where} references a secret outside the \`${RELEASE_ENVIRONMENT}\` environment: a repository secret reaches any branch's workflow, which any member with write access can push. Run the job in \`environment: ${RELEASE_ENVIRONMENT}\` (main and v* tags only, after Loup approves), where the secrets live.`,
        );
      }
      if (SECRET_TEXT.test(JSON.stringify(field(job, "env") ?? {}))) {
        violations.push(
          `${where} puts a secret in the job's \`env\`: every step of the job gets it, third-party code included. Move it to the \`env\` of the one step that spends it.`,
        );
      }
      if (RELEASE_WORKFLOW_FILE.test(file)) {
        const caches = stepsOf(job)
          .map((step) => String(field(step, "uses") ?? ""))
          .filter((uses) => CACHE_USES.test(uses));
        if (caches.length > 0) {
          violations.push(
            `${where} restores a cache (${caches.join(", ")}): a release builds from nothing, so a cache a pull request wrote can never reach the bytes it ships. Delete the cache step.`,
          );
        }
        const runs = stepsOf(job).map((step) => String(field(step, "run") ?? ""));
        const adHoc = stepsOf(job).filter((step) =>
          AD_HOC_SIGN.test(String(field(step, "run") ?? "")),
        );
        for (const step of adHoc) {
          violations.push(
            `${where}, step "${String(field(step, "name") ?? "")}" signs ad hoc (\`--sign -\`): a release ships only what the Les Sherpas Developer ID signed. Sign with packaging/release/developer-id-sign.sh.`,
          );
        }
        if (runs.some((run) => run.includes(APP_BUILD))) {
          for (const needed of [APP_SIGN, APP_NOTARIZE]) {
            const present =
              needed === APP_NOTARIZE
                ? notaryPosition(job, NOTARIZE_BARE) >= 0
                : runs.some((run) => run.includes(needed));
            if (!present) {
              violations.push(
                `${where} builds Overlord.app but never runs ${needed}: a release app is Developer ID signed and notarised, or the release fails. Run packaging/release/${needed} on it.`,
              );
            }
          }
          const order: number[] = [];
          for (const [index, gate] of NOTARY_LINES.entries()) {
            const at = notaryPosition(job, gate.bare);
            order[index] = at;
            if (at < 0 && gate.name !== APP_NOTARIZE) {
              violations.push(
                `${where} builds Overlord.app but never runs \`${gate.name}\` on it as a bare command line: a release app's stapled ticket and Gatekeeper's verdict are checked, or the release fails. Run \`xcrun stapler validate <app>\` and \`spctl --assess --type execute <app>\` on the unpacked app.`,
              );
            }
          }
          if (
            order.every((at) => at >= 0) &&
            order.some((at, index) => index > 0 && at <= (order[index - 1] ?? -1))
          ) {
            violations.push(
              `${where} runs notarize.sh, stapler validate and spctl --assess out of order: notarise first, then validate the ticket, then ask Gatekeeper.`,
            );
          }
        }
        for (const step of stepsOf(job)) {
          const run = String(field(step, "run") ?? "");
          const stepWhere = `${where}, step "${String(field(step, "name") ?? "")}"`;
          if (NOTARY_SECRET_READ.test(run)) {
            violations.push(
              `${stepWhere} mentions MACOS_NOTARY_* in its script: only notarize.sh reads the notary key, and a script that tests it can ship an unnotarised app. Pass the secrets in the step's \`env\` and run notarize.sh unconditionally.`,
            );
          }
          const lines = run.split("\n").map((line) => line.trim());
          const gateLines = lines.filter(
            (line) =>
              !LOOP_HEADER.test(line) && NOTARY_LINES.some((gate) => line.includes(gate.mention)),
          );
          if (gateLines.length === 0) {
            continue;
          }
          const continues = field(step, "continue-on-error");
          if (
            field(step, "if") !== undefined ||
            field(step, "shell") !== undefined ||
            (continues !== undefined && continues !== false)
          ) {
            violations.push(
              `${stepWhere} runs notarize.sh, stapler validate or spctl --assess under an \`if\`, \`shell\` override or \`continue-on-error\`: a release that skips or ignores it ships an unnotarised app. Drop it; a failed notarisation fails the release.`,
            );
          }
          if (ERREXIT_OFF.test(run) || lines.some((line) => SHELL_BRANCH.test(line))) {
            violations.push(
              `${stepWhere} branches (\`if\`, \`case\`, \`while\`) or disables errexit (\`set +e\`) in a step that notarises or checks the app: any branch can skip them. Run them as straight-line commands.`,
            );
          }
          for (const [index, line] of lines.entries()) {
            if (!gateLines.includes(line)) {
              continue;
            }
            if (SWALLOWED_FAILURE.test(line)) {
              violations.push(
                `${stepWhere} swallows the failure of \`${line}\`: a release that ignores it ships an unnotarised app. Drop the \`|| true\`.`,
              );
            } else if (
              !NOTARY_LINES.some((gate) => gate.bare.test(line)) ||
              CONTINUED.test(lines[index - 1] ?? "")
            ) {
              violations.push(
                `${stepWhere} runs \`${line}\` as more than a bare command line (a wrapper, \`&&\`, \`||\`, \`;\`, a redirect or a continuation): only \`packaging/release/notarize.sh <app>\`, \`xcrun stapler validate <app>\` and \`spctl --assess ...\` count, each alone on its line.`,
              );
            }
          }
        }
        const attaches = runs.some((run) => RELEASE_ATTACH.test(run));
        const attests = stepsOf(job).some((step) =>
          ATTEST_USES.test(String(field(step, "uses") ?? "")),
        );
        if (attaches && !attests) {
          violations.push(
            `${where} attaches files to the release without attesting their build provenance: nobody could prove they came out of this workflow. Add an actions/attest-build-provenance step on them before the upload.`,
          );
        }
      }
      const steps = stepsOf(job);
      for (const [index, step] of steps.entries()) {
        const stepName = String(field(step, "name") ?? `#${index}`);
        const stepWhere = `${file}: job "${name}", step "${stepName}"`;
        const uses = String(field(step, "uses") ?? "");
        if (uses !== "" && !uses.startsWith("./") && !SHA_PINNED_USES.test(uses)) {
          violations.push(
            `${stepWhere} uses ${uses}, which is not pinned to a full commit SHA: a moved tag would swap the code a pull request runs. Pin it.`,
          );
        }
        const run = String(field(step, "run") ?? "");
        if (run.includes(MINT_MARKER)) {
          if (!run.includes("env -i")) {
            violations.push(
              `${stepWhere} mints or spends a GitHub App token outside \`env -i\`: the step's whole environment would ride along. Mint under \`env -i\`.`,
            );
          }
          if (!SHA_CHECK.test(run)) {
            violations.push(
              `${stepWhere} mints or spends a GitHub App token without checking the script it runs against its pinned sha256: it must run the checked copy, never a workspace file. Add the \`sha256sum -c\`.`,
            );
          }
        }
      }
      const container = field(job, "container");
      const images: unknown[] = [
        ...strings(typeof container === "object" ? [field(container, "image")] : []),
        ...Object.values(field(job, "services") ?? {}).map((service) => field(service, "image")),
      ];
      for (const image of images) {
        if (typeof image === "string" && !image.includes("@sha256:")) {
          violations.push(
            `${where} runs the image ${image}, which is not digest-pinned: a moved tag would swap the code a pull request runs. Pin its \`@sha256:\`.`,
          );
        }
      }
    }
  }
  return violations;
}

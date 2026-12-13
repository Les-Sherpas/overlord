/**
 * The trust boundary every `.woodpecker/*.yaml` keeps, so a public repository can take fork pull requests:
 *
 * - A step a pull request event can run holds no secret (`from_secret`) and touches no GitHub App token (the minter,
 *   ci-token.sh, `.ci-tokens/`). The repository's settings keep secrets off `pull_request`; this keeps the workflows
 *   from asking for one.
 * - A release workflow (one that runs on tag, release or deployment, or holds a secret or token anywhere) mounts no
 *   volume and no device. The repository is trusted with volumes for the gates' caches, so an approved pull request's
 *   own YAML can write any named volume or host path: no cache is safe for a release to read, it builds from nothing.
 * - A step a pull request can run mounts only named volumes, never a host path.
 *
 * `trustViolations` names each break with its file, step, rule and fix; woodpecker-trust.test.ts runs it over the
 * repository's pipelines in the gate.
 */

const EVENTS = [
  "push",
  "pull_request",
  "pull_request_closed",
  "pull_request_metadata",
  "tag",
  "release",
  "deployment",
  "cron",
  "manual",
] as const;
type Event = (typeof EVENTS)[number];

const RELEASE_EVENTS: readonly Event[] = ["tag", "release", "deployment"];
const TOKEN_MARKERS = ["/usr/local/bin/sesame", "ci-token.sh", ".ci-tokens"];
const NAMED_VOLUME = /^[A-Za-z0-9][A-Za-z0-9_.-]*:/u;

function field(value: unknown, name: string): unknown {
  return typeof value === "object" && value !== null ? Reflect.get(value, name) : undefined;
}

function strings(value: unknown): string[] {
  if (typeof value === "string") {
    return [value];
  }
  return Array.isArray(value) ? value.filter((item) => typeof item === "string") : [];
}

/** The events a `when` lets through: every event without one, or with a condition that names no event. */
function eventsOf(when: unknown): Set<Event> {
  let conditions: unknown[] = [];
  if (Array.isArray(when)) {
    conditions = when;
  } else if (when !== undefined) {
    conditions = [when];
  }
  if (
    conditions.length === 0 ||
    conditions.some((condition) => field(condition, "event") === undefined)
  ) {
    return new Set(EVENTS);
  }
  return new Set(
    conditions.flatMap((condition) =>
      EVENTS.filter((event) => strings(field(condition, "event")).includes(event)),
    ),
  );
}

type Container = { readonly name: string; readonly body: unknown };

/** Steps, services and clone steps, in list or map form. */
function containersOf(workflow: unknown): Container[] {
  return ["clone", "steps", "services"].flatMap((section) => {
    const value = field(workflow, section);
    if (Array.isArray(value)) {
      return value.map((body, index) => ({
        body,
        name: String(field(body, "name") ?? `#${index}`),
      }));
    }
    if (typeof value === "object" && value !== null) {
      return Object.entries(value).map(([name, body]) => ({ body, name }));
    }
    return [];
  });
}

function holdsSecretOrToken(body: unknown): string | null {
  const text = JSON.stringify(body ?? {});
  if (text.includes('"from_secret"') || field(body, "secrets") !== undefined) {
    return "a secret";
  }
  const commands = [
    ...strings(field(body, "commands")),
    ...strings(field(body, "entrypoint")),
  ].join("\n");
  const marker = TOKEN_MARKERS.find((name) => commands.includes(name));
  return marker === undefined ? null : `a GitHub App token (${marker})`;
}

/** Why `workflow` counts as a release: its events, or a step holding a secret or token; null when it does not. */
function releaseReasonOf(
  events: ReadonlySet<Event>,
  containers: readonly Container[],
): string | null {
  const releaseEvents = RELEASE_EVENTS.filter((event) => events.has(event));
  if (releaseEvents.length > 0) {
    return `it runs on ${releaseEvents.join(", ")}`;
  }
  for (const container of containers) {
    const held = holdsSecretOrToken(container.body);
    if (held !== null) {
      return `step "${container.name}" holds ${held}`;
    }
  }
  return null;
}

function mountViolations(
  where: string,
  mounts: readonly string[],
  releaseReason: string | null,
  pullRequestEvents: readonly Event[],
): string[] {
  if (releaseReason !== null) {
    return mounts.map(
      (mount) =>
        `${where} mounts ${mount} in a release workflow (${releaseReason}): a pull request's own YAML can write any volume, so a release builds from nothing. Drop the mount.`,
    );
  }
  if (pullRequestEvents.length === 0) {
    return [];
  }
  return mounts
    .filter((mount) => !NAMED_VOLUME.test(mount))
    .map(
      (mount) =>
        `${where} can run on ${pullRequestEvents.join(", ")} and mounts ${mount}, which is no named volume: a pull request step mounts only named volumes.`,
    );
}

/** Every break of the trust boundary in `pipelines` (file name → parsed YAML), one line each. */
export function trustViolations(pipelines: ReadonlyMap<string, unknown>): string[] {
  const violations: string[] = [];
  for (const [file, workflow] of pipelines) {
    const workflowEvents = eventsOf(field(workflow, "when"));
    const containers = containersOf(workflow);
    const releaseReason = releaseReasonOf(workflowEvents, containers);
    for (const { name, body } of containers) {
      const where = `${file}: step "${name}"`;
      const stepEvents = eventsOf(field(body, "when"));
      const pullRequestEvents = [...workflowEvents].filter(
        (event) => event.startsWith("pull_request") && stepEvents.has(event),
      );
      const held = holdsSecretOrToken(body);
      if (pullRequestEvents.length > 0 && held !== null) {
        violations.push(
          `${where} can run on ${pullRequestEvents.join(", ")} and holds ${held}: an approved fork pull request would get it. Limit the step to other events (\`when: - event: [tag, manual]\`).`,
        );
      }
      const mounts = [...strings(field(body, "volumes")), ...strings(field(body, "devices"))];
      violations.push(...mountViolations(where, mounts, releaseReason, pullRequestEvents));
    }
  }
  return violations;
}

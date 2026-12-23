import { afterEach, describe, expect, test as it } from "bun:test";
import { createHash } from "node:crypto";
import { copyFile, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";

const ROOT = join(import.meta.dir, "..");
let dir = "";

afterEach(async () => {
  if (dir !== "") {
    await rm(dir, { force: true, recursive: true });
    dir = "";
  }
});

type Step = {
  id?: string;
  run?: string;
  "working-directory"?: string;
  with?: Record<string, string | number>;
};

async function releaseWorkflow() {
  return Bun.YAML.parse(await readFile(join(ROOT, ".github/workflows/release.yml"), "utf8")) as {
    concurrency: { group: string; queue: string };
    jobs: Partial<Record<string, { if?: string; needs?: string | string[]; steps: Step[] }>>;
  };
}

async function runStep(job: string, id: string, env: Record<string, string>) {
  const workflow = await releaseWorkflow();
  const step = workflow.jobs[job]?.steps.find((candidate) => candidate.id === id);
  if (step?.run === undefined) {
    throw new Error(`Missing release workflow step ${job}/${id}`);
  }
  return Bun.spawnSync(["bash", "-euo", "pipefail", "-c", step.run], {
    cwd: join(dir, step["working-directory"] ?? ""),
    env: { PATH: process.env["PATH"] ?? "", ...env },
  });
}

it("cuts only the pending release merged by the triggering push", async () => {
  dir = await mkdtemp(join(tmpdir(), "release-merge-"));
  const bin = join(dir, "bin");
  const output = join(dir, "output");
  const pending = {
    base: { ref: "main" },
    labels: [{ name: "autorelease: pending" }],
    merged_at: "2026-01-01",
  };
  const pulls = [
    { ...pending, merge_commit_sha: "first", number: 7 },
    { ...pending, merge_commit_sha: "later", number: 9 },
    { ...pending, merge_commit_sha: "other", number: 10, labels: [] },
  ];
  await installShims(bin, {
    gh: `[[ "$*" == "api --paginate --slurp repos/example/overlord/commits/$GITHUB_SHA/pulls" ]] || exit 2
      printf '%s' "$PULLS"`,
  });
  const env = {
    CI_REPO: "example/overlord",
    GITHUB_OUTPUT: output,
    PATH: `${bin}:${process.env["PATH"] ?? ""}`,
    PULLS: JSON.stringify([pulls]),
  };
  for (const [sha, expected] of [
    ["first", "cut=true\nrelease_pr=7\n"],
    ["later", "cut=true\nrelease_pr=9\n"],
    ["other", "cut=false\n"],
  ] as const) {
    await writeFile(output, "");
    const result = await runStep("please", "pending", { ...env, GITHUB_SHA: sha });
    expect(result.stderr.toString()).toBe("");
    expect(result.exitCode).toBe(0);
    expect(await readFile(output, "utf8")).toBe(expected);
  }
  await writeFile(output, "");
  const ambiguous = await runStep("please", "pending", {
    ...env,
    GITHUB_SHA: "first",
    PULLS: JSON.stringify([pulls, [{ ...pending, merge_commit_sha: "first", number: 8 }]]),
  });
  expect(ambiguous.exitCode).toBe(1);
  expect(await readFile(output, "utf8")).toBe("");
});

describe("release candidate selection", () => {
  const exact = { pullRequest: { number: 7, sha: "first" }, sha: "first", tag: "v10.6.0" };
  const newer = { pullRequest: { number: 9, sha: "later" }, sha: "later", tag: "v10.7.0" };

  async function cut(
    candidates: readonly (typeof exact)[],
    { args = [], createError = "" }: { args?: readonly string[]; createError?: string } = {},
  ) {
    dir = await mkdtemp(join(tmpdir(), "release-cut-"));
    const library = join(dir, "node_modules/release-please");
    await mkdir(library, { recursive: true });
    const script = join(dir, "cut.cjs");
    await copyFile(join(ROOT, "scripts/ci/release-please/cut.cjs"), script);
    await writeFile(
      join(library, "index.js"),
      `class DuplicateReleaseError extends Error {}
      exports.Errors = { DuplicateReleaseError };
      exports.GitHub = { create: () => ({}) };
      exports.Manifest = { fromManifest: () => ({
        buildReleases: async () => JSON.parse(process.env.CANDIDATES).map((candidate) => ({
          ...candidate, tag: { toString: () => candidate.tag },
        })),
        createReleases: async function () {
          if (process.env.CREATE_ERROR === "duplicate") throw new DuplicateReleaseError("already released");
          if (process.env.CREATE_ERROR) throw new Error(process.env.CREATE_ERROR);
          for (const release of await this.buildReleases()) {
            console.log(JSON.stringify({
              pullRequest: release.pullRequest, sha: release.sha, tag: release.tag.toString(),
              prerelease: release.prerelease, makeLatest: release.makeLatest,
            }));
          }
        },
      }) };`,
    );
    return Bun.spawnSync(["node", script, exact.tag, ...args], {
      env: {
        CANDIDATES: JSON.stringify(candidates),
        CI_REPO: "example/overlord",
        CREATE_ERROR: createError,
        GITHUB_SHA: "first",
        PATH: process.env["PATH"] ?? "",
        RELEASE_PR: "7",
      },
    });
  }

  it("creates only the matching prerelease when a newer candidate exists", async () => {
    const result = await cut([newer, exact]);
    expect(result.stderr.toString()).toBe("");
    expect(result.exitCode).toBe(0);
    expect(JSON.parse(result.stdout.toString())).toEqual({
      ...exact,
      prerelease: true,
      makeLatest: false,
    });
  });

  it.each([
    ["a newer candidate only", [newer]],
    ["a different release SHA", [{ ...exact, sha: "later" }]],
    [
      "a different PR merge SHA",
      [{ ...exact, pullRequest: { ...exact.pullRequest, sha: "later" } }],
    ],
    ["a different PR number", [{ ...exact, pullRequest: { ...exact.pullRequest, number: 9 } }]],
    ["a different tag", [{ ...exact, tag: "v10.7.0" }]],
    ["two exact candidates", [exact, exact]],
  ] as const)("refuses %s without creating a release", async (_reason, candidates) => {
    const result = await cut(candidates);
    expect(result.exitCode).toBe(1);
    expect(result.stderr.toString()).toBe(`expected one release ${exact.tag} for PR #7 at first\n`);
    expect(result.stdout.toString()).toBe("");
  });

  it("returns status 3 when createReleases reports a duplicate", async () => {
    const result = await cut([exact], { createError: "duplicate" });
    expect(result.exitCode).toBe(3);
    expect(result.stderr.toString()).toBe("");
  });

  it("does not mistake another createReleases error for a duplicate", async () => {
    const result = await cut([exact], { createError: "already released" });
    expect(result.exitCode).toBe(1);
    expect(result.stderr.toString()).toBe("already released\n");
  });

  it("reports the exact candidate without creating it in a dry run", async () => {
    const result = await cut([exact], { args: ["--dry-run"] });
    expect(result.exitCode).toBe(0);
    expect(result.stdout.toString()).toBe(`would create ${exact.tag} from PR #7 at first\n`);
  });
});

it("exports only a prerelease whose tag resolves to the triggering commit", async () => {
  dir = await mkdtemp(join(tmpdir(), "release-witness-"));
  await mkdir(join(dir, "scripts/ci"), { recursive: true });
  for (const name of ["linux-release-please.sh", "ci-token.sh"]) {
    await copyFile(join(ROOT, "scripts/ci", name), join(dir, "scripts/ci", name));
  }
  await writeFile(join(dir, ".release-please-manifest.json"), '{".":"10.6.0"}');
  const bin = join(dir, "bin");
  const witness = join(dir, "created");
  const output = join(dir, "outputs");
  await installShims(bin, {
    node: `[[ "$*" == "scripts/ci/release-please/cut.cjs v10.6.0" ]] || exit 2
      : >"$WITNESS"
      exit "\${DUPLICATE:-0}"`,
    curl: `case "$*" in
      *"/git/ref/tags/v10.6.0")
        if [ -e "$WITNESS" ]; then sha=$AFTER; code=\${AFTER_CODE:-200};
        else sha=\${BEFORE:-}; code=\${BEFORE_CODE:-404}; fi
        if [ "$code" != 200 ]; then printf '{}\\n%s' "$code";
        elif [ "\${ANNOTATED:-}" = 1 ]; then
          printf '{"ref":"refs/tags/v10.6.0","object":{"type":"tag","sha":"tag-object"}}\\n200';
        else printf '{"ref":"refs/tags/v10.6.0","object":{"type":"commit","sha":"%s"}}\\n200' "$sha"; fi ;;
      *"/commits/refs/tags/v10.6.0")
        if [ "\${ANNOTATED_RESOLVE_ERROR:-}" = 1 ]; then exit 22; fi
        if [ -e "$WITNESS" ]; then sha=$AFTER; else sha=$BEFORE; fi
        printf '{"sha":"%s"}\\n%s' "$sha" "\${ANNOTATED_RESOLVE_CODE:-200}" ;;
      *"/commits/v10.6.0") printf '{"message":"No commit found for SHA: v10.6.0"}\\n422' ;;
      *"%{http_code}"*"/releases/tags/v10.6.0")
        if [ -e "$WITNESS" ] || [ -n "\${EXISTING:-}" ]; then printf 200;
        else printf 404; fi ;;
      *"/releases/tags/v10.6.0") printf '{"prerelease":%s}' "\${PRERELEASE:-true}" ;;
      *) exit 2 ;;
    esac`,
  });
  const env = {
    AFTER: "event",
    CI_REPO: "example/overlord",
    CI_WORKSPACE: dir,
    GITHUB_OUTPUT: output,
    GITHUB_SHA: "event",
    PATH: `${bin}:${process.env["PATH"] ?? ""}`,
    RELEASE_PR: "7",
    WITNESS: witness,
  };
  const tokenDir = join(dir, ".ci-tokens");
  await mkdir(tokenDir);
  async function run(extra: Record<string, string>) {
    await rm(witness, { force: true });
    await writeFile(output, "");
    await writeFile(join(tokenDir, "release-please-github-release"), "synthetic-token\n");
    return Bun.spawnSync(["bash", "scripts/ci/linux-release-please.sh", "github-release"], {
      cwd: dir,
      env: { ...env, ...extra },
    });
  }
  for (const ok of [{}, { ANNOTATED: "1" }] as const) {
    const result = await run(ok);
    expect(result.stderr.toString()).toBe("");
    expect(result.exitCode).toBe(0);
    expect(await readFile(output, "utf8")).toBe("tag=v10.6.0\n");
  }
  for (const rejected of [
    { BEFORE: "obsolete", BEFORE_CODE: "200" },
    { BEFORE: "obsolete", BEFORE_CODE: "200", ANNOTATED: "1" },
    { BEFORE: "event", BEFORE_CODE: "200", ANNOTATED: "1", ANNOTATED_RESOLVE_ERROR: "1" },
    { BEFORE: "event", BEFORE_CODE: "200", ANNOTATED: "1", ANNOTATED_RESOLVE_CODE: "302" },
    { BEFORE_CODE: "403" },
    { BEFORE_CODE: "409" },
    { BEFORE_CODE: "422" },
    { BEFORE_CODE: "500" },
  ] as const) {
    expect((await run(rejected)).exitCode).toBe(1);
    expect(await Bun.file(witness).exists()).toBe(false);
    expect(await readFile(output, "utf8")).toBe("");
  }
  for (const rejected of [
    { AFTER: "obsolete" },
    { AFTER: "obsolete", ANNOTATED: "1" },
    { AFTER_CODE: "404" },
    { AFTER_CODE: "422" },
    { PRERELEASE: "false" },
  ] as const) {
    expect((await run(rejected)).exitCode).toBe(1);
    expect(await readFile(output, "utf8")).toBe("");
  }
  const duplicate = { BEFORE: "event", BEFORE_CODE: "200", EXISTING: "1", DUPLICATE: "3" };
  expect((await run(duplicate)).exitCode).toBe(0);
  expect(await readFile(output, "utf8")).toBe("tag=\n");
  expect((await run({ ...duplicate, AFTER_CODE: "404" })).exitCode).toBe(1);
  expect(await readFile(output, "utf8")).toBe("tag=\n");
});

it("routes a historical retry through main without switching to its tag workflow", async () => {
  dir = await mkdtemp(join(tmpdir(), "release-dispatch-"));
  const bin = join(dir, "bin");
  const output = join(dir, "output");
  await installShims(bin, {
    gh: '[ "$*" = "api repos/example/overlord/git/ref/tags/v10.6.0 --silent" ]',
  });
  const env = {
    CI_REPO: "example/overlord",
    DRY_RUN: "",
    GITHUB_OUTPUT: output,
    GITHUB_REF: "refs/heads/main",
    PATH: `${bin}:${process.env["PATH"] ?? ""}`,
    TAG: "v10.6.0",
  };
  for (const [extra, expected] of [
    [{}, "tag=v10.6.0\nretry=true\n"],
    [{ DRY_RUN: "1" }, "tag=v10.6.0\nretry=false\n"],
    [{ GITHUB_REF: "refs/tags/v10.6.0" }, "tag=v10.6.0\nretry=false\n"],
  ] as const) {
    await writeFile(output, "");
    expect((await runStep("please", "tag", { ...env, ...extra })).exitCode).toBe(0);
    expect(await readFile(output, "utf8")).toBe(expected);
  }
  for (const ref of ["refs/heads/arbitrary", "refs/tags/v10.5.0"]) {
    await writeFile(output, "");
    expect((await runStep("please", "tag", { ...env, GITHUB_REF: ref })).exitCode).toBe(1);
    expect(await readFile(output, "utf8")).toBe("");
  }
});

it("accepts only the exact published, attested amd64 package for a historical retry", async () => {
  dir = await mkdtemp(join(tmpdir(), "release-apt-proof-"));
  const bin = join(dir, "bin");
  const digest = createHash("sha256").update("published deb").digest("hex");
  await installShims(bin, {
    "apt-get": `set -eu
      sources=\${1#-oDir::Etc::sourcelist=}
      [ "$2" = "-oDir::Etc::sourceparts=-" ] || exit 1
      grep -Fx "deb [arch=amd64 signed-by=$FIXTURE_DIR/scripts/ci/sherpas-apt.asc] https://apt.sherpas.com overlord main" "$sources"
      case "\${*: -1}" in
        update) [ "$APT_TRUSTED" = yes ] ;;
        overlord:amd64=10.6.0) [ "\${*: -2:1}" = download ] && printf '%s' "$PACKAGE" >overlord_10.6.0_amd64.deb ;;
        *) exit 1 ;;
      esac`,
    gh: `case "$1/$2" in
      api/repos/example/overlord/releases/tags/v10.6.0) printf 'sha256:%s\\n' "$ASSET_DIGEST" ;;
      api/repos/example/overlord/commits/v10.6.0) echo synthetic-commit ;;
      attestation/verify)
        [ "$(cat "$3")" = "published deb" ] &&
        [ "$4 $5 $6 $7 $8 $9" = "--repo example/overlord --signer-workflow example/overlord/.github/workflows/release.yml --source-digest synthetic-commit" ] &&
        [ "$PROVENANCE" = ok ] ;;
      *) exit 1 ;;
    esac`,
  });
  const env = {
    APT_TRUSTED: "yes",
    ASSET_DIGEST: digest,
    CI_COMMIT_TAG: "v10.6.0",
    CI_REPO: "example/overlord",
    FIXTURE_DIR: await realpath(dir),
    PACKAGE: "published deb",
    PATH: `${bin}:${process.env["PATH"] ?? ""}`,
    PROVENANCE: "ok",
    RUNNER_TEMP: dir,
  };
  for (const extra of [
    { APT_TRUSTED: "no" },
    { ASSET_DIGEST: "" },
    { PACKAGE: "wrong deb" },
    { PROVENANCE: "bad" },
  ]) {
    const blocked = await runStep("retry-apt", "verify", { ...env, ...extra });
    expect(blocked.exitCode).toBeGreaterThan(0);
  }
  const exact = await runStep("retry-apt", "verify", env);
  expect(exact.stderr.toString()).toBe("");
  expect(exact.exitCode).toBe(0);
});

it("puts deb attachment and APT behind both image builds without a dependency cycle", async () => {
  const { jobs } = await releaseWorkflow();
  const remaining = new Set(Object.keys(jobs));
  while (remaining.size > 0) {
    const ready = [...remaining].filter((job) =>
      [jobs[job]?.needs ?? []].flat().every((need) => !remaining.has(need)),
    );
    expect(ready.length).toBeGreaterThan(0);
    for (const job of ready) {
      remaining.delete(job);
    }
  }

  function requiresSuccess(job: string, need: string) {
    expect(jobs[job]?.needs).toContain(need);
    expect(jobs[job]?.if).toContain(`needs.${need}.result == 'success'`);
  }
  requiresSuccess("apt", "publish");
  for (const build of ["deb", "servers", "server-arm64"]) {
    requiresSuccess("publish", build);
  }
});

it("retains the debs through GitHub's failed-job rerun window", async () => {
  const { jobs } = await releaseWorkflow();
  const upload = jobs["deb"]?.steps.find(
    (step) => step.with?.["name"] === "deb-$" + "{{ matrix.arch }}",
  );
  expect(Number(upload?.with?.["retention-days"])).toBeGreaterThanOrEqual(30);
});

it.each([
  ["servers", "amd64"],
  ["server-arm64", "arm64"],
] as const)(
  "requires a freshly built deb on a %s dry run of a historical tag",
  async (job, arch) => {
    dir = await mkdtemp(join(tmpdir(), "release-image-dry-"));
    const bin = join(dir, "bin");
    await installShims(bin, { dpkg: `[ "$*" = --print-architecture ] && echo ${arch}` });
    await mkdir(join(dir, "scripts/ci"), { recursive: true });
    await writeFile(join(dir, "scripts/ci/linux-server-image.sh"), 'echo "historical script ran"');
    const env = {
      CI_COMMIT_TAG: "v10.6.0",
      DRY_RUN: "1",
      PATH: `${bin}:${process.env["PATH"] ?? ""}`,
    };
    const missing = await runStep(job, "dist", env);
    expect(missing.exitCode).toBe(1);
    expect(missing.stdout.toString()).toBe("");
    expect(missing.stderr.toString()).toContain(
      `dry run did not build dist/deb/overlord_10.6.0_${arch}.deb`,
    );
    await mkdir(join(dir, "dist/deb"), { recursive: true });
    await writeFile(join(dir, `dist/deb/overlord_10.6.0_${arch}.deb`), "fresh deb");
    const fresh = await runStep(job, "dist", env);
    expect(fresh.exitCode).toBe(0);
    expect(fresh.stdout.toString()).toBe("historical script ran\n");
  },
);

it("selects only new packages from the run's source commit for attestation and attachment", async () => {
  dir = await mkdtemp(join(tmpdir(), "release-packages-"));
  const bin = join(dir, "bin");
  await installShims(bin, { git: '[ "$*" = "rev-parse HEAD" ] && echo tagged-commit' });
  await mkdir(join(dir, "dist/deb"), { recursive: true });
  await writeFile(join(dir, "dist/deb/overlord_10.5.0_amd64.deb"), "unrelated");
  const output = join(dir, "output");
  const env = {
    CI_COMMIT_TAG: "v10.6.0",
    GITHUB_OUTPUT: output,
    GITHUB_SHA: "other-commit",
    PATH: `${bin}:${process.env["PATH"] ?? ""}`,
  };
  const carried = await runStep("publish", "packages", env);
  expect(carried.stderr.toString()).toBe("");
  expect(carried.exitCode).toBe(0);
  expect(await readFile(output, "utf8")).toBe("debs<<DEBS\nDEBS\n");

  await writeFile(join(dir, "dist/deb/overlord_10.6.0_arm64.deb"), "new package");
  await writeFile(output, "");
  const mismatched = await runStep("publish", "packages", env);
  expect(mismatched.exitCode).toBe(1);
  expect(await readFile(output, "utf8")).toBe("");

  const partial = await runStep("publish", "packages", { ...env, GITHUB_SHA: "tagged-commit" });
  expect(partial.stderr.toString()).toBe("");
  expect(partial.exitCode).toBe(0);
  expect(await readFile(output, "utf8")).toBe(
    "debs<<DEBS\ndist/deb/overlord_10.6.0_arm64.deb\nDEBS\n",
  );
});

const SERVER = `sha256:${"1".repeat(64)}`;
const CHROME = `sha256:${"2".repeat(64)}`;
const REBUILT_AMD = `sha256:${"3".repeat(64)}`;
const REBUILT_ARM = `sha256:${"4".repeat(64)}`;
const REBUILT_CHROME = `sha256:${"5".repeat(64)}`;
const REBUILT_INDEX = `sha256:${"6".repeat(64)}`;
const REGISTRY = "000000000000.dkr.ecr.eu-west-3.amazonaws.com";
const CARRIED = `overlord-server@${SERVER}\noverlord-chrome@${CHROME}\n`;

async function installShims(bin: string, shims: Record<string, string>) {
  await mkdir(bin);
  await Promise.all(
    Object.entries(shims).map(([name, body]) =>
      writeFile(join(bin, name), `#!/usr/bin/env bash\n${body}\n`, { mode: 0o700 }),
    ),
  );
}

describe("server package staging", () => {
  for (const [arch, machine] of [
    ["amd64", "x86_64"],
    ["arm64", "aarch64"],
  ] as const) {
    async function stage({
      runArtifact = false,
      attestedCommit = "tag-commit",
      attestedWorkflow = "example/overlord/.github/workflows/release.yml",
      attachedBytes = "attested deb",
    } = {}) {
      dir = await mkdtemp(join(tmpdir(), "release-server-deb-"));
      const bin = join(dir, "bin");
      const events = join(dir, "events");
      const name = `overlord_10.6.0_${arch}.deb`;
      await writeFile(events, "");
      await installShims(bin, {
        uname: `echo ${machine}`,
        git: '[ "$*" = "rev-parse HEAD" ] && echo tag-commit',
        gh: `case "$1/$2" in
          release/download)
            echo download >>"$EVENTS"
            [ "$3 $4 $5 $6 $8 $9" = "v10.6.0 --repo example/overlord --dir --pattern ${name}" ] &&
              printf '%s' "$ATTACHED_BYTES" >"$7/${name}" ;;
          attestation/verify)
            echo verify >>"$EVENTS"
            [ "$(cat "$3")" = "attested deb" ] &&
              [ "$4 $5 $6 $7 $8 $9" = "--repo example/overlord --signer-workflow $ATTESTED_WORKFLOW --source-digest $ATTESTED_COMMIT" ] ;;
          *) exit 1 ;;
        esac`,
        "dpkg-deb": `case "$1/\${3:-}" in
          -f/Package) echo overlord ;;
          -f/Version) echo 10.6.0 ;;
          -f/Architecture) echo ${arch} ;;
          -x/*)
            echo extract >>"$EVENTS"
            dest="$3/opt/overlord"
            mkdir -p "$dest/bin"
            echo '{}' >"$dest/version.json"
            cat >"$dest/bin/overlord" <<'STUB'
#!/usr/bin/env bash
echo smoke >>"$EVENTS"
echo '{"installed":"10.6.0"}'
STUB
            chmod 700 "$dest/bin/overlord" ;;
          *) exit 1 ;;
        esac`,
      });
      if (runArtifact) {
        await mkdir(join(dir, "dist/deb"), { recursive: true });
        await writeFile(join(dir, "dist/deb", name), "current run deb");
      }
      const result = Bun.spawnSync(
        ["bash", join(ROOT, "scripts/ci/linux-server-image.sh"), "dist"],
        {
          cwd: dir,
          env: {
            ATTACHED_BYTES: attachedBytes,
            ATTESTED_COMMIT: attestedCommit,
            ATTESTED_WORKFLOW: attestedWorkflow,
            CI_COMMIT_TAG: "v10.6.0",
            CI_PIPELINE_EVENT: "tag",
            CI_REPO: "example/overlord",
            EVENTS: events,
            GITHUB_SHA: "different-workflow-run-commit",
            PATH: `${bin}:${process.env["PATH"] ?? ""}`,
            RUNNER_TEMP: dir,
            TMPDIR: dir,
          },
        },
      );
      return { result, events: (await readFile(events, "utf8")).trim().split("\n") };
    }

    it(`verifies the attached ${arch} deb at the checked-out tag commit before extraction`, async () => {
      const { result, events } = await stage();
      expect(result.exitCode, result.stderr.toString()).toBe(0);
      expect(events).toEqual(["download", "verify", "extract", "smoke"]);
    });

    it.each([
      ["unattested bytes", { attachedBytes: "unattested deb" }],
      ["another source commit", { attestedCommit: "other-commit" }],
      ["another signing workflow", { attestedWorkflow: "example/overlord/other.yml" }],
    ] as const)(`rejects an attached ${arch} deb with %s before extraction`, async (_, proof) => {
      const { result, events } = await stage(proof);
      expect(events).toEqual(["download", "verify"]);
      expect(result.exitCode).not.toBe(0);
    });

    it(`uses this run's ${arch} artifact without a release lookup`, async () => {
      const { result, events } = await stage({ runArtifact: true });
      expect(result.exitCode, result.stderr.toString()).toBe(0);
      expect(events).toEqual(["extract", "smoke"]);
    });
  }
});

const IMAGE_SHIMS = {
  uname: "echo x86_64",
  git: "echo synthetic-commit",
  sha256sum: "cat >/dev/null",
  curl: `case \${*: -1} in
    */) cat >/dev/null; echo '<Account>000000000000</Account>' ;;
    *) while [ "$1" != -o ]; do shift; done; cp "$FIXTURE_BIN/cosign" "$2" ;;
  esac`,
  tar: 'cp "$FIXTURE_BIN/crane" "$4/crane"',
  sesame: `case $1 in
    aws) echo 'export AWS_ACCESS_KEY_ID=fake AWS_SECRET_ACCESS_KEY=fake AWS_SESSION_TOKEN=fake' ;;
    ecr-login) echo synthetic-login ;;
    *) exit 1 ;;
  esac`,
  cosign: `echo "cosign $1 \${*: -1}" >>"$EVENTS"`,
  crane: `case "$1" in
    auth) cat >/dev/null ;;
    digest)
      echo "read $2" >>"$EVENTS"
      case "$2" in
        */overlord-server:v10.6.0) echo '${SERVER}' ;;
        */overlord-chrome:v10.6.0) echo "$LIVE_CHROME" ;;
        */overlord-server:*-amd64) echo '${REBUILT_AMD}' ;;
        */overlord-server:*-arm64) echo '${REBUILT_ARM}' ;;
        */overlord-chrome:*-amd64) echo '${REBUILT_CHROME}' ;;
        *) exit 1 ;;
      esac ;;
    index) echo "write index $5" >>"$EVENTS"; echo "$REGISTRY/overlord-server@${REBUILT_INDEX}" ;;
    manifest) echo '{"manifests":[{"platform":{"os":"linux","architecture":"amd64"}},{"platform":{"os":"linux","architecture":"arm64"}}]}' ;;
    tag)
      if [[ "$2" == */overlord-chrome@* && "$3" = latest && "\${CHROME_WRITE_FAIL:-0}" = 1 ]]; then
        exit 1
      fi
      echo "write tag $2 $3" >>"$EVENTS" ;;
    *) exit 1 ;;
  esac`,
};

async function imageFixture() {
  dir = await mkdtemp(join(tmpdir(), "release-index-"));
  const bin = join(dir, "bin");
  const output = join(dir, "outputs");
  const events = join(dir, "registry-events");
  const manifest = join(dir, "attached-IMAGES");
  await installShims(bin, IMAGE_SHIMS);
  await writeFile(output, "");
  const env = {
    CHROME_AMD64: REBUILT_CHROME,
    CI_COMMIT_TAG: "v10.6.0",
    CI_PIPELINE_EVENT: "tag",
    CI_REPO: "example/overlord",
    EVENTS: events,
    FIXTURE_BIN: bin,
    GITHUB_OUTPUT: output,
    GITHUB_RUN_ATTEMPT: "1",
    GITHUB_RUN_ID: "2",
    GITHUB_SERVER_URL: "https://example.invalid",
    LIVE_CHROME: CHROME,
    PATH: `${bin}:${process.env["PATH"] ?? ""}`,
    RUNNER_TEMP: bin,
    SERVER_AMD64: REBUILT_AMD,
    SERVER_ARM64: REBUILT_ARM,
    TMPDIR: dir,
  };
  const script = join(ROOT, "scripts/ci/linux-server-image.sh");
  return {
    events,
    manifest,
    output,
    publish: (extra: Record<string, string>) =>
      Bun.spawnSync(["bash", script, "publish"], { cwd: dir, env: { ...env, ...extra } }),
    promote: (extra: Record<string, string>) =>
      Bun.spawnSync(["bash", script, "promote"], { cwd: dir, env: { ...env, ...extra } }),
  };
}

const TAG_READS = `read ${REGISTRY}/overlord-server:v10.6.0\nread ${REGISTRY}/overlord-chrome:v10.6.0\n`;

it("accepts carried bytes only after provenance verification and refuses new unattestable images", async () => {
  dir = await mkdtemp(join(tmpdir(), "release-provenance-"));
  const bin = join(dir, "bin");
  const output = join(dir, "outputs");
  await mkdir(join(dir, "tagged-source"));
  await installShims(bin, {
    git: "echo synthetic-commit",
    gh: `case "$1/$2" in
      release/view) printf '%s\\n' "$ASSET" ;;
      release/download) printf '%s' "$ATTACHED" >"\${*: -1}" ;;
      attestation/verify)
        [ "$(cat "$3")" = "\${ATTACHED%$'\\n'}" ] &&
          [ "$4 $5 $6 $7 $8 $9" = "--repo example/overlord --signer-workflow example/overlord/.github/workflows/release.yml --source-digest synthetic-commit" ] &&
          [ "$PROVENANCE" = ok ] ;;
      *) exit 1 ;;
    esac`,
  });
  await writeFile(output, "");
  const env = {
    ASSET: "IMAGES",
    ATTACHED: CARRIED,
    CI_COMMIT_TAG: "v10.6.0",
    CI_REPO: "example/overlord",
    GITHUB_OUTPUT: output,
    GITHUB_SHA: "another-commit",
    PATH: `${bin}:${process.env["PATH"] ?? ""}`,
    PROVENANCE: "bad",
    RUNNER_TEMP: dir,
  };
  expect((await runStep("server-index", "carried", env)).exitCode).toBe(1);
  expect(await readFile(output, "utf8")).toBe("");
  expect((await runStep("server-index", "carried", { ...env, PROVENANCE: "ok" })).exitCode).toBe(0);
  expect(await readFile(output, "utf8")).toBe(`file=${join(dir, "attached-IMAGES")}\n`);

  await writeFile(output, "");
  const newImages = await runStep("server-index", "carried", { ...env, ASSET: "" });
  expect(newImages.exitCode).toBe(1);
  expect(newImages.stderr.toString()).toContain("cannot attest new IMAGES");
  const tagRun = await runStep("server-index", "carried", {
    ...env,
    ASSET: "",
    GITHUB_SHA: "synthetic-commit",
  });
  const retryWithoutAsset = await runStep("server-index", "carried", {
    ...env,
    ASSET: "",
    GITHUB_SHA: "synthetic-commit",
    RETRY: "true",
  });
  expect(retryWithoutAsset.exitCode).toBe(1);
  expect(retryWithoutAsset.stderr.toString()).toContain("no attached IMAGES");
  expect(tagRun.stderr.toString()).toBe("");
  expect(tagRun.exitCode).toBe(0);
  expect(await readFile(output, "utf8")).toBe("");
});

describe("server index publication", () => {
  it("reuses the carried IMAGES without promoting or attesting any rebuilt digest", async () => {
    const { events, manifest, output, publish } = await imageFixture();
    await writeFile(manifest, CARRIED);
    const result = publish({ CARRIED_IMAGES: manifest });
    expect(result.stderr.toString()).toBe("");
    expect(result.exitCode).toBe(0);
    expect(await readFile(events, "utf8")).toBe(TAG_READS);
    expect(await readFile(output, "utf8")).toBe("verified_carried=true\n");
  });

  it("refuses promotion without any registry write when the attached bytes disagree", async () => {
    const { events, manifest, output, publish } = await imageFixture();
    await writeFile(manifest, CARRIED);
    const result = publish({ CARRIED_IMAGES: manifest, LIVE_CHROME: REBUILT_CHROME });
    expect(result.stderr.toString()).toContain("attached IMAGES");
    expect(result.exitCode).toBe(1);
    expect(await readFile(events, "utf8")).toBe(TAG_READS);
    expect(await readFile(output, "utf8")).toBe("");
  });

  it("lists only the new index and Chrome digests, with attestations for all four subjects", async () => {
    const { events, output, publish } = await imageFixture();
    const result = publish({});
    expect(result.stderr.toString()).toBe("");
    expect(result.exitCode).toBe(0);
    const writes = (await readFile(events, "utf8")).split("\n");
    expect(writes.filter((line) => line.endsWith(" latest"))).toEqual([]);
    const signed = writes.filter((line) => line.startsWith("cosign "));
    expect(signed).toEqual(
      [
        `overlord-server@${REBUILT_AMD}`,
        `overlord-server@${REBUILT_ARM}`,
        `overlord-server@${REBUILT_INDEX}`,
        `overlord-chrome@${REBUILT_CHROME}`,
      ].flatMap((ref) => ["sign", "attest"].map((cmd) => `cosign ${cmd} ${REGISTRY}/${ref}`)),
    );
    expect(await readFile(output, "utf8")).toBe(
      `images<<IMAGES\noverlord-server@${REBUILT_INDEX}\noverlord-chrome@${REBUILT_CHROME}\nIMAGES\n`,
    );
  });
});

it("runs current publication policy with the historical checkout as its evidence", async () => {
  dir = await mkdtemp(join(tmpdir(), "release-policy-"));
  await mkdir(join(dir, "scripts/ci"), { recursive: true });
  await mkdir(join(dir, "tagged-source/scripts/ci"), { recursive: true });
  await writeFile(
    join(dir, "scripts/ci/linux-server-image.sh"),
    `printf "%s:%s" "\${PWD##*/}" "$1"`,
  );
  await writeFile(join(dir, "tagged-source/scripts/ci/linux-server-image.sh"), "exit 77");
  const workflow = await releaseWorkflow();
  expect(workflow.concurrency).toEqual({ group: "release", queue: "max" });
  expect(
    workflow.jobs["server-index"]?.steps.find((step) => step.with?.["path"] === "tagged-source")
      ?.with?.["ref"],
  ).toBe("refs/tags/$" + "{{ env.CI_COMMIT_TAG }}");
  const dryPublish = await runStep("server-index", "publish", { DRY_RUN: "1" });
  expect(dryPublish.stderr.toString()).toBe("");
  expect(dryPublish.exitCode).toBe(0);
  expect(dryPublish.stdout.toString()).toBe("tagged-source:publish");
});

describe("latest registry promotion", () => {
  it("inventories both versions before the first write and retries after a partial retag", async () => {
    const { events, manifest, promote } = await imageFixture();
    await writeFile(manifest, CARRIED);
    const server = `write tag ${REGISTRY}/overlord-server@${SERVER} latest\n`;
    const chrome = `write tag ${REGISTRY}/overlord-chrome@${CHROME} latest\n`;
    expect(promote({ RELEASE_IMAGES: manifest, CHROME_WRITE_FAIL: "1" }).exitCode).toBe(1);
    expect(await readFile(events, "utf8")).toBe(`${TAG_READS}${server}`);
    const retry = promote({ RELEASE_IMAGES: manifest });
    expect(retry.stderr.toString()).toBe("");
    expect(retry.exitCode).toBe(0);
    expect(await readFile(events, "utf8")).toBe(
      `${TAG_READS}${server}${TAG_READS}${server}${chrome}`,
    );
  });

  it("does not retag either image when an attached digest disagrees", async () => {
    const { events, manifest, promote } = await imageFixture();
    await writeFile(manifest, CARRIED);
    const result = promote({ RELEASE_IMAGES: manifest, LIVE_CHROME: REBUILT_CHROME });
    expect(result.exitCode).toBe(1);
    expect(result.stderr.toString()).toContain("attached IMAGES");
    expect(await readFile(events, "utf8")).toBe(TAG_READS);
  });
});

async function promotionFixture() {
  dir = await mkdtemp(join(tmpdir(), "release-promotion-"));
  const bin = join(dir, "bin");
  const output = join(dir, "outputs");
  const events = join(dir, "events");
  const manifest = join(dir, "release-IMAGES");
  await installShims(bin, {
    gh: `case "$1/$2" in
      api/repos/example/overlord/releases/tags/v10.6.0)
        [ "\${VISIBLE:-1}" = 1 ] || exit 4
        printf '{"id":7,"draft":%s,"prerelease":%s,"assets":[{"name":"overlord_10.6.0_amd64.deb"},{"name":"%s"}]}' "\${DRAFT:-false}" "$PRERELEASE" "\${ASSET:-IMAGES}" ;;
      api/--paginate)
        [ "$3" = "repos/example/overlord/releases?per_page=100" ] || exit 3
        printf '%s\\n' "$FULL_TAGS" "\${SECOND_PAGE:-}"; exit "\${LIST_EXIT:-0}" ;;
      api/repos/example/overlord/commits/v10.6.0) echo synthetic-commit ;;
      release/download) printf '%s' "$ATTACHED" >"\${*: -1}" ;;
      attestation/verify)
        [ "$PROVENANCE" = ok ] && [ "\${*: -1}" = synthetic-commit ] &&
          [ "$(cat "$3")" = "\${ATTACHED%$'\\n'}" ] ;;
      api/-X) printf '%s\\n' "$*" >>"$EVENTS" ;;
      *) exit 1 ;;
    esac`,
  });
  const env = {
    ATTACHED: CARRIED,
    CI_COMMIT_TAG: "v10.6.0",
    CI_REPO: "example/overlord",
    DRY_RUN: "",
    EVENTS: events,
    FULL_TAGS: "v10.5.0",
    GITHUB_OUTPUT: output,
    PATH: `${bin}:${process.env["PATH"] ?? ""}`,
    PRERELEASE: "true",
    PROVENANCE: "ok",
    RUNNER_TEMP: dir,
  };
  return {
    events,
    manifest,
    output,
    run: async (extra: Record<string, string>) => {
      await writeFile(output, "");
      await writeFile(events, "");
      await rm(manifest, { force: true });
      return runStep("promote", "complete", { ...env, ...extra });
    },
  };
}

it("completes older releases without offering either registry write, even on a rerun", async () => {
  const { events, output, run } = await promotionFixture();
  const older = { FULL_TAGS: "v10.5.0", SECOND_PAGE: "v10.20.0" };
  expect((await run(older)).exitCode).toBe(0);
  expect(await readFile(events, "utf8")).toContain("make_latest=false");
  expect(await readFile(output, "utf8")).toBe("");
  expect((await run({ ...older, PRERELEASE: "false" })).exitCode).toBe(0);
  expect(await readFile(events, "utf8")).toBe("");
  expect(await readFile(output, "utf8")).toBe("");
});

it("allows only the highest full release's attested images, including a retry after GitHub promotion", async () => {
  const { events, manifest, output, run } = await promotionFixture();
  for (const blocked of [
    { VISIBLE: "0" },
    { DRAFT: "true" },
    { ASSET: "unrelated" },
    { LIST_EXIT: "1" },
    { PROVENANCE: "bad" },
  ]) {
    expect((await run(blocked)).exitCode).toBeGreaterThan(0);
    expect(await readFile(events, "utf8")).toBe("");
    expect(await readFile(output, "utf8")).toBe("");
  }
  expect((await run({ DRY_RUN: "1" })).exitCode).toBe(0);
  expect(await readFile(events, "utf8")).toBe("");
  expect(await readFile(output, "utf8")).toBe("");
  expect((await run({})).exitCode).toBe(0);
  expect(await readFile(events, "utf8")).toContain("make_latest=true");
  expect(await readFile(output, "utf8")).toBe(`file=${manifest}\n`);
  expect((await run({ PRERELEASE: "false", FULL_TAGS: "v10.5.0\nv10.6.0" })).exitCode).toBe(0);
  expect(await readFile(events, "utf8")).toBe("");
  expect(await readFile(output, "utf8")).toBe(`file=${manifest}\n`);
});

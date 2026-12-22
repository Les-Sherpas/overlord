import { afterEach, describe, expect, test as it } from "bun:test";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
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
  with?: Record<string, string>;
};

async function releaseWorkflow() {
  return Bun.YAML.parse(await readFile(join(ROOT, ".github/workflows/release.yml"), "utf8")) as {
    concurrency: { group: string; queue: string };
    jobs: Partial<Record<string, { steps: Step[] }>>;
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
      [ "$2" = "-oDir::Etc::sourceparts=-" ] &&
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

it("selects only this tag's downloaded debs for attestation and attachment", async () => {
  dir = await mkdtemp(join(tmpdir(), "release-packages-"));
  await mkdir(join(dir, "dist/deb"), { recursive: true });
  await writeFile(join(dir, "dist/deb/overlord_10.5.0_amd64.deb"), "unrelated");
  const output = join(dir, "output");
  const env = { CI_COMMIT_TAG: "v10.6.0", GITHUB_OUTPUT: output };
  const carried = await runStep("publish", "packages", env);
  expect(carried.stderr.toString()).toBe("");
  expect(carried.exitCode).toBe(0);
  expect(await readFile(output, "utf8")).toBe("debs<<DEBS\nDEBS\n");

  await writeFile(join(dir, "dist/deb/overlord_10.6.0_arm64.deb"), "new package");
  await writeFile(output, "");
  const partial = await runStep("publish", "packages", env);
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

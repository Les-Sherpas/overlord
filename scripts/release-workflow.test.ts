import { afterEach, describe, expect, test as it } from "bun:test";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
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

async function runStep(job: string, id: string, env: Record<string, string>) {
  const workflow = Bun.YAML.parse(
    await readFile(join(ROOT, ".github/workflows/release.yml"), "utf8"),
  ) as { jobs: Record<string, { steps: { id?: string; run?: string }[] }> };
  const script = workflow.jobs[job]?.steps.find((step) => step.id === id)?.run;
  if (script === undefined) {
    throw new Error(`Missing release workflow step ${job}/${id}`);
  }
  return Bun.spawnSync(["bash", "-euo", "pipefail", "-c", script], {
    cwd: dir,
    env: { PATH: process.env["PATH"] ?? "", ...env },
  });
}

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
    tag) echo "write tag $2 $3" >>"$EVENTS" ;;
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
  };
}

const TAG_READS = `read ${REGISTRY}/overlord-server:v10.6.0\nread ${REGISTRY}/overlord-chrome:v10.6.0\n`;

it("accepts carried bytes only after provenance verification and refuses new unattestable images", async () => {
  dir = await mkdtemp(join(tmpdir(), "release-provenance-"));
  const bin = join(dir, "bin");
  const output = join(dir, "outputs");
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
    const signed = (await readFile(events, "utf8"))
      .split("\n")
      .filter((line) => line.startsWith("cosign "));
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

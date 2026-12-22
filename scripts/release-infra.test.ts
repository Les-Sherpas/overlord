import { expect, test as it } from "bun:test";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";

const ROOT = join(import.meta.dir, "..");
const AWS_ADMIN_RUN = join(ROOT, "docker/server/bin/aws-admin-run");
const LINUX_APT = join(ROOT, "scripts/ci/linux-apt.sh");
const FIRST_ACCOUNT = "111111111111";
const SECOND_ACCOUNT = "222222222222";
const ROLE = "Release.Team+=,@_-";
// biome-ignore lint/security/noSecrets: this fingerprint identifies the public verification key.
const APT_FINGERPRINT = "A6D2F762384B4A56BE2A6CD5AE031DE1B9198EFD";
const INDEX_DIR = "main/binary-amd64";

function write(path: string, contents: string, mode = 0o644): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, contents, { mode });
}

function executable(root: string, name: string, body: string): void {
  write(join(root, "bin", name), `#!/bin/bash\nset -euo pipefail\n${body}\n`, 0o755);
}

function fixture(run: (root: string) => void): void {
  const root = mkdtempSync(join(tmpdir(), "release-infra-"));
  try {
    run(root);
  } finally {
    rmSync(root, { force: true, recursive: true });
  }
}

function runShell(root: string, script: string, args: string[], env: Record<string, string>) {
  return Bun.spawnSync(["/bin/bash", script, ...args], {
    cwd: root,
    env: { PATH: `${join(root, "bin")}:${Bun.env["PATH"]}`, HOME: root, TMPDIR: root, ...env },
    stdout: "pipe",
    stderr: "pipe",
  });
}

const FAKE_STS = `
[[ $1 == sts && $2 == assume-role && $3 == --role-arn ]]
[[ $AWS_ACCESS_KEY_ID == fixture-source && -z \${AWS_SESSION_TOKEN+x} && -z \${AWS_PROFILE+x} ]]
printf '%s\\n' "$4" >> "$HOME/assumptions"
printf '{"Credentials":{"AccessKeyId":"%s","SecretAccessKey":"fixture-secret","SessionToken":"fixture-session","Expiration":"2099-01-01T00:00:00Z"}}\\n' "$4"
`;

function runAsRole(root: string, account: string, options: Record<string, string> = {}) {
  const args = [
    "exec",
    "--",
    "/bin/bash",
    "-c",
    'printf "%s\\n" "$AWS_ACCESS_KEY_ID" "$AWS_REGION"',
  ];
  return runShell(root, AWS_ADMIN_RUN, args, {
    AWS_ADMIN_ACCOUNT: account,
    AWS_ADMIN_ROLE: ROLE,
    AWS_ADMIN_ACCESS_KEY_ID: "fixture-source",
    AWS_ADMIN_SECRET_ACCESS_KEY: "fixture-source-secret",
    AWS_ADMIN_OTP: "000000",
    AWS_ACCESS_KEY_ID: "fixture-inherited",
    AWS_SECRET_ACCESS_KEY: "fixture-inherited-secret",
    AWS_SESSION_TOKEN: "fixture-inherited-session",
    AWS_PROFILE: "fixture-inherited-profile",
    ...options,
  });
}

function roleArn(account: string): string {
  return `arn:aws:iam::${account}:role/${ROLE}`;
}

it("same-named roles in two accounts reuse only their own AWS sessions", () => {
  fixture((root) => {
    executable(root, "aws", FAKE_STS);
    executable(root, "op", "exit 90");
    write(
      join(root, `.cache/aws-admin-run/env-${FIRST_ACCOUNT}-${ROLE}`),
      ["# expires 4102444800", "export AWS_ACCESS_KEY_ID=fixture-legacy", ""].join("\n"),
      0o600,
    );
    for (const account of [FIRST_ACCOUNT, SECOND_ACCOUNT]) {
      const result = runAsRole(root, account);
      expect(result.exitCode, result.stderr.toString()).toBe(0);
      expect(result.stdout.toString()).toBe(`${roleArn(account)}\neu-west-3\n`);
    }
    const cached = runAsRole(root, FIRST_ACCOUNT, {
      AWS_ADMIN_ACCESS_KEY_ID: "",
      AWS_ADMIN_REGION: "eu-west-1",
    });
    expect(cached.exitCode, cached.stderr.toString()).toBe(0);
    expect(cached.stdout.toString()).toBe(`${roleArn(FIRST_ACCOUNT)}\neu-west-1\n`);
    const exported = runShell(root, AWS_ADMIN_RUN, ["env"], {
      AWS_ADMIN_ACCOUNT: SECOND_ACCOUNT,
      AWS_ADMIN_ROLE: ROLE,
    });
    expect(exported.exitCode, exported.stderr.toString()).toBe(0);
    expect(exported.stdout.toString()).toContain(
      `export AWS_ACCESS_KEY_ID=${roleArn(SECOND_ACCOUNT)}\n`,
    );
    expect(readFileSync(join(root, "assumptions"), "utf8")).toBe(
      `${roleArn(FIRST_ACCOUNT)}\n${roleArn(SECOND_ACCOUNT)}\n`,
    );
  });
});

it("AWS admin rejects invalid identifiers before contacting STS", () => {
  fixture((root) => {
    executable(root, "aws", "exit 91");
    const account = runAsRole(root, "1234");
    expect(account.exitCode).toBe(1);
    expect(account.stderr.toString()).toContain("AWS_ADMIN_ACCOUNT");
    const role = runAsRole(root, FIRST_ACCOUNT, { AWS_ADMIN_ROLE: "nested/Release" });
    expect(role.exitCode).toBe(1);
    expect(role.stderr.toString()).toContain("AWS_ADMIN_ROLE");
  });
});

const FAKE_DPKG = `
[ "$1" = -f ]
case "$3" in
  Package) echo overlord ;;
  Architecture) echo amd64 ;;
  Version) cat "$2" ;;
  *) exit 92 ;;
esac
`;

const FAKE_FTPARCHIVE = `
if [ "$1" = packages ]; then
  for deb in "$2/"*.deb; do
    printf 'Package: overlord\\nVersion: %s\\nArchitecture: amd64\\nFilename: %s\\n\\n' "$(cat "$deb")" "$deb"
  done
else
  for arg in "$@"; do
    case "$arg" in
      APT::FTPArchive::Release::Acquire-By-Hash=yes)
        echo 'Acquire-By-Hash: yes' ;;
    esac
  done
  for algorithm in SHA256 SHA512; do
    echo "$algorithm:"
    case "$algorithm" in SHA256) hash=sha256sum ;; SHA512) hash=sha512sum ;; esac
    for index in ${INDEX_DIR}/Packages ${INDEX_DIR}/Packages.gz; do
      sum=$("$hash" "$index")
      printf ' %s %s %s\\n' "\${sum%% *}" "$(wc -c < "$index" | tr -d ' ')" "$index"
    done
  done
fi
`;

const FAKE_SESAME = `
if [ "$1" = aws ]; then exit 0; fi
[[ $1 == apt-sign && $5 == --release && $7 == --inrelease && $9 == --release-gpg ]]
cp "$6" "$8"
echo synthetic-detached-signature > "\${10}"
`;

const FAKE_GPG = `
case " $* " in
  *' --import '*) ;;
  *' --list-keys '*) echo 'fpr:::::::::${APT_FINGERPRINT}:' ;;
  *' --verify '*) echo '[GNUPG:] VALIDSIG a b c d e f g h i ${APT_FINGERPRINT}' ;;
  *' --decrypt '* )
    cp "$8" "$6"
    echo '[GNUPG:] VALIDSIG a b c d e f g h i ${APT_FINGERPRINT}' ;;
  *) exit 93 ;;
esac
`;

const FAKE_APT_AWS = `
case "$1 $2" in
  's3 cp'|'s3 sync')
    operation=$2
    shift 2
    [ "$1" = --no-progress ] && shift
    src=$1 dst=$2
    case "$src" in s3://fixture/*) src="$HOME/bucket/\${src#s3://fixture/}" ;; esac
    case "$dst" in
      s3://fixture/*)
        key=\${dst#s3://fixture/}
        if [[ $key == $FAIL_PUT ]]; then exit 95; fi
        dst="$HOME/bucket/$key" ;;
    esac
    if [ "$operation" = sync ]; then
      if [ "\${3:-}" = --delete ]; then rm -rf "$dst"; fi
      mkdir -p "$dst"
      if [ -d "$src" ]; then cp -R "$src/." "$dst/"; fi
    else
      mkdir -p "\${dst%/*}"
      cp "$src" "$dst"
    fi ;;
  'cloudfront create-invalidation') echo fixture-invalidation ;;
  'cloudfront wait') ;;
  *) exit 94 ;;
esac
`;

function aptFixture(root: string): void {
  executable(root, "sha256sum", 'exec shasum -a 256 "$@"');
  executable(root, "sha512sum", 'exec shasum -a 512 "$@"');
  executable(root, "dpkg-deb", FAKE_DPKG);
  executable(root, "apt-ftparchive", FAKE_FTPARCHIVE);
  executable(root, "sesame", FAKE_SESAME);
  executable(root, "gpg", FAKE_GPG);
  executable(root, "aws", FAKE_APT_AWS);
}

function publish(root: string, version: string, failPut = "") {
  write(join(root, `dist/deb/overlord_${version}_amd64.deb`), `${version}\n`);
  return runShell(root, LINUX_APT, [], {
    APT_BUCKET: "fixture",
    APT_DISTRIBUTION_ID: "fixture-distribution",
    CI_COMMIT_TAG: `v${version}`,
    CI_PIPELINE_EVENT: "tag",
    CI_REPO: "fixture/repo",
    FAIL_PUT: failPut,
    GITHUB_EVENT_NAME: "push",
    RUNNER_TEMP: join(root, "bin"),
  });
}

function verifyAvailableIndexes(dist: string, release: string): void {
  if (!release.includes("Acquire-By-Hash: yes\n")) {
    throw new Error("Release does not advertise by-hash indexes");
  }
  for (const algorithm of ["SHA256", "SHA512"]) {
    const start = release.indexOf(`${algorithm}:\n`);
    if (start < 0) {
      throw new Error(`Release does not list ${algorithm} checksums`);
    }
    const rows = release.slice(start).split("\n").slice(1, 3);
    for (const name of ["Packages", "Packages.gz"]) {
      const row = rows.find((line) => line.endsWith(` ${INDEX_DIR}/${name}`));
      const [, digest, size] = row?.split(" ") ?? [];
      if (!(digest && size)) {
        throw new Error(`Release does not list ${algorithm} for ${name}`);
      }
      const bytes = readFileSync(join(dist, INDEX_DIR, "by-hash", algorithm, digest));
      if (
        bytes.byteLength !== Number(size) ||
        createHash(algorithm.toLowerCase()).update(bytes).digest("hex") !== digest
      ) {
        throw new Error(`The published ${algorithm} by-hash index for ${name} is incorrect`);
      }
    }
  }
}

it("interrupted APT publication preserves old signed index bytes until the next generation is ready", () => {
  fixture((root) => {
    aptFixture(root);
    const dist = join(root, "bucket/dists/overlord");
    const inRelease = join(dist, "InRelease");
    const first = publish(root, "1.0.0");
    expect(first.exitCode, first.stderr.toString()).toBe(0);
    const oldRelease = readFileSync(inRelease, "utf8");
    verifyAvailableIndexes(dist, oldRelease);

    const missingIndex = publish(root, "2.0.0", "dists/overlord/main/*/by-hash/SHA512/*");
    expect(missingIndex.exitCode, missingIndex.stderr.toString()).toBe(95);
    expect(readFileSync(inRelease, "utf8")).toBe(oldRelease);
    expect(readFileSync(join(dist, "Release"), "utf8")).toBe(oldRelease);

    const interrupted = publish(root, "2.0.0", "dists/overlord/InRelease");
    expect(interrupted.exitCode, interrupted.stderr.toString()).toBe(95);
    expect(readFileSync(inRelease, "utf8")).toBe(oldRelease);
    expect(readFileSync(join(dist, INDEX_DIR, "Packages"), "utf8")).toContain("Version: 2.0.0\n");
    verifyAvailableIndexes(dist, oldRelease);
    const nextRelease = readFileSync(join(dist, "Release"), "utf8");
    expect(nextRelease).not.toBe(oldRelease);
    verifyAvailableIndexes(dist, nextRelease);

    const done = publish(root, "2.0.0");
    expect(done.exitCode, done.stderr.toString()).toBe(0);
    expect(readFileSync(inRelease, "utf8")).toBe(nextRelease);
    verifyAvailableIndexes(dist, oldRelease);
    verifyAvailableIndexes(dist, nextRelease);
  });
}, 15_000);

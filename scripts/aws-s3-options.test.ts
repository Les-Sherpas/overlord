// `bun test scripts/`: every `aws s3 <command>` in the CI scripts passes only options that command takes. The CLI
// rejects any other with `Unknown options` at run time, which on a tag pipeline means after the release is out.
import { describe, expect, test as it } from "bun:test";
import { join } from "node:path";

const ROOT = join(import.meta.dir, "..");

// awscli 2.9.19, Debian bookworm's `awscli` that the CI steps install: awscli/data/cli.json "options".
const GLOBAL = [
  "ca-bundle",
  "cli-auto-prompt",
  "cli-binary-format",
  "cli-connect-timeout",
  "cli-read-timeout",
  "color",
  "debug",
  "endpoint-url",
  "no-cli-auto-prompt",
  "no-cli-pager",
  "no-paginate",
  "no-sign-request",
  "no-verify-ssl",
  "output",
  "profile",
  "query",
  "region",
];
// awscli 2.9.19 awscli/customizations/s3/subcommands.py TRANSFER_ARGS.
const TRANSFER = [
  "acl",
  "cache-control",
  "content-disposition",
  "content-encoding",
  "content-language",
  "content-type",
  "dryrun",
  "exclude",
  "expires",
  "follow-symlinks",
  "force-glacier-transfer",
  "grants",
  "ignore-glacier-warnings",
  "include",
  "no-follow-symlinks",
  "no-guess-mime-type",
  "no-progress",
  "only-show-errors",
  "page-size",
  "quiet",
  "request-payer",
  "source-region",
  "sse",
  "sse-c",
  "sse-c-copy-source",
  "sse-c-copy-source-key",
  "sse-c-key",
  "sse-kms-key-id",
  "storage-class",
  "website-redirect",
];
// awscli 2.9.19 subcommands.py ARG_TABLE of each command (sync adds its syncstrategy/ options). A command missing here
// fails the test: add its table from the same source.
const S3_OPTIONS: Record<string, readonly string[]> = {
  cp: [...TRANSFER, "metadata", "copy-props", "metadata-directive", "expected-size", "recursive"],
  ls: ["recursive", "page-size", "human-readable", "summarize", "request-payer"],
  mv: [...TRANSFER, "metadata", "copy-props", "metadata-directive", "recursive"],
  rm: [
    "dryrun",
    "quiet",
    "recursive",
    "request-payer",
    "include",
    "exclude",
    "only-show-errors",
    "page-size",
  ],
  sync: [
    ...TRANSFER,
    "metadata",
    "copy-props",
    "metadata-directive",
    "delete",
    "exact-timestamps",
    "size-only",
  ],
};

const AWS_S3_CALL = /\baws\s+s3\s+([a-z-]+)((?:[^;|&)\n\\]|\\\n|\\.)*)/gu;
const LONG_OPTION = /(?:^|\s)--([a-z0-9-]+)/gu;

// One message per `aws s3` call in `source` that names a command missing from S3_OPTIONS or passes an option its
// command does not take. A call runs from `aws s3` to the end of its shell command, `\`-continued lines included.
function awsS3OptionErrors(file: string, source: string): string[] {
  const errors: string[] = [];
  for (const call of source.matchAll(AWS_S3_CALL)) {
    const command = call[1] ?? "";
    const allowed = S3_OPTIONS[command];
    const where = `${file}:${source.slice(0, call.index).split("\n").length}`;
    if (allowed === undefined) {
      errors.push(
        `${where}: aws s3 ${command} has no option table in scripts/aws-s3-options.test.ts`,
      );
      continue;
    }
    for (const option of (call[2] ?? "").matchAll(LONG_OPTION)) {
      const name = option[1] ?? "";
      if (!(allowed.includes(name) || GLOBAL.includes(name))) {
        errors.push(`${where}: aws s3 ${command} takes no --${name}`);
      }
    }
  }
  return errors;
}

describe("awsS3OptionErrors", () => {
  it("rejects an option the command does not take, which the CLI would refuse with Unknown options", () => {
    expect(awsS3OptionErrors("x.sh", 'aws s3 rm --no-progress "s3://b/k"\n')).toEqual([
      "x.sh:1: aws s3 rm takes no --no-progress",
    ]);
  });

  it("reads a call across continued lines up to the end of its shell command and names the call's own line", () => {
    const source = [
      'aws s3 sync --no-progress "a/" "s3://b/a/" \\',
      "  --delete --region eu-west-3 && echo --no-such",
      'aws s3 cp --no-progress "s3://b/k" k | tee --append log',
      "aws s3 rm --no-progress s3://b/k",
    ].join("\n");
    expect(awsS3OptionErrors("x.sh", source)).toEqual(["x.sh:4: aws s3 rm takes no --no-progress"]);
  });

  it("names a command it has no table for", () => {
    expect(awsS3OptionErrors("x.sh", "aws s3 presign s3://b/k")).toEqual([
      "x.sh:1: aws s3 presign has no option table in scripts/aws-s3-options.test.ts",
    ]);
  });
});

it("every aws s3 call in the CI scripts and workflows passes only options its command takes", async () => {
  const errors: string[] = [];
  let scanned = 0;
  for (const pattern of ["scripts/ci/**/*.sh", ".woodpecker/**/*.sh", ".github/workflows/*.yml"]) {
    for await (const file of new Bun.Glob(pattern).scan({ cwd: ROOT, dot: true })) {
      scanned += 1;
      errors.push(...awsS3OptionErrors(file, await Bun.file(join(ROOT, file)).text()));
    }
  }
  expect(scanned).toBeGreaterThan(0);
  expect(errors).toEqual([]);
});

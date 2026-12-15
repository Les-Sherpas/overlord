// `bun test scripts/`: the release signer's refusals, the signature format the node's verifier reads
// (crates/overlord/src/upgrade/signature.rs, against the same fixture), and the rule every pipeline keeps: the signing
// key only in a step that runs the checked copy of this script.
import { afterEach, describe, expect, test as it } from "bun:test";
import {
  createHash,
  createPrivateKey,
  createPublicKey,
  generateKeyPairSync,
  verify,
} from "node:crypto";
import { mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  KeyError,
  main,
  parseSign,
  rawPublicKey,
  SIGNED_PREFIX,
  signedMessage,
  signSums,
  UsageError,
} from "./release-sign.ts";

const ROOT = join(import.meta.dir, "..");
const FIXTURE = join(ROOT, "crates/overlord/src/upgrade/testdata/release-signature");
/** The tests' throwaway key, seed bytes 1..=32: the Rust tests' `test_signer`. */
const TEST_KEY = createPrivateKey({
  format: "der",
  key: Buffer.concat([
    Buffer.from("302e020100300506032b657004220420", "hex"),
    Buffer.from(Array.from({ length: 32 }, (_, index) => index + 1)),
  ]),
  type: "pkcs8",
});
let dir = "";

afterEach(async () => {
  if (dir !== "") {
    await rm(dir, { force: true, recursive: true });
  }
  dir = "";
});

function refusal(argv: readonly string[]): string {
  try {
    parseSign(argv);
  } catch (error) {
    if (error instanceof UsageError) {
      return error.message;
    }
    throw error;
  }
  throw new Error(`parseSign accepted ${argv.join(" ")}`);
}

const KEY = rawPublicKey(TEST_KEY);

describe("parseSign", () => {
  it("reads absolute paths and the expected key", () => {
    expect(
      parseSign(["--sums", "/d/SHA256SUMS", "--out", "/d/SHA256SUMS.sig", "--expect-key", KEY]),
    ).toEqual({
      expectKey: KEY,
      out: "/d/SHA256SUMS.sig",
      sums: "/d/SHA256SUMS",
    });
  });

  it("refuses relative paths, a malformed key, repeated and unknown flags", () => {
    expect(refusal(["--sums", "SHA256SUMS", "--out", "/o", "--expect-key", KEY])).toContain(
      "not an absolute path",
    );
    expect(refusal(["--sums", "/s", "--out", "/o", "--expect-key", "abc"])).toContain(
      "not a base64url Ed25519 public key",
    );
    expect(refusal(["--sums", "/s", "--sums", "/s"])).toContain("given twice");
    expect(refusal(["--key", "x"])).toContain('unexpected "--key"');
    expect(refusal(["--sums"])).toContain('unexpected "--sums"');
  });
});

describe("signSums", () => {
  it("writes the fixture the Rust verifier checks, byte for byte", async () => {
    const sums = await readFile(join(FIXTURE, "SHA256SUMS"));
    expect(`${KEY}\n`).toBe(await readFile(join(FIXTURE, "key.pub"), "utf8"));
    expect(signSums(sums, TEST_KEY, KEY)).toBe(
      await readFile(join(FIXTURE, "SHA256SUMS.sig"), "utf8"),
    );
  });

  it("signs the domain prefix followed by the exact bytes, in base64 with a newline", () => {
    const sums = Buffer.from("x  a.tar.gz\n");
    const text = signSums(sums, TEST_KEY, KEY);
    expect(text.endsWith("\n")).toBe(true);
    const signature = Buffer.from(text.trim(), "base64");
    expect(signature.length).toBe(64);
    const pub = createPublicKey(TEST_KEY);
    expect(verify(null, Buffer.concat([Buffer.from(SIGNED_PREFIX), sums]), pub, signature)).toBe(
      true,
    );
    expect(signedMessage(sums).toString()).toBe(`overlord release SHA256SUMS v1\nx  a.tar.gz\n`);
    expect(verify(null, sums, pub, signature)).toBe(false);
  });

  it("refuses a key other than the expected one, and a key that is not Ed25519", () => {
    const other = generateKeyPairSync("ed25519").privateKey;
    expect(() => signSums(Buffer.from("x"), other, KEY)).toThrow(KeyError);
    const rsa = generateKeyPairSync("rsa", { modulusLength: 2048 }).privateKey;
    expect(() => signSums(Buffer.from("x"), rsa, KEY)).toThrow("not Ed25519");
  });
});

describe("main", () => {
  it("signs SHA256SUMS into an absent out file, and refuses to write through an existing one", async () => {
    dir = await mkdtemp(join(tmpdir(), "release-sign-"));
    const { privateKey } = generateKeyPairSync("ed25519");
    const pem = privateKey.export({ format: "pem", type: "pkcs8" }).toString();
    const sums = join(dir, "SHA256SUMS");
    const out = join(dir, "SHA256SUMS.sig");
    await writeFile(sums, "a  b\n");
    const argv = ["--sums", sums, "--out", out, "--expect-key", rawPublicKey(privateKey)];
    expect(await main(argv, { RELEASE_SIGNING_KEY: pem })).toBe(0);
    const signature = Buffer.from((await readFile(out, "utf8")).trim(), "base64");
    expect(
      verify(null, signedMessage(Buffer.from("a  b\n")), createPublicKey(privateKey), signature),
    ).toBe(true);
    await expect(main(argv, { RELEASE_SIGNING_KEY: pem })).rejects.toThrow("EEXIST");
  });

  it("exits 1 without a key or with another key, 2 on a refused call, and writes nothing", async () => {
    dir = await mkdtemp(join(tmpdir(), "release-sign-"));
    const sums = join(dir, "SHA256SUMS");
    const out = join(dir, "SHA256SUMS.sig");
    await writeFile(sums, "a  b\n");
    const argv = ["--sums", sums, "--out", out, "--expect-key", KEY];
    const other = generateKeyPairSync("ed25519").privateKey.export({
      format: "pem",
      type: "pkcs8",
    });
    expect(await main(argv, {})).toBe(1);
    expect(await main(argv, { RELEASE_SIGNING_KEY: "not a pem" })).toBe(1);
    expect(await main(argv, { RELEASE_SIGNING_KEY: other.toString() })).toBe(1);
    expect(await main(["--sums", "x"], {})).toBe(2);
    expect(await readdir(dir)).toEqual(["SHA256SUMS"]);
  });
});

type Step = { name?: string; run?: string; env?: Record<string, unknown> };

describe("the workflows", () => {
  it("hold the release signing key only in steps that run the copy of this script checked against its sha256, and the release signs", async () => {
    const signers: string[] = [];
    const sha256 = createHash("sha256")
      .update(await readFile(join(ROOT, "scripts/release-sign.ts")))
      .digest("hex");
    const folder = join(ROOT, ".github/workflows");
    for (const file of (await readdir(folder)).filter((name) => name.endsWith(".yml"))) {
      const workflow = Bun.YAML.parse(await readFile(join(folder, file), "utf8")) as {
        jobs?: Record<string, { steps?: Step[] }>;
      };
      for (const [job, def] of Object.entries(workflow.jobs ?? {})) {
        for (const [index, step] of (def.steps ?? []).entries()) {
          const where = `${file}: job "${job}", step "${step.name ?? index}"`;
          const run = step.run ?? "";
          const holdsKey = JSON.stringify(step.env ?? {}).includes("RELEASE_SIGNING_KEY");
          const runsSigner = run.includes("release-sign.ts");
          expect({ holdsKey, where }).toEqual({ holdsKey: runsSigner, where });
          if (!holdsKey) {
            continue;
          }
          signers.push(where);
          expect({ checks: run.includes(`echo "${sha256}  $t/release-sign.ts"`), where }).toEqual({
            checks: true,
            where,
          });
          expect({ isolated: run.includes("env -i ") && run.includes('cd "$t"'), where }).toEqual({
            isolated: true,
            where,
          });
        }
      }
    }
    expect(signers).toEqual(['release.yml: job "macos", step "sign SHA256SUMS"']);
  });
});

/**
 * `bun scripts/release-sign.ts --sums <absolute path> --out <absolute path> --expect-key <base64url public key>`:
 * signs the release's final SHA256SUMS with the Ed25519 private key in the environment variable RELEASE_SIGNING_KEY
 * (a PKCS#8 PEM), and writes the signature to <out> (`SHA256SUMS.sig`), which must not exist yet.
 *
 * The signature covers `overlord release SHA256SUMS v1\n` followed by the exact bytes of SHA256SUMS; the file holds
 * its 64 bytes in standard base64 and a newline. A node verifies it against the key its binary pins
 * (`crates/overlord/src/upgrade/signature.rs`) before it trusts a line of SHA256SUMS. --expect-key is that pinned key
 * (raw 32 bytes, base64url without padding): a secret holding another key is refused before anything is written, so
 * a release never ships a signature its nodes refuse.
 *
 * The release workflow's signing step alone holds the key: it runs a copy of this script checked against the sha256
 * the step pins, with nothing else in its environment, from a temporary directory (AGENTS.md "CI");
 * release-sign.test.ts holds the workflow to that. Exit 2: a refused call; exit 1: the key is missing, unreadable, or
 * not the expected one.
 */
import { createPrivateKey, createPublicKey, type KeyObject, sign, verify } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { isAbsolute } from "node:path";
import process from "node:process";

/** A call the script refuses before it reads the key. */
export class UsageError extends Error {}
/** The key is missing, unreadable, or another one than the release's. */
export class KeyError extends Error {}

/** The domain-separation prefix of the signed message; the verifier's `SIGNED_PREFIX`. */
export const SIGNED_PREFIX = "overlord release SHA256SUMS v1\n";

export type SignRequest = {
  readonly sums: string;
  readonly out: string;
  readonly expectKey: string;
};

const USAGE =
  "usage: release-sign.ts --sums <absolute path> --out <absolute path> --expect-key <base64url public key>";
const FLAGS = ["--sums", "--out", "--expect-key"];

/** The signing `argv` asks for; throws a UsageError naming the first problem. */
export function parseSign(argv: readonly string[]): SignRequest {
  const values = new Map<string, string>();
  for (let index = 0; index < argv.length; index += 2) {
    const flag = argv[index] ?? "";
    const value = argv[index + 1];
    if (!FLAGS.includes(flag) || value === undefined) {
      throw new UsageError(`unexpected ${JSON.stringify(flag)}: ${USAGE}`);
    }
    if (values.has(flag)) {
      throw new UsageError(`${flag} given twice: ${USAGE}`);
    }
    values.set(flag, value);
  }
  const sums = values.get("--sums") ?? "";
  const out = values.get("--out") ?? "";
  const expectKey = values.get("--expect-key") ?? "";
  // The step runs from a temporary directory, never the workspace: a relative path would name nothing there.
  for (const [flag, path] of [
    ["--sums", sums],
    ["--out", out],
  ] as const) {
    if (!isAbsolute(path)) {
      throw new UsageError(`${flag} ${JSON.stringify(path)} is not an absolute path: ${USAGE}`);
    }
  }
  if (!/^[A-Za-z0-9_-]{43}$/u.test(expectKey)) {
    throw new UsageError(
      `--expect-key ${JSON.stringify(expectKey)} is not a base64url Ed25519 public key: ${USAGE}`,
    );
  }
  return { expectKey, out, sums };
}

/** The raw 32-byte public key of an Ed25519 `key`, base64url without padding. */
export function rawPublicKey(key: KeyObject): string {
  const jwk = createPublicKey(key).export({ format: "jwk" });
  return String(jwk.x);
}

/** The signed message for `sums`: the prefix, then its bytes unchanged. */
export function signedMessage(sums: Uint8Array): Buffer {
  return Buffer.concat([Buffer.from(SIGNED_PREFIX, "utf8"), sums]);
}

/** The contents of `SHA256SUMS.sig` for `sums` signed with `key`, refused unless `key` is the `expectKey` one. */
export function signSums(sums: Uint8Array, key: KeyObject, expectKey: string): string {
  if (key.asymmetricKeyType !== "ed25519") {
    throw new KeyError(
      `RELEASE_SIGNING_KEY is a ${String(key.asymmetricKeyType)} key, not Ed25519`,
    );
  }
  const got = rawPublicKey(key);
  if (got !== expectKey) {
    throw new KeyError(
      `RELEASE_SIGNING_KEY's public key is ${got}, the binary pins ${expectKey}: set the release key in the environment`,
    );
  }
  const message = signedMessage(sums);
  const signature = sign(null, message, key);
  if (!verify(null, message, createPublicKey(key), signature)) {
    throw new KeyError("the signature does not verify against its own key");
  }
  return `${signature.toString("base64")}\n`;
}

export async function main(
  argv: readonly string[],
  env: Readonly<Record<string, string | undefined>>,
): Promise<number> {
  try {
    const request = parseSign(argv);
    const pem = env["RELEASE_SIGNING_KEY"] ?? "";
    if (pem.trim() === "") {
      throw new KeyError(
        "RELEASE_SIGNING_KEY is empty: the release environment's RELEASE_SIGNING_KEY secret",
      );
    }
    let key: KeyObject;
    try {
      key = createPrivateKey({ format: "pem", key: pem });
    } catch (cause) {
      throw new KeyError("RELEASE_SIGNING_KEY is not a PEM private key", { cause });
    }
    const sums = await readFile(request.sums);
    const text = signSums(sums, key, request.expectKey);
    await writeFile(request.out, text, { flag: "wx" });
    process.stdout.write(`signed ${request.sums} with ${request.expectKey}: ${request.out}\n`);
    return 0;
  } catch (error) {
    if (error instanceof UsageError) {
      process.stderr.write(`release-sign.ts: ${error.message}\n`);
      return 2;
    }
    if (error instanceof KeyError) {
      process.stderr.write(`release-sign.ts: ${error.message}\n`);
      return 1;
    }
    throw error;
  }
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2), process.env));
}

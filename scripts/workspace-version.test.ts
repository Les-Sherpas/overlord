import { expect, test as it } from "bun:test";
import { join } from "node:path";

const root = join(import.meta.dir, "..");

type CargoLock = { package: { name: string; source?: string }[] };
type CrateManifest = { package: { name: string; version: unknown } };

// A release bumps `[workspace.package] version` and, in Cargo.lock, every package without a `source`
// (release-please-config.json, scripts/release/bump.py). That holds only while those packages are exactly the
// workspace crates and each inherits the workspace version; otherwise the lock and the manifests disagree and every
// `cargo --locked` of the release fails.
it("every Cargo.lock path package is a workspace crate inheriting the workspace version, which a release bumps", async () => {
  const config = await Bun.file(join(root, "release-please-config.json")).json();
  const lockEntry = config.packages["."]["extra-files"].find(
    (file: { path: string }) => file.path === "Cargo.lock",
  );
  expect(lockEntry.jsonpath).toBe("$.package[?(!@.source)].version");

  const lock = Bun.TOML.parse(await Bun.file(join(root, "Cargo.lock")).text()) as CargoLock;
  const pathPackages = lock.package
    .filter((pkg) => pkg.source === undefined)
    .map((pkg) => pkg.name);

  const crates = new Map<string, unknown>();
  for await (const manifest of new Bun.Glob("crates/*/Cargo.toml").scan({ cwd: root })) {
    const crate = Bun.TOML.parse(await Bun.file(join(root, manifest)).text()) as CrateManifest;
    crates.set(crate.package.name, crate.package.version);
  }

  expect(pathPackages.sort()).toEqual([...crates.keys()].sort());
  for (const [name, version] of crates) {
    expect({ name, version }).toEqual({ name, version: { workspace: true } });
  }
});

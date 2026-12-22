import { describe, expect, test as it } from "bun:test";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { platform, tmpdir } from "node:os";
import { join } from "node:path";

// The worker uses GNU mv -T on its supported Linux hosts. The apt stub only reads
// the synthetic configuration; it never consults this machine's APT or the network.
const unsupportedHost = platform() !== "linux";

function upgrade(list: string, sources: string) {
  const root = mkdtempSync(join(tmpdir(), "overlord-upgrade-test-"));
  try {
    const bin = join(root, "bin");
    const config = join(root, "sources");
    const queue = join(root, "queue");
    for (const dir of [bin, config, queue]) {
      mkdirSync(dir);
    }
    writeFileSync(join(queue, "request"), "1.2.3\n");
    writeFileSync(join(config, "local.list"), list);
    writeFileSync(join(config, "local.sources"), sources);
    writeFileSync(
      join(bin, "apt-get"),
      `#!/bin/bash
set -eu
source_list=
for arg in "$@"; do
  case $arg in
    Dir::Etc::SourceList=*) source_list=\${arg#*=} ;;
    Dir::Etc::SourceParts=*) parts=\${arg#*=} ;;
    update|install) operation=$arg ;;
  esac
done
if [ "$source_list" != /dev/null ]; then
  printf '%s must disable the primary APT sources list\\n' "$operation" >&2
  exit 1
fi
printf '%s\\n' "$operation"
for f in "$parts"/*; do cat "$f"; done
`,
      { mode: 0o755 },
    );
    const { status, stdout, stderr, error } = spawnSync(
      "bash",
      [join(import.meta.dir, "../packaging/linux/overlord-upgrade.sh")],
      {
        env: {
          PATH: `${bin}:/usr/bin:/bin`,
          TMPDIR: root,
          OVERLORD_UPGRADE_DIR: root,
          OVERLORD_UPGRADE_SOURCES: config,
        },
        encoding: "utf8",
        timeout: 5000,
      },
    );
    if (error) {
      throw error;
    }
    return { status, stdout, stderr };
  } finally {
    rmSync(root, { force: true, recursive: true });
  }
}

describe.skipIf(unsupportedHost)("APT upgrade source selection", () => {
  it("forwards only Sherpas URI fields to both APT operations", () => {
    const list = `deb https://mirror.example/debian stable main # mirrored alongside apt.sherpas.com
  deb [arch=amd64 signed-by=/usr/share/keyrings/sherpas.asc] https://apt.sherpas.com/ overlord main
`;
    const sources = `# Migrated from apt.sherpas.com
Types: deb
URIs: https://mirror.example/debian
Suites: stable
Components: main

Types: deb
URIs: https://mirror.example/other
 https://apt.sherpas.com/
Suites: overlord
Components: main
Signed-By: /usr/share/keyrings/sherpas.asc
`;
    const { status, stdout, stderr } = upgrade(list, sources);
    expect(stderr).toBe("");
    expect(status).toBe(0);
    expect(stdout).not.toContain("mirror.example");
    for (const op of ["update", "install"]) {
      expect(stdout).toContain(
        `\n${op}\n  deb [arch=amd64 signed-by=/usr/share/keyrings/sherpas.asc] https://apt.sherpas.com/ overlord main\nTypes: deb\nSuites: overlord\nComponents: main\nSigned-By: /usr/share/keyrings/sherpas.asc\nURIs: https://apt.sherpas.com/\n`,
      );
    }
  });

  it("refuses a configuration without a Sherpas URI", () => {
    const { status, stdout } = upgrade(
      "deb https://mirror.example/debian stable main # apt.sherpas.com was removed\n",
      "Types: deb\nURIs: https://mirror.example/debian\nSuites: stable\nComponents: main\n",
    );
    expect(status).toBe(4);
    expect(stdout).toContain("no source in");
    expect(stdout.split("\n")).not.toContain("update");
    expect(stdout.split("\n")).not.toContain("install");
  });
});

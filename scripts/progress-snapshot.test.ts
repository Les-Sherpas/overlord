import { Database } from "bun:sqlite";
import { expect, test as it } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const JUSTFILE = join(import.meta.dir, "../justfile");

function executable(path: string, body: string): void {
  writeFileSync(path, `#!/bin/sh\n${body}\n`, { mode: 0o700 });
}

it("progress extraction includes a commit held in the live database's WAL", () => {
  const root = mkdtempSync(join(tmpdir(), "progress snapshot 'test'-"));
  try {
    const state = "live state 'test'";
    const bin = join(root, "bin");
    const examples = join(root, "target/debug/examples");
    mkdirSync(join(root, state));
    mkdirSync(bin);
    mkdirSync(examples, { recursive: true });
    // Exercise the recipe and SQLite CLI, without building Rust or running the report generators.
    executable(join(bin, "cargo"), "exit 0");
    executable(join(bin, "bun"), "exit 0");
    const readRows = `sqlite3 "$1" 'SELECT message FROM entries ORDER BY rowid'`;
    executable(join(examples, "progress_extract"), `exec ${readRows}`);
    executable(
      join(examples, "progress_fixtures"),
      `mkdir -p "$3" && ${readRows} > "$3/fixtures.json"`,
    );
    using writer = new Database(join(root, state, "state.db"));
    writer.exec(`
      PRAGMA journal_mode = WAL;
      PRAGMA wal_autocheckpoint = 0;
      CREATE TABLE entries (message TEXT);
      INSERT INTO entries VALUES ('checkpointed');
      PRAGMA wal_checkpoint(TRUNCATE);
      INSERT INTO entries VALUES ('committed in WAL');
    `);
    const run = Bun.spawnSync(
      ["just", "--justfile", JUSTFILE, "--working-directory", root, "progress-extract"],
      { env: { HOME: root, OVERLORD_STATE_DIR: state, PATH: `${bin}:${Bun.env["PATH"]}` } },
    );
    expect({ code: run.exitCode, error: run.stderr.toString() }).toEqual({ code: 0, error: "" });
    const rows = "checkpointed\ncommitted in WAL\n";
    expect(readFileSync(join(root, "target/progress-calibration/extraction.json"), "utf8")).toBe(
      rows,
    );
    expect(readFileSync(join(root, "target/progress-calibration/fixtures.json"), "utf8")).toBe(
      rows,
    );
  } finally {
    rmSync(root, { force: true, recursive: true });
  }
});

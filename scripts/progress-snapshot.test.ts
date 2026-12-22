import { Database } from "bun:sqlite";
import { expect, test as it } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const JUSTFILE = join(import.meta.dir, "../justfile");

function executable(path: string, body: string): void {
  writeFileSync(path, `#!/bin/sh\n${body}\n`, { mode: 0o700 });
}

it("both progress extractors use the WAL-inclusive backup without changing live state", () => {
  const root = mkdtempSync(join(tmpdir(), "progress snapshot 'test'-"));
  try {
    const state = "live state 'test'";
    const bin = join(root, "bin");
    const examples = join(root, "target/debug/examples");
    mkdirSync(join(root, state));
    mkdirSync(bin);
    mkdirSync(examples, { recursive: true });
    // The recipe builds after the real backup. Commit another live row at that boundary.
    executable(
      join(bin, "cargo"),
      `exec sqlite3 -batch -bail "$OVERLORD_STATE_DIR/state.db" "INSERT INTO entries VALUES ('after backup')"`,
    );
    executable(join(bin, "bun"), "exit 0");
    const readRows = `sqlite3 -batch -bail "$1" 'SELECT message FROM entries ORDER BY rowid'`;
    executable(join(examples, "progress_extract"), `exec ${readRows}`);
    executable(
      join(examples, "progress_fixtures"),
      `mkdir -p "$3" &&
        ${readRows} > "$3/fixtures.json" &&
        exec sqlite3 -batch -bail "$1" "INSERT INTO entries VALUES ('fixture migration')"`,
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
    expect(writer.query("SELECT message FROM entries ORDER BY rowid").values()).toEqual([
      ["checkpointed"],
      ["committed in WAL"],
      ["after backup"],
    ]);
  } finally {
    rmSync(root, { force: true, recursive: true });
  }
});

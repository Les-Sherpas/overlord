// @vitest-environment node
/// <reference types="node" />
import { readFileSync } from "node:fs";
import { LAVISH_TYPES } from "@overlord/core/artifacts/lavishProtocol";
import { describe, expect, it } from "vitest";

const root = new URL("../../", import.meta.url);

/** The pinned lavish-axi version: `packaging/pins.lock`'s `npm lavish-axi` row. */
function pinned(): string {
  const pins = readFileSync(new URL("packaging/pins.lock", root), "utf8");
  const version = /^npm lavish-axi (\S+) /mu.exec(pins)?.[1];
  if (version === undefined) {
    throw new Error("packaging/pins.lock has no `npm lavish-axi` row");
  }
  return version;
}

/** The pinned SDK's message types as recorded (`crates/overlord/tests/fixtures/lavish/<version>/`), or null when none is. */
function recorded(version: string): readonly string[] | null {
  try {
    const path = `crates/overlord/tests/fixtures/lavish/${version}/sdk-message-types.json`;
    return JSON.parse(readFileSync(new URL(path, root), "utf8")) as string[];
  } catch {
    return null;
  }
}

describe("the browser's lavish protocol against the pinned SDK", () => {
  it("handles and sends only message types the pinned SDK's recorded list holds", () => {
    const version = pinned();
    const list = recorded(version);
    expect(
      list,
      `no recorded sdk-message-types.json for lavish-axi ${version}: run just lavish-record`,
    ).not.toBeNull();
    const missing = LAVISH_TYPES.filter((type) => !(list ?? []).includes(type));
    expect(missing, `lavish-axi ${version}'s SDK no longer names these`).toEqual([]);
  });

  it("names every lavish type it handles in LAVISH_TYPES", () => {
    expect([...LAVISH_TYPES].toSorted()).toEqual([
      "lavish:annotationMode",
      "lavish:documentMeta",
      "lavish:queuePrompt",
      "lavish:restoreScroll",
      "lavish:revealElement",
      "lavish:scroll",
      "lavish:sendQueuedPrompts",
      "lavish:setAnnotationMode",
    ]);
  });
});

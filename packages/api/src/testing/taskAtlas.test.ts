import { describe, expect, expectTypeOf, it } from "vitest";
import type { AtlasResponse } from "../client/types.gen";
import { zAtlasCiRef, zAtlasResponse, zGetApiTasksAtlasQuery, zTaskLink } from "../client/zod.gen";
import fixture from "./fixtures/task-atlas.json";

type Snapshot = Extract<AtlasResponse, { kind: "snapshot" }>;

type Sample = { kind: "response"; body: unknown } | { kind: "transport_unavailable" };
type Binding = Snapshot["relationships"][number]["bindings"][number];
type CiPhase = NonNullable<Binding["ci_refs"]>[number]["phase"];
type OwnerReader = {
  workspace: string;
  id: string;
  slug: string;
  closed: string | null;
  links: readonly unknown[];
};

type OwnerRead = { receipt: number; value: OwnerReader };
type OwnerSample = {
  /** Snapshot already accepted when this Atlas request was sent. */
  captured: OwnerRead;
  current: OwnerRead;
};
function sameRead(value: OwnerReader): OwnerSample {
  const read = { receipt: 1, value };
  return { captured: read, current: read };
}

// Contract harness only. An older daemon/unknown payload and a failed transport are not snapshots. A client may retain
// separate same-scope state as stale after a retryable failure, but nothing on this wire is stale or historical data.
function result(sample: Sample): AtlasResponse["kind"] | "unsupported" | "transport_unavailable" {
  if (sample.kind === "transport_unavailable") return sample.kind;
  const parsed = zAtlasResponse.safeParse(sample.body);
  if (!parsed.success) return "unsupported";
  const current = parsed.data;
  switch (current.kind) {
    case "snapshot":
      return current.kind;
    case "over_limit":
      return current.kind;
    default: {
      const unhandled: never = current;
      throw new Error(`Unhandled Atlas variant: ${String(unhandled)}`);
    }
  }
}

function snapshot(body: unknown): Snapshot {
  const parsed = zAtlasResponse.parse(body);
  if (parsed.kind !== "snapshot") throw new Error("Expected a fresh Atlas snapshot");
  // As in the Snapshot fixture, Zod's inferred type permits explicit `undefined` for omitted optional fields.
  return parsed as Snapshot;
}

function checksOf(workspace: string, binding: Binding, phase: CiPhase, ownerRead: OwnerSample) {
  // Never reuse an earlier Atlas ref with a reader accepted after that Atlas request began,
  // even when the new reader reports the same SHA.
  if (ownerRead.captured.receipt !== ownerRead.current.receipt) return undefined;
  const sample = ownerRead.captured.value;
  const owner = binding.provenance?.owner;
  const ref = binding.ci_refs?.find((one) => one.phase === phase);
  if (
    !ref ||
    owner?.kind !== "task" ||
    owner.workspace !== workspace ||
    sample.workspace !== workspace ||
    sample.id !== ref.owner_display_id ||
    sample.id !== owner.display_id ||
    sample.slug !== owner.id ||
    sample.closed !== null
  ) {
    return undefined;
  }
  const link = sample.links
    .map((one) => zTaskLink.parse(one))
    .find((one) => one.link === ref.link_id);
  if (!link || link.url !== binding.provenance?.url) return undefined;
  const checks =
    ref.phase === "branch"
      ? link.checks
      : link.trunk.find(
          (one) =>
            one.kind === "main" &&
            one.sha === ref.sha &&
            typeof one.sample_key === "string" &&
            one.sample_key.length > 0 &&
            one.sample_key === ref.sample_key,
        )?.checks;
  return checks?.head === ref.sha ? checks : undefined;
}

function sharedMerge(snap: Snapshot): Binding {
  const one = snap.relationships
    .flatMap((pair) => pair.bindings)
    .find((binding) => binding.condition?.case === "catalog_pr_merged");
  if (!one) throw new Error("Missing shared catalog merge");
  return one;
}

function direct(snap: Snapshot, prerequisite: string): string[] {
  return snap.relationships
    .filter((pair) => pair.prerequisite === prerequisite)
    .map((pair) => snap.tasks.find((task) => task.task_key === pair.waiter)?.slug ?? "missing task")
    .sort();
}

describe("generated Dependency Atlas contract", () => {
  it("matches the route's Unicode character cap in the generated validator", () => {
    expect(zGetApiTasksAtlasQuery.safeParse({ project: "🪴".repeat(1024) }).success).toBe(true);
    expect(zGetApiTasksAtlasQuery.safeParse({ project: "🪴".repeat(1025) }).success).toBe(false);
    expect(zGetApiTasksAtlasQuery.safeParse({ project: "/test\u0000workspace" }).success).toBe(
      false,
    );
  });

  it("keeps exact shared B evidence as each individual waiter settles", () => {
    const shared = snapshot(fixture.shared);
    const source = shared.blockages.find((one) => one.case === "catalog_pr_merged");
    const release = shared.blockages.find((one) => one.case === "release_tag");
    if (!source || !release) throw new Error("Missing invented PR or release condition");
    expect(direct(shared, source.blockage_key)).toEqual(["a", "b"]);
    const bindings = shared.relationships
      .filter((pair) => pair.prerequisite === source.blockage_key)
      .flatMap((pair) => pair.bindings);
    expect(bindings.map((b) => b.read_ref?.id).sort()).toEqual(["B241", "B242"]);
    expect(bindings.map((b) => b.read_ref?.workspace)).toEqual([
      shared.workspace,
      shared.workspace,
    ]);
    expect(new Set(bindings.map((b) => b.binding_key)).size).toBe(2);
    expect(direct(snapshot(fixture.one_remaining), source.blockage_key)).toEqual(["b"]);
    const settled = snapshot(fixture.both_cleared);
    expect(settled.blockages.map((one) => one.blockage_key)).toEqual([release.blockage_key]);
    expect(direct(settled, release.blockage_key)).toEqual(["b"]);
    const b = settled.tasks.find((one) => one.slug === "b");
    if (!b) throw new Error("Missing release waiter");
    expect(direct(settled, b.task_key)).toEqual(["c"]);
  });

  it("does not turn task provenance or transitive reach into a direct wait", () => {
    const ownerOnly = snapshot(fixture.owner_only);
    const onlySource = ownerOnly.blockages[0];
    if (!onlySource) throw new Error("Missing PR condition");
    expect(direct(ownerOnly, onlySource.blockage_key)).toEqual(["b"]);
    expect(ownerOnly.relationships[0]?.bindings[0]?.provenance?.owner).toEqual({
      kind: "task",
      id: "a",
      display_id: ownerOnly.tasks.find((one) => one.slug === "a")?.display_id,
      workspace: ownerOnly.workspace,
    });
    const chain = snapshot(fixture.chain);
    const a = chain.tasks.find((one) => one.slug === "a");
    if (!a) throw new Error("Missing PR owner");
    expect(direct(chain, onlySource.blockage_key)).toEqual(["a"]);
    expect(direct(chain, a.task_key)).toEqual(["b"]);
  });

  it("opens only the exact owner reader's CI phase, link and head", () => {
    expectTypeOf<CiPhase>().toEqualTypeOf<"branch" | "main">();
    const branchSnapshot = snapshot(fixture.shared);
    const branchRef = sharedMerge(branchSnapshot);
    const mainSnapshot = snapshot(fixture.main_while_waiting);
    const mainRef = sharedMerge(mainSnapshot);
    expect(branchRef.ci_refs?.map((ref) => ref.phase)).toEqual(["branch"]);
    expect(mainRef.ci_refs?.map((ref) => ref.phase)).toEqual(["main"]);
    const branch = checksOf(
      branchSnapshot.workspace,
      branchRef,
      "branch",
      sameRead(fixture.branch_reader),
    );
    const main = checksOf(mainSnapshot.workspace, mainRef, "main", sameRead(fixture.main_reader));
    expect(branch).toMatchObject({ pass: 4, pending: 3 });
    expect(main).toMatchObject({ pass: 0, pending: 1 });
    expect(branch?.runs.find((r) => r.state === "running")?.usual).toBeNull();
    expect(main?.runs.find((r) => r.state === "running")?.usual).toBeNull();

    const legacy = fixture.main_legacy_reader.links[0]?.trunk.find((run) => run.kind === "main");
    expect(legacy?.sha).toBe(fixture.main_reader.links[0]?.merge_sha);
    expect(legacy?.checks.fail).toHaveLength(1);
    expect(
      checksOf(mainSnapshot.workspace, mainRef, "main", sameRead(fixture.main_legacy_reader)),
    ).toBeUndefined();
    for (const sample_key of [null, "", "0123456789abcdef0123456789abcdef"]) {
      const wrongProof = {
        ...fixture.main_reader,
        links: fixture.main_reader.links.map((link) => ({
          ...link,
          trunk: link.trunk.map((one) => (one.kind === "main" ? { ...one, sample_key } : one)),
        })),
      };
      expect(
        checksOf(mainSnapshot.workspace, mainRef, "main", sameRead(wrongProof)),
        `owner's Main sample key: ${JSON.stringify(sample_key)}`,
      ).toBeUndefined();
    }

    const stale = structuredClone(fixture.branch_reader);
    for (const link of stale.links) link.checks.head = "cccccccccccccccccccccccccccccccccccccccc";
    expect(
      checksOf(branchSnapshot.workspace, branchRef, "branch", sameRead(stale)),
    ).toBeUndefined();
    expect(
      checksOf(mainSnapshot.workspace, mainRef, "main", sameRead(fixture.branch_reader)),
    ).toBeUndefined();
    expect(
      checksOf(
        branchSnapshot.workspace,
        branchRef,
        "branch",
        sameRead({
          ...fixture.branch_reader,
          id: "T-synthetic-other",
        }),
      ),
    ).toBeUndefined();
    expect(
      checksOf(
        branchSnapshot.workspace,
        branchRef,
        "branch",
        sameRead({
          ...fixture.branch_reader,
          workspace: "/synthetic/other",
        }),
      ),
    ).toBeUndefined();
  });

  it.each([{}, { sample_key: null }, { sample_key: "" }])(
    "rejects a Main ref with proof fields %j",
    (proof) => {
      expect(
        zAtlasCiRef.safeParse({
          phase: "main",
          owner_display_id: "T-synthetic-owner",
          link_id: 1,
          sha: "b".repeat(40),
          ...proof,
        }).success,
      ).toBe(false);
    },
  );

  it("does not reuse Branch or Main refs with a newer owner receipt, even at the same SHA", () => {
    for (const [phase, wire, reader] of [
      ["branch", fixture.shared, fixture.branch_reader],
      ["main", fixture.main_while_waiting, fixture.main_reader],
    ] as const) {
      const current = snapshot(wire);
      expect(
        checksOf(current.workspace, sharedMerge(current), phase, {
          captured: { receipt: 1, value: reader },
          current: { receipt: 2, value: reader },
        }),
      ).toBeUndefined();
    }
  });

  it("requires both the Main observation and its check head to match the Atlas ref", () => {
    const current = snapshot(fixture.main_while_waiting);
    const binding = sharedMerge(current);
    const wrongSha = "dddddddddddddddddddddddddddddddddddddddd";
    const reader = structuredClone(fixture.main_reader);
    const observation = reader.links
      .flatMap((link) => link.trunk)
      .find((one) => one.kind === "main");
    if (!observation) throw new Error("Missing invented Main observation");
    const sha = observation.sha;
    observation.sha = wrongSha;
    expect(checksOf(current.workspace, binding, "main", sameRead(reader))).toBeUndefined();
    observation.sha = sha;
    observation.checks.head = wrongSha;
    expect(checksOf(current.workspace, binding, "main", sameRead(reader))).toBeUndefined();
  });

  it("does not change Atlas when the legacy owner reader gains Queue checks, and rejects a Queue ref", () => {
    const current = snapshot(fixture.queue_while_waiting);
    expect(current).toEqual(snapshot(fixture.shared));

    const ref = sharedMerge(current).ci_refs?.[0];
    if (!ref) throw new Error("Missing invented Branch ref");
    Object.assign(ref, { phase: "queue" });
    expect(zAtlasResponse.safeParse(current).success).toBe(false);
  });

  it("preserves diagnostics and typed reader refs, rejecting unrecognized or invalid evidence", () => {
    const partial = snapshot(fixture.partial);
    expect(partial.coverage).toBe("partial");
    expect(partial.cycles).toHaveLength(1);
    expect(partial.relationships.some((pair) => pair.quarantined)).toBe(true);
    expect(partial.annotations.some((note) => note.reason === "unavailable_hold")).toBe(true);
    const pending = partial.tasks.find((task) => task.slug === "queue");
    expect(partial.lanes.flatMap((lane) => lane.pending)).toContain(pending?.task_key);
    const question = partial.relationships
      .flatMap((pair) => pair.bindings)
      .find((binding) => binding.read_ref?.kind === "question");
    expect(question?.read_ref?.id).toBeTypeOf("number");

    const badRef = structuredClone(partial);
    for (const pair of badRef.relationships) {
      for (const binding of pair.bindings) {
        if (binding.read_ref?.kind === "question") Object.assign(binding.read_ref, { id: "Q1" });
      }
    }
    expect(zAtlasResponse.safeParse(badRef).success).toBe(false);
    const badCase = structuredClone(fixture.shared);
    Object.assign(badCase.blockages[0] ?? {}, { case: "invented_future_case" });
    expect(zAtlasResponse.safeParse(badCase).success).toBe(false);
  });

  it("switches on both wire variants without treating failure or stale data as a sample", () => {
    expectTypeOf<AtlasResponse["kind"]>().toEqualTypeOf<"snapshot" | "over_limit">();
    expect(result({ kind: "response", body: fixture.shared })).toBe("snapshot");
    expect(result({ kind: "response", body: fixture.over_limit })).toBe("over_limit");
    expect(zAtlasResponse.parse(fixture.over_limit)).toEqual({
      kind: "over_limit",
      workspace: fixture.over_limit.workspace,
      as_of: fixture.over_limit.as_of,
    });
    expect(result({ kind: "transport_unavailable" })).toBe("transport_unavailable");
    for (const body of [
      { error: "Atlas sample unavailable" },
      { table: { tickets: [] } },
      { ...fixture.shared, kind: "stale" },
      { ...fixture.shared, kind: "future_version" },
    ]) {
      expect(result({ kind: "response", body })).toBe("unsupported");
    }
  });
});

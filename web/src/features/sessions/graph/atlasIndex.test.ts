import type { Snapshot } from "@overlord/api/client/types.gen";
import { zAtlasResponse } from "@overlord/api/client/zod.gen";
import snapshotFixture from "@overlord/api/testing/fixtures/snapshot.json";
import fixture from "@overlord/api/testing/fixtures/task-atlas.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { describe, expect, it } from "vitest";
import {
  type AtlasRelationship,
  type AtlasSnapshot,
  atlasChecks,
  atlasIndex,
  atlasStartGates,
  atlasTrace,
} from "./atlasIndex";

function wire(body: unknown): AtlasSnapshot {
  const sample = zAtlasResponse.parse(body);
  if (sample.kind !== "snapshot") throw new Error("Expected a fixture snapshot");
  // The generated validator permits explicit undefined for omitted optional fields.
  return sample as AtlasSnapshot;
}

function required<T>(value: T | undefined, what: string): T {
  if (value === undefined) throw new Error(`Missing fixture ${what}`);
  return value;
}

function taskKey(sample: AtlasSnapshot, slug: string): string {
  return required(
    sample.tasks.find((task) => task.slug === slug),
    slug,
  ).task_key;
}

function mergeKey(sample: AtlasSnapshot): string {
  return required(
    sample.blockages.find((one) => one.case === "catalog_pr_merged"),
    "merge condition",
  ).blockage_key;
}

function mergeBinding(sample: AtlasSnapshot): AtlasRelationship["bindings"][number] {
  return required(
    sample.relationships
      .flatMap((one) => one.bindings)
      .find((one) => one.condition?.case === "catalog_pr_merged"),
    "merge binding",
  );
}

function graph(parts: Partial<AtlasSnapshot>): AtlasSnapshot {
  const { workspace, vocab, as_of, topology_revision } = wire(fixture.shared);
  return {
    kind: "snapshot",
    workspace,
    vocab,
    as_of,
    topology_revision,
    coverage: "complete",
    tasks: [],
    blockages: [],
    lanes: [],
    relationships: [],
    annotations: [],
    cycles: [],
    ...parts,
  };
}

function task(key: string, project_key: string | null = null): AtlasSnapshot["tasks"][number] {
  return { task_key: key, slug: key, safe_title: key, project_key };
}

function edge(
  prerequisite: string,
  waiter: string,
  kind: AtlasRelationship["bindings"][number]["kind"] = "task_dependency",
): AtlasRelationship {
  return {
    prerequisite,
    waiter,
    bindings: [{ binding_key: `${prerequisite}/${waiter}`, kind, phase: "waiting" }],
    quarantined: false,
  };
}

function readerSnapshot(reader: {
  workspace: string;
  id: string;
  slug: string;
  closed: string | null;
  links: readonly unknown[];
}): Snapshot {
  const base = snapshotOf(snapshotFixture);
  const { workspace, ...owner } = reader;
  return snapshotOf({
    ...base,
    table: {
      ...base.table,
      workspace: { ...base.table.workspace, key: workspace },
      subjects: [{ ...required(base.table.subjects[0], "owner row"), ...owner }],
    },
  });
}

describe("Atlas causal projection", () => {
  it("retains every binding without duplicating reach or following a sibling branch backwards", () => {
    const sample = wire(fixture.shared);
    const source = mergeKey(sample);
    const a = taskKey(sample, "a");
    const b = taskKey(sample, "b");
    const c = taskKey(sample, "c");
    const release = required(
      sample.blockages.find((one) => one.case === "release_tag"),
      "release tag",
    ).blockage_key;
    const pair = required(
      sample.relationships.find((one) => one.prerequisite === source && one.waiter === b),
      "merge hold on B",
    );
    pair.bindings.push({
      ...required(pair.bindings[0], "first B hold"),
      binding_key: "synthetic-second-b-hold",
      read_ref: { kind: "blocker", id: "B999", workspace: sample.workspace },
    });

    const index = atlasIndex(sample);
    const fromSource = atlasTrace(index, source);
    expect(fromSource.direct).toEqual(new Set([a, b]));
    expect(fromSource.downstream).toEqual(new Set([a, b, c]));
    expect(index.regions.map(({ projects }) => projects)).toEqual([["downstream", "launch"]]);

    const fromB = atlasTrace(index, b);
    expect(fromB.upstream).toEqual(new Set([source, release]));
    expect(fromB.downstream).toEqual(new Set([c]));
    expect(fromB.relationships).not.toContainEqual(expect.objectContaining({ waiter: a }));
    expect(
      fromB.relationships.find((one) => one === pair)?.bindings.map((one) => one.read_ref?.id),
    ).toEqual(["B242", "B999"]);
  });

  it("does not infer an owner link or a direct link through a valid task dependency", () => {
    const sample = wire(fixture.owner_only);
    const source = mergeKey(sample);
    const index = atlasIndex(sample);
    const a = taskKey(sample, "a");
    expect(atlasTrace(index, source).direct).toEqual(new Set([taskKey(sample, "b")]));
    expect(atlasTrace(index, a).relationships).toEqual([]);
    expect(index.regions.find((region) => region.nodes.includes(a))?.nodes).not.toContain(source);

    const chain = wire(fixture.chain);
    const trace = atlasTrace(atlasIndex(chain), mergeKey(chain));
    expect(trace.direct).toEqual(new Set([taskKey(chain, "a")]));
    expect(trace.downstream).toEqual(new Set([taskKey(chain, "a"), taskKey(chain, "b")]));
  });

  it("groups only isolates by project, without counting ownership or grouping as reach", () => {
    const sample = graph({
      tasks: [task("x", "one"), task("a"), task("c", "one"), task("b"), task("y", "two")],
      relationships: [edge("x", "y")],
    });
    const index = atlasIndex(sample);
    expect(index.regions.map(({ nodes, projects }) => ({ nodes, projects }))).toEqual([
      { nodes: ["x", "y"], projects: ["one", "two"] },
      { nodes: ["a", "b"], projects: [] },
      { nodes: ["c"], projects: ["one"] },
    ]);
    expect(atlasTrace(index, "x").downstream).toEqual(new Set(["y"]));
    expect(atlasTrace(index, "a").downstream).toEqual(new Set());
  });

  it("leaves authoritative cycle members and all their incident bindings in evidence only", () => {
    const sample = wire(fixture.partial);
    const release = required(
      sample.blockages.find((one) => one.case === "release_tag"),
      "release tag",
    ).blockage_key;
    const incident = required(
      sample.relationships.find((one) => one.prerequisite === release),
      "incident relationship",
    );
    incident.quarantined = false; // The declared cycle must fence it even without the pair's flag.
    const index = atlasIndex(sample);
    const b = taskKey(sample, "b");
    const c = taskKey(sample, "c");
    const trace = atlasTrace(index, release);
    expect(trace).toMatchObject({
      downstream: new Set(),
      direct: new Set(),
      relationships: [],
      partial: true,
      diagnostics: { cycles: [{ task_keys: [c, b] }] },
    });
    expect(trace.diagnostics.relationships).toContain(incident);
    expect(
      trace.diagnostics.relationships.flatMap((one) =>
        one.bindings.map((binding) => binding.read_ref?.id),
      ),
    ).toEqual(expect.arrayContaining(["B243", "B244", "B900"]));
    expect(atlasTrace(index, b).upstream).toEqual(new Set());
    const placed = index.regions.flatMap((region) => region.nodes);
    expect(placed).not.toContain(b);
    expect(placed).not.toContain(c);
    expect(index.regions.flatMap((region) => region.edges)).not.toContain(incident);
  });

  it("cuts flagged edges without using them to manufacture a cycle, and recognizes a self-loop", () => {
    const cut = { ...edge("y", "x"), quarantined: true };
    const loop = edge("loop", "loop");
    const index = atlasIndex(
      graph({
        tasks: [task("x"), task("y"), task("loop")],
        relationships: [cut, loop, edge("x", "y")],
      }),
    );
    expect(index.cycles).toEqual([{ task_keys: ["loop"] }]);
    expect(atlasTrace(index, "x")).toMatchObject({
      upstream: new Set(),
      downstream: new Set(["y"]),
      partial: true,
      diagnostics: { cycles: [], relationships: [cut] },
    });
    expect(atlasTrace(index, "loop").relationships).toEqual([]);
    expect(index.regions.flatMap((region) => region.nodes)).toEqual(["x", "y"]);
  });

  it("marks only direction-relevant local gaps or an explicitly unlocalized partial projection", () => {
    const sample = wire(fixture.partial);
    const index = atlasIndex(sample);
    const queue = taskKey(sample, "queue");
    const a = taskKey(sample, "a");
    expect(atlasTrace(index, a)).toMatchObject({
      downstream: new Set([queue]),
      partial: false,
      diagnostics: { annotations: [] },
    });
    expect(atlasTrace(index, queue)).toMatchObject({
      partial: true,
      diagnostics: { annotations: [expect.objectContaining({ direction: "upstream" })] },
    });
    const allPartial = atlasIndex(graph({ tasks: [task("any")], coverage: "partial" }));
    expect(atlasTrace(allPartial, "any").partial).toBe(true);
  });

  it("keeps exact FIFO gates separate from the compact drawn spine", () => {
    const index = atlasIndex(
      graph({
        tasks: [task("older"), task("first"), task("second"), task("last"), task("younger")],
        lanes: [{ pending: ["first", "second", "last"], nonpending: ["older", "younger"] }],
        relationships: [
          edge("older", "first", "pending_start"),
          edge("younger", "first", "pending_start"),
          edge("first", "second", "pending_start"),
          edge("second", "last", "pending_start"),
        ],
      }),
    );
    expect(atlasStartGates(index, "last")).toEqual(["first", "second", "older", "younger"]);
    expect(atlasStartGates(index, "older")).toEqual([]);
    expect(atlasTrace(index, "last").relationships.filter((one) => one.waiter === "last")).toEqual([
      expect.objectContaining({ prerequisite: "second" }),
    ]);
    expect(atlasTrace(index, "younger").direct).toEqual(new Set(["first"]));
  });
});

describe("Atlas exact CI join", () => {
  it("selects only the referenced phase at the exact link and refuses a new receipt at the same SHA", () => {
    for (const [phase, body, rawReader] of [
      ["branch", fixture.shared, fixture.branch_reader],
      ["main", fixture.main_while_waiting, fixture.main_reader],
    ] as const) {
      const sample = wire(body);
      const reader = readerSnapshot(rawReader);
      const binding = mergeBinding(sample);
      expect(atlasChecks(binding, sample.workspace, reader, reader)).toEqual([
        { kind: phase, checks: expect.objectContaining({ pending: phase === "branch" ? 3 : 1 }) },
      ]);
      expect(atlasChecks(binding, sample.workspace, reader, structuredClone(reader))).toEqual([]);
      expect(atlasChecks(binding, sample.workspace, undefined, reader)).toEqual([]);
    }
  });

  it("rejects a different owner, workspace, closed task, link, URL or Branch head", () => {
    const sample = wire(fixture.shared);
    const binding = mergeBinding(sample);
    for (const patch of [
      { id: "T-different" },
      { slug: "different" },
      { workspace: "/synthetic/other" },
      { closed: sample.as_of },
    ]) {
      const reader = readerSnapshot({ ...fixture.branch_reader, ...patch });
      expect(atlasChecks(binding, sample.workspace, reader, reader), JSON.stringify(patch)).toEqual(
        [],
      );
    }
    for (const patch of [
      { link: 99 },
      { url: "https://github.com/atlas-example/imaginary/pull/99" },
    ]) {
      const reader = readerSnapshot({
        ...fixture.branch_reader,
        links: fixture.branch_reader.links.map((link) => ({ ...link, ...patch })),
      });
      expect(atlasChecks(binding, sample.workspace, reader, reader), JSON.stringify(patch)).toEqual(
        [],
      );
    }
    const moved = readerSnapshot(fixture.branch_reader);
    const owner = required(moved.table.subjects[0], "Branch owner");
    required(owner.links[0], "Branch link").checks.head = "d".repeat(40);
    expect(atlasChecks(binding, sample.workspace, moved, moved)).toEqual([]);
  });

  it("requires Main's own nonempty sample key, observation SHA and check head", () => {
    const sample = wire(fixture.main_while_waiting);
    const binding = mergeBinding(sample);
    const legacy = readerSnapshot(fixture.main_legacy_reader);
    expect(atlasChecks(binding, sample.workspace, legacy, legacy)).toEqual([]);
    for (const patch of [
      { sample_key: "" },
      { sample_key: "other sample" },
      { sha: "d".repeat(40) },
    ]) {
      const reader = readerSnapshot(fixture.main_reader);
      const owner = required(reader.table.subjects[0], "Main owner");
      const main = required(
        owner.links[0]?.trunk.find((one) => one.kind === "main"),
        "Main sample",
      );
      Object.assign(main, patch);
      expect(atlasChecks(binding, sample.workspace, reader, reader), JSON.stringify(patch)).toEqual(
        [],
      );
    }
    const reader = readerSnapshot(fixture.main_reader);
    const owner = required(reader.table.subjects[0], "Main owner");
    const main = required(
      owner.links[0]?.trunk.find((one) => one.kind === "main"),
      "Main sample",
    );
    main.checks.head = "d".repeat(40);
    expect(atlasChecks(binding, sample.workspace, reader, reader)).toEqual([]);
  });
});

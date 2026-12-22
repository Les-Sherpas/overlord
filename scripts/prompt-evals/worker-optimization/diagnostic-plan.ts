export type CaseIdentity = { family: string; id: string };
export type Arm = "incumbent" | "candidate";
export type Block = CaseIdentity & { draw: 1 | 2; arms: readonly [Arm, Arm] };

// Limits for a future admitted run, not assertions about what the shared gateway enforces.
export const diagnosticLimits = {
  trajectories: 32,
  concurrentBlocks: 2,
  requestsPerTrajectory: 10,
  requestTimeoutMs: 65_000,
  wallTimeoutMs: 900_000,
} as const;

/** Each block runs its arms in order. Opposite order on the second draw, without treating draws as model seeds. */
export function diagnosticPlan(cases: readonly CaseIdentity[]): Block[] {
  if (cases.length * 4 !== diagnosticLimits.trajectories) {
    throw new Error(
      "Diagnostic requires eight cases; a smaller scope needs a separate preregistration",
    );
  }
  const families = new Map<string, number>();
  const ids = new Set<string>();
  for (const { id, family } of cases) {
    if (!(id.trim() && family.trim()) || ids.has(id)) {
      throw new Error("Blank or duplicate diagnostic identity");
    }
    ids.add(id);
    families.set(family, (families.get(family) ?? 0) + 1);
  }
  if (families.size !== 4 || Array.from(families.values()).some((size) => size !== 2)) {
    throw new Error("Diagnostic requires four two-case families");
  }
  const ordered = [...cases].sort((a, b) => {
    const left = a.family === b.family ? a.id : a.family;
    const right = a.family === b.family ? b.id : b.family;
    return left < right ? -1 : 1;
  });
  return ([1, 2] as const).flatMap((draw) =>
    ordered.map(
      ({ family, id }, index): Block => ({
        family,
        id,
        draw,
        arms: (index + draw) % 2 === 1 ? ["incumbent", "candidate"] : ["candidate", "incumbent"],
      }),
    ),
  );
}

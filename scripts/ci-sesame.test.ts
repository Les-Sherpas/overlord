// `bun test scripts/`: the rule every pipeline keeps (AGENTS.md "CI"): the credential broker's handle only in a mint
// step, which runs sesame from the digest-pinned sesame image, or the Mac VM image's own sesame, and nothing of this repository.
import { describe, expect, test as it } from "bun:test";
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";

const ROOT = join(import.meta.dir, "..");
const SESAME = "/usr/local/bin/sesame";
const SESAME_IMAGE = /^ghcr\.io\/les-sherpas\/sesame@sha256:[0-9a-f]{64}$/u;
// A command that runs a file of the workspace, or an interpreter that would.
const RUNS_REPOSITORY =
  /\.woodpecker\/|scripts\/|\.sesame\/|\b(?:bash|bun|bunx|node|npm|npx|sh)\b/u;
// sesame by another path than the image's own: a workspace copy could have been replaced by a build step.
const BARE_TOK = /(?:^|[^/\w])sesame\s/mu;

type Step = {
  name?: string;
  image?: string;
  commands?: string[];
  environment?: Record<string, unknown>;
};
type Pipeline = { labels?: Record<string, string>; steps?: Step[] };

describe("the pipelines", () => {
  it("hold the broker handle only in mint steps that run the pinned sesame and nothing else", async () => {
    const folder = join(ROOT, ".woodpecker");
    const files = (await readdir(folder)).filter((name) => name.endsWith(".yaml"));
    const mints: string[] = [];
    for (const file of files) {
      const pipeline = Bun.YAML.parse(await readFile(join(folder, file), "utf8")) as Pipeline;
      const vm = pipeline.labels?.["backend"] === "local";
      for (const step of pipeline.steps ?? []) {
        const where = `${file}: step "${step.name}"`;
        const environment = JSON.stringify(step.environment ?? {});
        expect({ appKey: environment.includes("gh_app_"), where }).toEqual({
          appKey: false,
          where,
        });
        if (!environment.includes("sesame_client")) {
          continue;
        }
        mints.push(where);
        const commands = (step.commands ?? []).join("\n");
        expect({
          bareSesame: BARE_TOK.test(commands),
          callsSesame: commands.includes(SESAME),
          pinned: vm || SESAME_IMAGE.test(step.image ?? ""),
          runsRepository: RUNS_REPOSITORY.test(commands),
          where,
        }).toEqual({
          bareSesame: false,
          callsSesame: true,
          pinned: true,
          runsRepository: false,
          where,
        });
      }
    }
    expect(mints.length).toBeGreaterThan(0);
  });
});

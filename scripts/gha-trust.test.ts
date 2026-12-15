// `bun test scripts/`: the trust boundary of .github/workflows/ (gha-trust.ts), on made-up workflows and on the
// repository's own.
import { describe, expect, test as it } from "bun:test";
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import { trustViolations } from "./gha-trust.ts";

const SHA = "08c6903cd8c0fde910a37f88322edcfb5dd907a8";
const SECRET = { GH_APP_PEM: "${{ secrets.gh_app_pem }}" };
const SPEND = { name: "spend", run: "x", env: SECRET };

const ECHO_LINE = /^echo .*\n/mu;

function check(workflows: Record<string, unknown>): string[] {
  return trustViolations(new Map(Object.entries(workflows)));
}

function mintStep(run: string): unknown {
  return { name: "mint", run };
}

describe("trustViolations", () => {
  it("refuses a secret in a job a pull request can run, unless the job's if names the event", () => {
    expect(
      check({
        "gate.yaml": {
          jobs: {
            rust: { "runs-on": "ubuntu-24.04", environment: "release", steps: [SPEND] },
          },
          on: { pull_request: {}, push: { branches: ["main"] } },
        },
        "gated.yaml": {
          jobs: {
            release: {
              if: "github.event_name == 'push'",
              environment: "release",
              steps: [SPEND],
            },
          },
          on: { pull_request: {}, push: { branches: ["main"] } },
        },
        "push-only.yaml": {
          jobs: { release: { environment: "release", steps: [SPEND] } },
          on: { push: { branches: ["main"] } },
        },
      }),
    ).toEqual([
      expect.stringContaining('gate.yaml: job "rust" can run on pull_request and holds a secret'),
    ]);
  });

  it("refuses a secret in a job outside the release environment, whatever triggers it", () => {
    expect(
      check({
        "release.yml": {
          on: { push: { branches: ["main"] }, workflow_dispatch: {} },
          jobs: {
            plain: { steps: [SPEND] },
            other: { environment: "staging", steps: [{ run: "x", env: SECRET }] },
            reusable: { uses: "./.github/workflows/ship.yml", secrets: "inherit" },
            named: { environment: { name: "release" }, steps: [SPEND] },
            bare: { environment: "release", steps: [SPEND] },
            build: { steps: [{ run: "make", env: { GH_TOKEN: "${{ github.token }}" } }] },
          },
        },
      }),
    ).toEqual([
      expect.stringContaining(
        'release.yml: job "plain" references a secret outside the `release` environment',
      ),
      expect.stringContaining(
        'release.yml: job "other" references a secret outside the `release` environment',
      ),
      expect.stringContaining(
        'release.yml: job "reusable" references a secret outside the `release` environment',
      ),
    ]);
  });

  it("refuses a GitHub App token where a pull request can run, named by the minter or the token files", () => {
    expect(
      check({
        "gate.yaml": {
          jobs: {
            mint: {
              "runs-on": "ubuntu-24.04",
              steps: [
                mintStep(`cp scripts/gh-app-token.ts "$t/"
echo "sha  $t/gh-app-token.ts" | sha256sum -c -
env -i bun gh-app-token.ts --repo o/r --out .ci-tokens/release-read`),
              ],
            },
          },
          on: { pull_request: {} },
        },
      }),
    ).toEqual([
      expect.stringContaining(
        'gate.yaml: job "mint" can run on pull_request and holds a GitHub App token',
      ),
    ]);
  });

  it("refuses a token spent where a pull request can run, named by the spender or the token files", () => {
    expect(
      check({
        "gate.yaml": {
          jobs: {
            spend: {
              "runs-on": "ubuntu-24.04",
              steps: [mintStep('GH_TOKEN="$(cat .ci-tokens/release-read)" gh release view v1')],
            },
          },
          on: { pull_request: {} },
        },
      }),
    ).toEqual([
      expect.stringContaining(
        'gate.yaml: job "spend" can run on pull_request and holds a GitHub App token',
      ),
    ]);
  });

  it("refuses a cache restore in the release workflow, whose bytes ship", () => {
    expect(
      check({
        "release.yml": {
          on: { push: { branches: ["main"] }, workflow_dispatch: {} },
          jobs: {
            build: {
              "runs-on": "macos-15",
              steps: [
                { uses: "actions/checkout@08c6903cd8c0fde910a37f88322edcfb5dd907a8" },
                {
                  uses: "actions/cache@0400d5f644dc74513175e3cd8d07132dd4860809",
                  with: { path: "~/cache", key: "macos-rust" },
                },
              ],
            },
          },
        },
        "gate.yml": {
          on: { push: { branches: ["main"] } },
          jobs: {
            build: {
              "runs-on": "ubuntu-24.04",
              steps: [
                {
                  uses: "actions/cache@0400d5f644dc74513175e3cd8d07132dd4860809",
                  with: { path: "~/.ci-cache", key: "rust" },
                },
              ],
            },
          },
        },
      }),
    ).toEqual([
      expect.stringContaining(
        'release.yml: job "build" restores a cache (actions/cache@0400d5f644dc74513175e3cd8d07132dd4860809)',
      ),
    ]);
  });

  it("refuses a third-party action that is not pinned to a full commit SHA", () => {
    expect(
      check({
        "gate.yaml": {
          jobs: {
            rust: {
              steps: [
                { uses: `actions/checkout@${SHA}` },
                { uses: "actions/checkout@v5", name: "loose" },
                { uses: "./.github/actions/local", name: "local" },
              ],
            },
          },
        },
      }),
    ).toEqual([
      expect.stringContaining('gate.yaml: job "rust", step "loose" uses actions/checkout@v5'),
    ]);
  });

  it("refuses an unpinned container or service image", () => {
    expect(
      check({
        "gate.yaml": {
          jobs: {
            rust: {
              container: { image: "rust:1-bookworm" },
              services: { postgres: { image: `postgres:17@sha256:${"a".repeat(64)}` } },
              steps: [],
            },
            web: { services: { redis: { image: "redis:8" } }, steps: [] },
          },
        },
      }),
    ).toEqual([
      expect.stringContaining('gate.yaml: job "rust" runs the image rust:1-bookworm'),
      expect.stringContaining('gate.yaml: job "web" runs the image redis:8'),
    ]);
  });

  it("refuses a secret in a job's env, which every step of the job gets", () => {
    expect(
      check({
        "release.yml": {
          on: { push: { branches: ["main"] } },
          jobs: {
            apt: {
              environment: "release",
              env: { APT_BUCKET: "sherpas-apt", APT_SIGNING_KEY: "${{ secrets.apt_signing_key }}" },
              steps: [
                { run: "sudo apt-get install -y gnupg" },
                { run: "bash scripts/ci/linux-apt.sh" },
              ],
            },
            tap: {
              environment: "release",
              env: { APT_BUCKET: "sherpas-apt" },
              steps: [
                {
                  run: "bash scripts/ci/linux-apt.sh",
                  env: { APT_SIGNING_KEY: "${{ secrets.apt_signing_key }}" },
                },
              ],
            },
          },
        },
      }),
    ).toEqual([
      expect.stringContaining('release.yml: job "apt" puts a secret in the job\'s `env`'),
    ]);
  });

  it("refuses an ad hoc signature or an unnotarised Overlord.app in the release workflow only", () => {
    const build = {
      name: "build Overlord.app",
      run: 'app="$(packaging/macos/build-app.sh dist/app)"',
    };
    const sign = {
      name: "sign",
      run: "packaging/release/developer-id-sign.sh io.spare-cycles.overlord.app dist/app/Overlord.app",
    };
    const notarize = {
      name: "notarise",
      run: "packaging/release/notarize.sh dist/app/Overlord.app",
    };
    const adHoc = {
      name: "re-sign",
      run: 'codesign --force --sign - "$app"\ncodesign --verify --strict "$app"',
    };
    const identity = {
      name: "identity",
      run: 'codesign --force --sign "$sha" --options runtime "$app"',
    };
    const checks = {
      name: "check",
      run: 'xcrun stapler validate "$app"\nspctl --assess --type execute "$app"',
    };
    expect(
      check({
        "release.yml": {
          on: { push: { branches: ["main"] } },
          jobs: {
            shipped: { steps: [build, sign, notarize, identity, checks] },
            "ad-hoc": { steps: [build, adHoc, checks] },
            "signed-only": { steps: [build, sign, checks] },
          },
        },
        "pr.yml": { on: { pull_request: {} }, jobs: { macos: { steps: [build, adHoc] } } },
      }),
    ).toEqual([
      expect.stringContaining('release.yml: job "ad-hoc", step "re-sign" signs ad hoc'),
      expect.stringContaining(
        'release.yml: job "ad-hoc" builds Overlord.app but never runs developer-id-sign.sh',
      ),
      expect.stringContaining(
        'release.yml: job "ad-hoc" builds Overlord.app but never runs notarize.sh',
      ),
      expect.stringContaining(
        'release.yml: job "signed-only" builds Overlord.app but never runs notarize.sh',
      ),
    ]);
  });

  it("refuses any release fallback that ships Overlord.app unnotarised or unchecked", () => {
    const build = { name: "build", run: "packaging/macos/build-app.sh dist/app" };
    const sign = {
      name: "sign",
      run: "packaging/release/developer-id-sign.sh id dist/app/Overlord.app",
    };
    const notarize = { name: "notarise", run: 'packaging/release/notarize.sh "$app"' };
    const checks = {
      name: "check",
      run: 'xcrun stapler validate "$app"\nspctl --assess --type execute "$app"',
    };
    const job = (...steps: unknown[]) => ({ steps: [build, sign, ...steps] });
    const violations = check({
      "release.yml": {
        on: { push: { branches: ["main"] } },
        jobs: {
          mandatory: job(notarize, checks),
          "skips-without-key": job(
            {
              name: "notarise",
              run: 'if [ -n "$MACOS_NOTARY_KEY" ]; then\n  packaging/release/notarize.sh "$app"\nfi',
            },
            checks,
          ),
          "step-if": job({ ...notarize, if: "${{ env.HAS_KEY }}" }, checks),
          continues: job({ ...notarize, "continue-on-error": true }, checks),
          swallows: job(notarize, {
            name: "check",
            run: 'xcrun stapler validate "$app" || true\nspctl --assess --type execute "$app"',
          }),
          "swallows-then-runs": job(
            { name: "notarise", run: 'packaging/release/notarize.sh "$app" || true; echo done' },
            checks,
          ),
          "swallows-then-chains": job(
            { name: "notarise", run: 'packaging/release/notarize.sh "$app" || true && echo ok' },
            checks,
          ),
          "derived-if": job(
            {
              name: "notarise",
              run: 'if [ -n "${NOTARY_KEY:-}" ]; then\n  packaging/release/notarize.sh "$app"\nfi',
            },
            checks,
          ),
          "inline-and": job(
            { name: "notarise", run: '[ -s key ] && packaging/release/notarize.sh "$app"' },
            checks,
          ),
          wrapper: job({ name: "notarise", run: './scripts/maybe-notarize.sh "$app"' }, checks),
          "wrong-order": job(notarize, {
            name: "check",
            run: 'spctl --assess --type execute "$app"\nxcrun stapler validate "$app"',
          }),
          unchecked: job(notarize),
        },
      },
    });
    expect(violations).toEqual(
      expect.arrayContaining([
        expect.stringContaining(
          'release.yml: job "skips-without-key", step "notarise" mentions MACOS_NOTARY_*',
        ),
        expect.stringContaining('release.yml: job "skips-without-key", step "notarise" branches'),
        expect.stringContaining(
          'release.yml: job "step-if", step "notarise" runs notarize.sh, stapler validate or spctl --assess under an `if`',
        ),
        expect.stringContaining(
          'release.yml: job "continues", step "notarise" runs notarize.sh, stapler validate or spctl --assess under an `if`',
        ),
        expect.stringContaining(
          'release.yml: job "swallows", step "check" swallows the failure of `xcrun stapler validate "$app" || true`',
        ),
        expect.stringContaining(
          'release.yml: job "swallows-then-runs", step "notarise" swallows the failure of `packaging/release/notarize.sh "$app" || true; echo done`',
        ),
        expect.stringContaining(
          'release.yml: job "swallows-then-chains", step "notarise" swallows the failure of `packaging/release/notarize.sh "$app" || true && echo ok`',
        ),
        expect.stringContaining('release.yml: job "derived-if", step "notarise" branches'),
        expect.stringContaining(
          'release.yml: job "inline-and", step "notarise" runs `[ -s key ] && packaging/release/notarize.sh "$app"` as more than a bare command line',
        ),
        expect.stringContaining(
          'release.yml: job "wrapper", step "notarise" runs `./scripts/maybe-notarize.sh "$app"` as more than a bare command line',
        ),
        expect.stringContaining(
          'release.yml: job "wrapper" builds Overlord.app but never runs notarize.sh',
        ),
        expect.stringContaining(
          'release.yml: job "wrong-order" runs notarize.sh, stapler validate and spctl',
        ),
        expect.stringContaining(
          'release.yml: job "unchecked" builds Overlord.app but never runs `stapler validate`',
        ),
        expect.stringContaining(
          'release.yml: job "unchecked" builds Overlord.app but never runs `spctl --assess`',
        ),
      ]),
    );
    expect(violations.filter((line) => line.includes('job "mandatory"'))).toEqual([]);
  });

  it("refuses a release job that attaches files without attesting their provenance", () => {
    const attest = {
      uses: `actions/attest-build-provenance@${SHA}`,
      with: { "subject-path": "dist/*" },
    };
    expect(
      check({
        "release.yml": {
          on: { push: { branches: ["main"] } },
          jobs: {
            attested: { steps: [attest, { run: 'gh release upload "$TAG" dist/*.zip' }] },
            upload: { steps: [{ run: 'gh release upload "$TAG" dist/*.zip' }] },
            asset: { steps: [{ run: "bun gh-release-asset.ts --file x.deb" }] },
            look: { steps: [{ run: 'gh release view "$TAG"' }] },
          },
        },
      }),
    ).toEqual([
      expect.stringContaining(
        'release.yml: job "upload" attaches files to the release without attesting',
      ),
      expect.stringContaining(
        'release.yml: job "asset" attaches files to the release without attesting',
      ),
    ]);
  });

  it("holds a token-minting step to the checked copy: a sha256 check and env -i", () => {
    const good = `t=$(mktemp -d)
cp scripts/gh-app-token.ts "$t/"
echo "sha  $t/gh-app-token.ts" | sha256sum -c -
env -i HOME="$t" bun gh-app-token.ts --out .ci-tokens/release-read`;
    const noCheck = good.replace(ECHO_LINE, "");
    const noEnvI = good.replace("env -i HOME=", "env HOME=");
    expect(
      check({
        "good.yaml": { jobs: { mint: { steps: [mintStep(good)] } } },
        "no-check.yaml": { jobs: { mint: { steps: [mintStep(noCheck)] } } },
        "no-env-i.yaml": { jobs: { mint: { steps: [mintStep(noEnvI)] } } },
      }),
    ).toEqual([
      expect.stringContaining(
        'no-check.yaml: job "mint", step "mint" mints or spends a GitHub App token without checking',
      ),
      expect.stringContaining(
        'no-env-i.yaml: job "mint", step "mint" mints or spends a GitHub App token outside',
      ),
    ]);
  });
});

describe("the repository's workflows", () => {
  it("keep pull requests away from secrets and tokens, and pin every action and image", async () => {
    const folder = join(import.meta.dir, "..", ".github", "workflows");
    const files = (await readdir(folder)).filter((name) => name.endsWith(".yml"));
    const workflows = new Map<string, unknown>();
    for (const file of files) {
      workflows.set(file, Bun.YAML.parse(await readFile(join(folder, file), "utf8")));
    }
    expect(workflows.size).toBeGreaterThan(0);
    expect(trustViolations(workflows)).toEqual([]);
  });
});

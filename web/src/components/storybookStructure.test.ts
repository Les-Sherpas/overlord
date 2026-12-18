import { describe, expect, it } from "vitest";

const TIERS: Record<string, string> = {
  atoms: "Atoms",
  molecules: "Molecules",
  organisms: "Organisms",
  templates: "Templates",
};
const FEATURE_TIERS = ["Molecules", "Organisms", "Templates", "Pages"];

const STORY_SOURCES: Record<string, string> = import.meta.glob("/src/**/*.stories.tsx", {
  eager: true,
  import: "default",
  query: "?raw",
});

const SHARED_MODULES = Object.keys(
  import.meta.glob("/src/components/{atoms,molecules,organisms,templates}/*.tsx"),
).filter((path) => !/\.(stories|test)\.tsx$/u.test(path));

const TITLE = /^const meta\b[^\n]*=\s*\{$[\s\S]*?^ {2}title: "([^"]+)",$/mu;

/** `/src/components/atoms/Button.stories.tsx` -> `components/atoms/Button`. */
function stem(path: string): string {
  return path.replace(/^\/src\//u, "").replace(/(\.stories)?\.tsx$/u, "");
}

describe("Storybook's structure", () => {
  it("reads the stories and the shared components", () => {
    expect(Object.keys(STORY_SOURCES).length).toBeGreaterThan(100);
    expect(SHARED_MODULES.length).toBeGreaterThan(30);
  });

  it("has a story file beside every shared component", () => {
    const stories = new Set(Object.keys(STORY_SOURCES).map(stem));
    expect(SHARED_MODULES.map(stem).filter((name) => !stories.has(name))).toEqual([]);
  });

  it("titles every story <Tier>/[<Feature>/]<Component>, tier and component matching its file", () => {
    const wrong: string[] = [];
    for (const [path, source] of Object.entries(STORY_SOURCES)) {
      const title = TITLE.exec(source)?.[1];
      const parts = stem(path).split("/");
      const component = parts[parts.length - 1] ?? "";
      if (title === undefined) {
        wrong.push(`${path}: no meta title`);
        continue;
      }
      const segments = title.split("/");
      if (segments[segments.length - 1] !== component) {
        wrong.push(`${path}: title "${title}" must end in "${component}"`);
      }
      if (parts[0] === "components") {
        const expected = `${TIERS[parts[1] ?? ""]}/${component}`;
        if (title !== expected) {
          wrong.push(`${path}: title "${title}" must be "${expected}"`);
        }
      } else if (parts[0] === "features") {
        const feature = parts[1] ?? "";
        if (!FEATURE_TIERS.includes(segments[0] ?? "")) {
          wrong.push(`${path}: title "${title}" must start with ${FEATURE_TIERS.join(", ")}`);
        }
        if ((segments[1] ?? "").toLowerCase() !== feature.toLowerCase() || segments.length !== 3) {
          wrong.push(`${path}: title "${title}" must be <Tier>/${feature}/${component}`);
        }
      }
    }
    expect(wrong).toEqual([]);
  });
});

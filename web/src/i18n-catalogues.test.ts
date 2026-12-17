/**
 * Every catalogue (`*.i18n.ts`, one `messages({ en, fr })` per feature) holds the same keys in French as in English, with
 * the same placeholders, and no empty text; every text overlordd writes for the settings page
 * (`packages/core/src/i18n/serverTexts.json`, kept by `just server-texts`) has its French in `serverTexts.fr.ts`, which
 * holds no other, and whose term placeholders name terms overlordd has.
 */
import { placeholders } from "@overlord/core/i18n/messages";
import { SAID_SHAPES_FR } from "@overlord/core/i18n/saidShapes.fr";
import saidShapes from "@overlord/core/i18n/saidShapes.json";
import { SERVER_TEXTS_FR } from "@overlord/core/i18n/serverTexts.fr";
import serverTexts from "@overlord/core/i18n/serverTexts.json";
import { describe, expect, it } from "vitest";

type Catalogue = {
  readonly en: Readonly<Record<string, string>>;
  readonly fr: Readonly<Record<string, string>>;
};

const MODULES: Record<string, Record<string, unknown>> = {
  ...import.meta.glob("./**/*.i18n.ts", { eager: true }),
  ...import.meta.glob("../../packages/core/src/**/*.i18n.ts", { eager: true }),
};

const VOCAB_SOURCE = Object.values(
  import.meta.glob("../../crates/overlord/src/vocab.rs", {
    eager: true,
    import: "default",
    query: "?raw",
  }),
)[0] as string;

function catalogueOf(value: unknown): Catalogue | null {
  if (typeof value !== "function" || !("catalogue" in value)) {
    return null;
  }
  return value.catalogue as Catalogue;
}

const CATALOGUES = Object.entries(MODULES).flatMap(([file, module]) =>
  Object.entries(module).flatMap(([name, value]) => {
    const catalogue = catalogueOf(value);
    return catalogue === null ? [] : [{ catalogue, name: `${file} ${name}` }];
  }),
);

/** The terms' ids as `crates/overlord/src/vocab.rs` lists them, as the `{t_<id>}` slugs a French server text reads. */
const TERM_SLUGS = new Set(
  [...VOCAB_SOURCE.matchAll(/=> "([a-z._-]+)" = "/gu)].flatMap(([, id]) => {
    const slug = (id ?? "").replaceAll(/[.-]/gu, "_");
    return [`t_${slug}`, `t_${slug}_many`, `T_${slug}`, `T_${slug}_many`];
  }),
);

describe("the catalogues", () => {
  it("are found", () => {
    expect(CATALOGUES.length).toBeGreaterThan(0);
  });

  it.each(CATALOGUES)("$name holds the same keys in French and English", ({ catalogue }) => {
    expect(Object.keys(catalogue.fr).sort()).toEqual(Object.keys(catalogue.en).sort());
  });

  it.each(CATALOGUES)("$name keeps each text's placeholders in French", ({ catalogue }) => {
    const drifted = Object.keys(catalogue.en).filter(
      (key) =>
        JSON.stringify(placeholders(catalogue.en[key] ?? "")) !==
        JSON.stringify(placeholders(catalogue.fr[key] ?? "")),
    );
    expect(drifted).toEqual([]);
  });

  it.each(CATALOGUES)("$name has no empty text", ({ catalogue }) => {
    const empty = Object.entries({ ...catalogue.en, ...catalogue.fr })
      .filter(([, text]) => text.trim() === "")
      .map(([key]) => key);
    expect(empty).toEqual([]);
  });
});

describe("the settings page's texts", () => {
  it("are all translated", () => {
    expect(serverTexts.filter((text) => SERVER_TEXTS_FR[text] === undefined)).toEqual([]);
  });

  it("have no French entry of a text overlordd no longer writes", () => {
    const known = new Set(serverTexts);
    expect(Object.keys(SERVER_TEXTS_FR).filter((text) => !known.has(text))).toEqual([]);
  });

  it("read only terms overlordd has", () => {
    const unknown = Object.values(SERVER_TEXTS_FR).flatMap((text) =>
      [...text.matchAll(/\{([tT]_[a-z_]+)\}/gu)]
        .map(([, slug]) => slug ?? "")
        .filter((slug) => !TERM_SLUGS.has(slug)),
    );
    expect(unknown).toEqual([]);
  });
});

describe("the waiting facts' sentences", () => {
  it("are all translated, with the holes of their English", () => {
    const missing = saidShapes.filter((shape) => SAID_SHAPES_FR[shape] === undefined);
    expect(missing).toEqual([]);
    const drifted = saidShapes.filter(
      (shape) =>
        JSON.stringify(placeholders(shape).filter((hole) => !hole.startsWith("{t_"))) !==
        JSON.stringify(
          placeholders(SAID_SHAPES_FR[shape] ?? "").filter((hole) => !/^\{[tT]_/u.test(hole)),
        ),
    );
    expect(drifted).toEqual([]);
  });

  it("have no French entry of a sentence overlordd no longer says", () => {
    const known = new Set(saidShapes);
    expect(Object.keys(SAID_SHAPES_FR).filter((shape) => !known.has(shape))).toEqual([]);
  });

  it("read only terms overlordd has", () => {
    const unknown = Object.values(SAID_SHAPES_FR).flatMap((text) =>
      [...text.matchAll(/\{([tT]_[a-z_]+)\}/gu)]
        .map(([, slug]) => slug ?? "")
        .filter((slug) => !TERM_SLUGS.has(slug)),
    );
    expect(unknown).toEqual([]);
  });
});

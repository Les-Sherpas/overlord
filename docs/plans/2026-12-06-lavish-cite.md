# Lavish citing (PR 4, `feat/lavish-cite`) Implementation Plan

> **For the implementing agent:** Execute one task at a time. Tick each checkbox
> (`- [ ]` → `- [x]`) as you finish a step, and stop to ask if any step is unclear —
> never guess.

**Goal:** the user cites a passage or an element of an artifact in Overlord's own popover, answers its forms, and sends: the authoring session receives one ordinary chat message headed `[cite · artifact …]`, which shows as chips that open the artifact at the cited part.

**Architecture:** The viewer (PR 3) already accepts the frame's messages through `lavishProtocol.ts` and sits in the right dock's Artifacts tab. This PR adds the rest of spec §4's table: the bridge's `overlord:selection` / `overlord:element` open a cite popover over the frame (the chat's `CommentField`, positioned like `CiteSelection`), lavish's `lavish:queuePrompt` becomes a pending citation and `lavish:sendQueuedPrompts` focuses Send. The panel hands a citation to the authoring session's composer through the dock's `useCiteSink(session)`, the `cite` of that session's mounted `SessionChat` or null; null means the panel offers "Open <session>'s chat". `Citation.source` becomes a union with an artifact source and its own marker in `cite.ts`; a sent artifact citation's caption calls the dock's `openArtifact(id)` and asks the page to show the cited part (`lavish:revealElement`) through a small request store in `opener.ts`. A contract test holds every lavish type the browser handles to the list recorded from the pinned SDK.

**Tech Stack:** React 19, TanStack Query/Router, zod 4, vitest + Testing Library (jsdom), Playwright on the fake stack, Bun.

**Spec:** `docs/specs/2026-12-06-lavish-native.md` (§4 Messages, The composer; §7's browser half; §8's web contract test). Builds on `docs/plans/2026-12-06-lavish-viewer.md` (PR 3).

## Global Constraints

- Depends on PR 3 (`feat/lavish-viewer`) merged: `web/src/features/artifacts/{lavishProtocol.ts, ArtifactPanel.tsx (`<ArtifactPanel artifactId project />`, drawing the dock's `DockRow`), ArtifactFrameView.tsx, api.ts, pins.ts, kit/messages.ts, kit/bridgeCore.ts}`, the Artifacts tab's mount (`web/src/features/dock/tabs/ArtifactsTab.tsx`), the `artifact` fake scenario (`web/e2e/fake/artifact-fixture.ts`, `scenarios/artifact.ts`) and `web/e2e/fake/artifact-shots.ts`; and through it on the right dock (`docs/specs/2026-12-06-right-dock.md`, PR spare-cycles/overlord#970, its PRs 1 to 4).
- The dock's contract, as its spec words it ("The Artifacts contract"): `useDock(selector)` with `openArtifact(id)` (`web/src/features/dock/store.ts`); `useCiteSink(session)` returns the `cite` function of that session's mounted `SessionChat`, or null, and null means offering "Open <session>'s chat" (dock PR 4 ships it; the spec names no file, this plan imports it from `@/features/dock/store` beside `useDock`); Escape belongs to the dock (Full screen, the sheet, the Ticket tab). Where the sink's type is declared it is the spec's "`cite` function", `(c: Citation) => void` today; Task 3 widens it to `(c: Citation, queueKey?: string) => void`, one line.
- **If the dock's names differ when it lands** (a file, an export, a hook's argument, a button's name): adapt at the use site (`useCiting.ts`, `opener.ts`, the tests' two `vi.mock`s of `@/features/dock/store`, the e2e locators) and say so in the PR description; nothing else in this plan changes.
- lavish-axi 0.1.100's SDK posts `{type, ...payload, artifact_load_token}` to `parent` with target `"*"` (`createArtifactSdk`, `postArtifactMessage`, `dist/cli.mjs:5527-5529`). `lavish:queuePrompt`'s payload is `{prompt: item}`, `item = {uid, selector, tag, text, prompt, target?, attachments?, _lavishQueueKey?}`, `prompt` carrying `"\n\nContext data:\n" + JSON` when the page passed `data` (`cli.mjs:6083-6114`). `lavish:sendQueuedPrompts` has no payload (`cli.mjs:6116-6118`). `lavish:revealElement {selector}` scrolls to and marks the element (`cli.mjs:7158`, `7175-7205`).
- The artifact marker is exactly (spec §4):

  ```
  [cite · artifact art-k3j9x2qd · section#plans > div.card:nth-of-type(2)] What follows is about this part of the artifact "Billing options" (/abs/path/.lavish/billing/index.html); open it before answering.
  ```

  then the quoted excerpt, the `↳` comment, the blank line, as chat citations; a commented block's marker ends with the existing " The ↳ lines under it are the user's comment on it."; the selector is cut to 200 characters.
- A pending artifact citation is: excerpt `prompt.text`, comment `prompt.prompt`, selector `prompt.selector` for a form answer; excerpt the bridge's `text`, selector its `selector` for a selection or an element.
- An ended or archived artifact takes no cite and no form answer.
- `lavishProtocol.ts` is the only module that names a lavish message type; Overlord's bridge types stay in `kit/messages.ts`.
- The popover sits at `--z-pane-popover` (`z-pane-popover`), clipped to the frame's box like `CiteSelection`; no new layer. Its own Escape (a cancel) stops there: Escape belongs to the dock and must not leave Full screen as well.
- The recorded list of the pinned SDK's message types is `crates/overlord/tests/fixtures/lavish/<version>/sdk-message-types.json`, a sorted JSON array of strings, `<version>` the `npm lavish-axi` row of `packaging/pins.lock`; PR 2 records it (`scripts/lavish-record.sh`), PR 6's `just lavish-record` refreshes it.
- Verification: `just check`, `RS_TEST_BUDGET=180 just test`, `just web-gate`; a task's own tests with `bun run test <file>` (from `web/`). Run `bun run format` (from `web/`) before each commit. One commit per task, conventional-commit subject.

---

## File map

| File | Change | Responsibility |
|---|---|---|
| `web/src/features/artifacts/lavishProtocol.ts` (+ `.test.ts`) | modify | the rest of §4's table; `LAVISH_TYPES` |
| `web/src/features/artifacts/lavishProtocol.contract.test.ts` | create | every handled lavish type is in the recorded list |
| `web/src/features/artifacts/kit/messages.ts`, `kit/bridgeCore.ts` (+ `.test.ts`) | modify | `overlord:unselect` when the selection goes |
| `web/src/features/chat/cite.ts` (+ `cite.test.ts`) | modify | `ArtifactSource`, its marker, `parseCited` reads both |
| `web/src/features/chat/composerFocus.ts` (+ `.test.ts`) | create | focus Send, or the box while Send cannot send |
| `web/src/features/chat/ComposerButtons.tsx` | modify | `data-composer-send` on Send |
| `web/src/features/chat/CiteSelection.tsx` | modify | export the popover's clip, sizes and clamp |
| `web/src/features/artifacts/useCiting.ts`, `ArtifactCite.tsx`, `openChat.ts` | create | the pick, its popover over the frame, and the way to a session's chat |
| `web/src/features/artifacts/opener.ts` | create | a chip's request to show a cited part; the chip's opener |
| `web/src/features/artifacts/ArtifactFrameView.tsx`, `ArtifactPanel.tsx` (+ `.test.tsx`) | modify | Cite element in the `DockRow`, popover, forms, reveal |
| `web/src/features/chat/SessionChat.tsx` | modify | its `cite` takes a queue key: the function the dock's sink hands out |
| `web/src/features/chat/Cited.tsx` (+ `Cited.test.tsx`) | modify | an artifact citation's caption opens it |
| `web/e2e/scenarios.spec.ts`, `web/e2e/fake/artifact-shots.ts` | modify | cite, form and chip end to end; screenshots |

---

### Task 1: The rest of the protocol, held to the pinned SDK

**Files:**
- Modify: `web/src/features/artifacts/lavishProtocol.ts`, `web/src/features/artifacts/lavishProtocol.test.ts`
- Modify: `web/src/features/artifacts/kit/messages.ts`, `web/src/features/artifacts/kit/bridgeCore.ts`, `web/src/features/artifacts/kit/bridgeCore.test.ts`
- Create: `web/src/features/artifacts/lavishProtocol.contract.test.ts`

**Interfaces:**
- Consumes: PR 3's `lavishProtocol.ts` (`readFrameMessage`, `FrameMessage`, `ToFrame`, `postToFrame`, `LAVISH_TYPES`), `kit/messages.ts` (`SELECTION`, `ELEMENT`, `CITE_ELEMENT`, `Picked`, `FrameRect`), `bridgeCore.ts`'s `install`.
- Produces: in `lavishProtocol.ts`, constants `QUEUE_PROMPT = "lavish:queuePrompt"`, `SEND_QUEUED_PROMPTS = "lavish:sendQueuedPrompts"`, `REVEAL_ELEMENT = "lavish:revealElement"`; `FrameMessage` gains `{type: "lavish:queuePrompt", prompt: {prompt: string, selector?: string, tag?: string, text?: string, _lavishQueueKey?: string}}`, `{type: "lavish:sendQueuedPrompts"}`, `{type: "overlord:selection" | "overlord:element"} & Picked`, `{type: "overlord:unselect"}`; `ToFrame` gains `{type: "lavish:revealElement", selector}` and `{type: "overlord:citeElement", on}`; `LAVISH_TYPES` lists eight types. In `kit/messages.ts`, `UNSELECT = "overlord:unselect"`; the bridge posts `{type: UNSELECT, artifact_load_token}` on `mousedown` while Cite element is off.

- [x] **Step 1: Confirm the recorded list** — PR 2 records it with the other fixtures (`scripts/lavish-record.sh`): `crates/overlord/tests/fixtures/lavish/0.1.100/sdk-message-types.json`, a sorted JSON array of every distinct `"lavish:<name>"` literal in the pinned SDK (`createArtifactSdk`, `dist/cli.mjs:5525-7320`), 27 entries from `lavish:annotateElement` to `lavish:uploadAttachment`.

Run: `jq length crates/overlord/tests/fixtures/lavish/0.1.100/sdk-message-types.json && jq -r '.[]' crates/overlord/tests/fixtures/lavish/0.1.100/sdk-message-types.json | grep -c -x -e lavish:queuePrompt -e lavish:sendQueuedPrompts -e lavish:revealElement -e lavish:scroll -e lavish:annotationMode -e lavish:documentMeta -e lavish:restoreScroll -e lavish:setAnnotationMode`
Expected: `27`, then `8`. If the file is absent, stop and ask: it belongs to PR 2, and this PR does not create it. The web test reads it the way `web/src/features/chat/message-entries.test.ts:3` reads `crates/overlord/tests/fixtures/message-entries.json`.

- [x] **Step 2: Write the failing contract test** — `web/src/features/artifacts/lavishProtocol.contract.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import pins from "../../../../packaging/pins.lock?raw";
import { LAVISH_TYPES } from "./lavishProtocol";

/** Each recorded version's list of the SDK's message types (`crates/overlord/tests/fixtures/lavish/<version>/`). */
const RECORDED: Record<string, readonly string[]> = import.meta.glob(
  "../../../../crates/overlord/tests/fixtures/lavish/*/sdk-message-types.json",
  { eager: true, import: "default" },
);

/** The pinned lavish-axi version: `packaging/pins.lock`'s `npm lavish-axi` row. */
function pinned(): string {
  const version = /^npm lavish-axi (\S+) /mu.exec(pins)?.[1];
  if (version === undefined) {
    throw new Error("packaging/pins.lock has no `npm lavish-axi` row");
  }
  return version;
}

describe("the browser's lavish protocol against the pinned SDK", () => {
  it("handles and sends only message types the pinned SDK's recorded list holds", () => {
    const version = pinned();
    const list = Object.entries(RECORDED).find(([path]) => path.includes(`/lavish/${version}/`))?.[1];
    expect(list, `no recorded sdk-message-types.json for lavish-axi ${version}: run just lavish-record`).toBeDefined();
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
```

`?raw` and `import.meta.glob` are Vite's (`vite/client` types, `web/tsconfig.json`); vitest resolves paths outside `web/` relative to the file.

- [x] **Step 3: Write the failing protocol cases** — add to `web/src/features/artifacts/lavishProtocol.test.ts`, in `describe("readFrameMessage", …)`:

```ts
  it("reads a form's queued prompt, the send request and the bridge's reports", () => {
    const win = frame();
    const prompt = {
      _lavishQueueKey: "plan",
      prompt: 'Pick: Yearly\n\nContext data:\n{\n  "plan": "Yearly"\n}',
      selector: "form > button",
      tag: "button",
      text: "Queue my pick",
      uid: "u1",
    };
    expect(
      readFrameMessage(message({ artifact_load_token: "tok-2", prompt, type: "lavish:queuePrompt" }, win), win, "tok-2"),
    ).toMatchObject({ prompt: { _lavishQueueKey: "plan", prompt: prompt.prompt, selector: "form > button", text: "Queue my pick" } });
    expect(
      readFrameMessage(message({ artifact_load_token: "tok-2", type: "lavish:sendQueuedPrompts" }, win), win, "tok-2"),
    ).toMatchObject({ type: "lavish:sendQueuedPrompts" });
    const picked = { rect: { height: 8, width: 30, x: 10, y: 20 }, selector: "#plans", tag: "p", text: "Yearly" };
    for (const type of ["overlord:selection", "overlord:element"]) {
      expect(
        readFrameMessage(message({ ...picked, artifact_load_token: "tok-2", type }, win), win, "tok-2"),
      ).toMatchObject({ ...picked, type });
    }
    expect(
      readFrameMessage(message({ artifact_load_token: "tok-2", type: "overlord:unselect" }, win), win, "tok-2"),
    ).toMatchObject({ type: "overlord:unselect" });
    expect(
      readFrameMessage(message({ artifact_load_token: "tok-2", prompt: {}, type: "lavish:queuePrompt" }, win), win, "tok-2"),
    ).toBeNull();
  });
```

and in `describe("postToFrame and frameToken", …)`'s case:

```ts
    postToFrame(win, { selector: "#plans", type: "lavish:revealElement" });
    expect(post).toHaveBeenCalledWith({ selector: "#plans", type: "lavish:revealElement" }, "*");
    postToFrame(win, { on: true, type: "overlord:citeElement" });
    expect(post).toHaveBeenCalledWith({ on: true, type: "overlord:citeElement" }, "*");
```

And to `web/src/features/artifacts/kit/bridgeCore.test.ts`'s `describe("install", …)`:

```ts
  it("says when a press in the page drops the selection, unless Cite element is on", () => {
    stop = install(window, parent as unknown as Window);
    document.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    expect(parent.postMessage).toHaveBeenCalledWith(
      { artifact_load_token: "tok-1", type: "overlord:unselect" },
      "*",
    );
    parent.postMessage.mockClear();
    fromParent({ on: true, type: "overlord:citeElement" });
    document.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    expect(parent.postMessage).not.toHaveBeenCalled();
  });
```

- [x] **Step 4: Run them to see them fail**

Run: `bun run test src/features/artifacts/`
Expected: FAIL: the new message types read as null; `LAVISH_TYPES` lists five; no `overlord:unselect` post.

- [x] **Step 5: Extend `web/src/features/artifacts/kit/messages.ts`** — after `ELEMENT`:

```ts
/** Bridge → viewer: `{}`, a press in the page dropped the selection, so its Cite button goes. */
export const UNSELECT = "overlord:unselect";
```

- [x] **Step 6: The bridge says so** — in `web/src/features/artifacts/kit/bridgeCore.ts`, import `UNSELECT`, and in `install`, after the `mouseup` listener:

```ts
  doc.addEventListener(
    "mousedown",
    () => {
      if (!citing) {
        parent.postMessage({ artifact_load_token: token, type: UNSELECT }, "*");
      }
    },
    { signal },
  );
```

and add "a press says the selection went (`overlord:unselect`)" to the module doc's list.

- [x] **Step 7: Extend `web/src/features/artifacts/lavishProtocol.ts`**

Change the type import to values and types: `import { CITE_ELEMENT, ELEMENT, type SCHEME, type Scheme, SELECTION, UNSELECT } from "./kit/messages";`.

Add after `RESTORE_SCROLL`:

```ts
/** SDK → viewer: `{prompt: {uid, selector, tag, text, prompt, …}}`, a form's answer (`window.lavish.queuePrompt`). */
export const QUEUE_PROMPT = "lavish:queuePrompt";
/** SDK → viewer: no payload, the page asks for the queued answers to go (`window.lavish.sendQueuedPrompts`). */
export const SEND_QUEUED_PROMPTS = "lavish:sendQueuedPrompts";
/** Viewer → SDK: `{selector}`, scrolls to the element and marks it for a moment. */
export const REVEAL_ELEMENT = "lavish:revealElement";
```

`LAVISH_TYPES` becomes:

```ts
export const LAVISH_TYPES: readonly string[] = [
  ANNOTATION_MODE,
  DOCUMENT_META,
  QUEUE_PROMPT,
  RESTORE_SCROLL,
  REVEAL_ELEMENT,
  SCROLL,
  SEND_QUEUED_PROMPTS,
  SET_ANNOTATION_MODE,
];
```

`fromFrame` becomes:

```ts
const rect = z.looseObject({ height: z.number(), width: z.number(), x: z.number(), y: z.number() });
const picked = { rect, selector: z.string(), tag: z.string(), text: z.string() };

const fromFrame = z.discriminatedUnion("type", [
  z.looseObject({ title: z.string().nullable().optional(), type: z.literal(DOCUMENT_META) }),
  z.looseObject({ enabled: z.boolean(), type: z.literal(ANNOTATION_MODE) }),
  z.looseObject({ type: z.literal(SCROLL), x: z.number(), y: z.number() }),
  z.looseObject({
    prompt: z.looseObject({
      _lavishQueueKey: z.string().optional(),
      prompt: z.string(),
      selector: z.string().optional(),
      tag: z.string().optional(),
      text: z.string().optional(),
    }),
    type: z.literal(QUEUE_PROMPT),
  }),
  z.looseObject({ type: z.literal(SEND_QUEUED_PROMPTS) }),
  z.looseObject({ ...picked, type: z.literal(SELECTION) }),
  z.looseObject({ ...picked, type: z.literal(ELEMENT) }),
  z.looseObject({ type: z.literal(UNSELECT) }),
]);
```

`ToFrame` gains two members:

```ts
  | { readonly selector: string; readonly type: typeof REVEAL_ELEMENT }
  | { readonly on: boolean; readonly type: typeof CITE_ELEMENT };
```

Update the module doc: "…every lavish postMessage type the viewer reads or sends (and, through the same checks, the bridge's reports)…".

- [x] **Step 8: Run the tests**

Run: `bun run test src/features/artifacts/`
Expected: PASS.

- [x] **Step 9: Commit**

```bash
git add web/src/features/artifacts/
git commit -m "feat(web): the lavish protocol's forms, reveal and bridge reports, held to the pinned SDK's list"
```

---
### Task 2: An artifact's citation: its source, its marker, read back

**Files:**
- Modify: `web/src/features/chat/cite.ts:1-60`, `:77-125`
- Modify: `web/src/features/chat/cite.test.ts`
- Modify: `web/src/features/chat/Cited.tsx:56-125`
- Test: `web/src/features/chat/Cited.test.tsx`

**Interfaces:**
- Consumes: the existing `Citation`, `CiteSource`, `formatCited`, `parseCited`, `commentOf`.
- Produces: in `cite.ts`: `type ArtifactSource = { readonly kind: "artifact"; readonly id: string; readonly title: string; readonly file: string; readonly selector: string }`; `type CitationSource = CiteSource | ArtifactSource`; `Citation.source: CitationSource`; `isArtifactSource(source: CitationSource): source is ArtifactSource`; `artifactSource(artifact: { readonly id: string; readonly title: string; readonly file: string }, selector: string): ArtifactSource` (selector on one line and cut to `SELECTOR_MAX = 200` characters, `html` when empty; title on one line without double quotes: the marker is one line); `formatCited` writes, and `parseCited` reads, the artifact marker. A chat citation's text and tests are unchanged.

- [x] **Step 1: Write the failing tests** — in `web/src/features/chat/cite.test.ts`, change the import to `import { type Citation, artifactSource, formatCited, isArtifactSource, parseCited, USER, wordsOf } from "./cite";` and append:

```ts
const ARTIFACT = { file: "/abs/path/.lavish/billing/index.html", id: "art-k3j9x2qd", title: "Billing options" };
const SELECTOR = "section#plans > div.card:nth-of-type(2)";
const part: Citation = {
  excerpt: "Yearly: two months free",
  source: artifactSource(ARTIFACT, SELECTOR),
};

describe("an artifact's citation", () => {
  it("is headed by the marker the spec names, then the quote", () => {
    expect(formatCited([part], "Take the yearly one")).toBe(
      [
        '[cite · artifact art-k3j9x2qd · section#plans > div.card:nth-of-type(2)] What follows is about this part of the artifact "Billing options" (/abs/path/.lavish/billing/index.html); open it before answering.',
        "> Yearly: two months free",
        "",
        "Take the yearly one",
      ].join("\n"),
    );
  });

  it("says in its marker that the ↳ lines are the comment, and reads it back", () => {
    const commented: Citation = { ...part, comment: "Two months free is the draw.\nKeep it." };
    const text = formatCited([commented], "");
    expect(text.split("\n")[0]).toMatch(/open it before answering\. The ↳ lines under it are the user's comment on it\.$/u);
    expect(text).toContain("↳ Two months free is the draw.\n↳ Keep it.");
    expect(parseCited(text)).toEqual({ body: "", citations: [commented] });
  });

  it("reads back with chat citations beside it, in order, with a multi-line quote and an empty one", () => {
    const empty: Citation = { excerpt: "", source: artifactSource(ARTIFACT, "") };
    const citations: Citation[] = [main, part, empty, { ...part, excerpt: "a\n\n> b\nc" }];
    const body = "Why?";
    expect(parseCited(formatCited(citations, body))).toEqual({ body, citations });
    expect(empty.source).toMatchObject({ selector: "html" });
  });

  it("cuts a selector to 200 characters and keeps a title on one line with no double quote", () => {
    const long = artifactSource({ ...ARTIFACT, title: ' The "best"\n plan ' }, `div > ${"p > ".repeat(80)}span`);
    expect(long.selector).toHaveLength(200);
    expect(long.title).toBe("The 'best' plan");
    const citation: Citation = { excerpt: "x", source: long };
    expect(artifactSource(ARTIFACT, "div >\n  p").selector).toBe("div > p");
    expect(parseCited(formatCited([citation], "")).citations).toEqual([citation]);
  });

  it("tells the two kinds of source apart", () => {
    expect(isArtifactSource(part.source)).toBe(true);
    expect(isArtifactSource(main.source)).toBe(false);
  });

  it("leaves a marker with no artifact id, or with no quote, as text", () => {
    const marker = formatCited([part], "").split("\n")[0] ?? "";
    for (const text of [`${marker.replace("art-k3j9x2qd", "nope")}\n> quoted`, `${marker}\n\nno quote`]) {
      expect(parseCited(text)).toEqual({ body: text, citations: [] });
    }
  });
});
```

In `web/src/features/chat/Cited.test.tsx`, add (importing `artifactSource` from `./cite`):

```tsx
describe("an artifact citation's source line", () => {
  it("names the artifact and says where in it, never offering the chat jump", () => {
    render(
      <Cited
        citation={{
          excerpt: "Yearly: two months free",
          source: artifactSource(
            { file: "/w/.lavish/billing/index.html", id: "art-k3j9x2qd", title: "Billing options" },
            "#plans > div:nth-of-type(2)",
          ),
        }}
        jump={true}
      />,
    );
    expect(screen.getByText("Artifact Billing options")).toBeTruthy();
    expect(screen.queryByTitle("Show the cited message")).toBeNull();
  });
});
```

- [x] **Step 2: Run them to see them fail**

Run: `bun run test src/features/chat/cite.test.ts src/features/chat/Cited.test.tsx`
Expected: FAIL: `artifactSource`, `isArtifactSource` are not exported.

- [x] **Step 3: The types and the marker** — in `web/src/features/chat/cite.ts`:

Replace the file's opening doc's marker description by adding after its example:

```
 * A part of an artifact (`features/artifacts`) is cited with its own marker: which artifact, where in it (a CSS
 * selector), its title and file; the quote and the comment follow in the same shape.
 *
 *   [cite · artifact art-k3j9x2qd · section#plans > div.card:nth-of-type(2)] What follows is about this part of the artifact "Billing options" (/abs/path/index.html); open it before answering.
```

Replace the `Citation` type and add the artifact source after `CiteSource`:

```ts
/** Where an excerpt of an artifact was cited: the artifact, its title and file as the session published them, and the selector in the page. */
export type ArtifactSource = {
  readonly kind: "artifact";
  readonly id: string;
  readonly title: string;
  readonly file: string;
  readonly selector: string;
};

/** Where an excerpt came from: a message of the conversation, or a part of an artifact. */
export type CitationSource = CiteSource | ArtifactSource;

/** `comment`: the user's words on this excerpt alone, sent under it; absent or empty for a bare citation. */
export type Citation = {
  readonly excerpt: string;
  readonly source: CitationSource;
  readonly comment?: string;
};

export function isArtifactSource(source: CitationSource): source is ArtifactSource {
  return "kind" in source;
}

/** The longest selector a marker carries. */
const SELECTOR_MAX = 200;

/**
 * `artifact`'s source at `selector`: the selector on one line and cut to `SELECTOR_MAX` characters (`html`, the whole page,
 * when it is empty), the title on one line with its double quotes made single, so the marker reads back exactly.
 */
export function artifactSource(
  artifact: { readonly id: string; readonly title: string; readonly file: string },
  selector: string,
): ArtifactSource {
  const cut = selector.replace(/\s+/gu, " ").trim().slice(0, SELECTOR_MAX);
  return {
    file: artifact.file,
    id: artifact.id,
    kind: "artifact",
    selector: cut === "" ? "html" : cut,
    title: artifact.title.replace(/\s+/gu, " ").trim().replaceAll('"', "'"),
  };
}
```

Replace `markerOf` and the `MARKER` block:

```ts
const ASK = "What follows is about this excerpt; recall its context before answering.";
const COMMENTED = "The ↳ lines under it are the user's comment on it.";
const MARKER =
  /^\[cite · from (.+?) · (\S+)(?: · (\S+))?\] What follows is about this excerpt; recall its context before answering\.( The ↳ lines under it are the user's comment on it\.)?$/u;
const ARTIFACT_MARKER =
  /^\[cite · artifact (art-[0-9a-z]+) · (.+?)\] What follows is about this part of the artifact "(.*?)" \((.*)\); open it before answering\.( The ↳ lines under it are the user's comment on it\.)?$/u;

function markerOf(source: CitationSource, commented: boolean): string {
  const tail = commented ? ` ${COMMENTED}` : "";
  if (isArtifactSource(source)) {
    return `[cite · artifact ${source.id} · ${source.selector}] What follows is about this part of the artifact "${source.title}" (${source.file}); open it before answering.${tail}`;
  }
  const at = source.at === null ? "?" : new Date(source.at).toISOString();
  const key = source.key === null ? "" : ` · ${source.key}`;
  return `[cite · from ${source.author} · ${at}${key}] ${ASK}${tail}`;
}

/** The source a marker line names, and whether it announces a comment; null for a line that is no marker. */
function readMarker(line: string): { source: CitationSource; commented: boolean } | null {
  const artifact = ARTIFACT_MARKER.exec(line);
  if (artifact !== null) {
    return {
      commented: artifact[5] !== undefined,
      source: {
        file: artifact[4] ?? "",
        id: artifact[1] ?? "",
        kind: "artifact",
        selector: artifact[2] ?? "",
        title: artifact[3] ?? "",
      },
    };
  }
  const chat = MARKER.exec(line);
  if (chat === null) {
    return null;
  }
  const when = chat[2] === "?" ? Number.NaN : Date.parse(chat[2] ?? "");
  return {
    commented: chat[4] !== undefined,
    source: { at: Number.isNaN(when) ? null : when, author: chat[1] ?? "", key: chat[3] ?? null },
  };
}
```

Replace `parseCited`'s body from `const lines` to its end:

```ts
export function parseCited(text: string): { citations: Citation[]; body: string } {
  const lines = text.split("\n");
  const citations: Citation[] = [];
  let at = 0;
  while (at < lines.length) {
    const marker = readMarker(lines[at] ?? "");
    if (marker === null) {
      break;
    }
    const quoted: string[] = [];
    let next = at + 1;
    while (next < lines.length && (lines[next] === ">" || lines[next]?.startsWith("> "))) {
      quoted.push((lines[next] ?? "").slice(2));
      next += 1;
    }
    if (quoted.length === 0) {
      break;
    }
    // Only a marker that announces a comment has one: its `↳` lines follow the quote.
    const remarks: string[] = [];
    while (
      marker.commented &&
      next < lines.length &&
      (lines[next] === "↳" || lines[next]?.startsWith("↳ "))
    ) {
      remarks.push((lines[next] ?? "").slice(2));
      next += 1;
    }
    citations.push({
      excerpt: quoted.join("\n"),
      source: marker.source,
      ...(remarks.length === 0 ? {} : { comment: remarks.join("\n") }),
    });
    at = next;
    while (at < lines.length && lines[at] === "") {
      at += 1;
    }
  }
  return citations.length === 0
    ? { body: text, citations }
    : { body: lines.slice(at).join("\n"), citations };
}
```

- [x] **Step 4: Cited draws the artifact's source** — in `web/src/features/chat/Cited.tsx`, change the import to `import { type Citation, commentOf, isArtifactSource, USER } from "./cite";` and replace the three lines computing `time`, `who`, `source` with:

```tsx
  const from = citation.source;
  const source = isArtifactSource(from)
    ? `Artifact ${from.title}`
    : `${from.author === USER ? "You" : from.author}${from.at === null ? "" : ` · ${clockTime(from.at)}`}`;
```

and the jump condition and handler:

```tsx
        {jump === true && !isArtifactSource(from) && from.key !== null ? (
          <button
            className="truncate rounded-sm underline-offset-2 outline-none hover:text-foreground hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 pointer-coarse:py-2"
            onClick={() => showCited(from.key)}
```

- [x] **Step 5: Run the tests and the gate**

Run: `bun run test src/features/chat/`
Expected: PASS.

Run: `bun run typecheck && bun run lint`
Expected: PASS (`CiteSelection.tsx`, `Message.tsx` build `CiteSource`s, assignable to the union).

- [x] **Step 6: Commit**

```bash
git add web/src/features/chat/cite.ts web/src/features/chat/cite.test.ts web/src/features/chat/Cited.tsx web/src/features/chat/Cited.test.tsx
git commit -m "feat(web): cite a part of an artifact: its source, its marker, read back as chips"
```

---

### Task 3: A queued answer replaces the unsent one, and Send can be focused

**Files:**
- Create: `web/src/features/chat/composerFocus.ts`, `web/src/features/chat/composerFocus.test.ts`
- Modify: `web/src/features/chat/cite.ts` (`PendingCitation` at `:34`, the `ComposerApi` type and default, `:141-151`), `web/src/features/chat/cite.test.ts`
- Modify: `web/src/features/chat/ComposerButtons.tsx:101-111`
- Modify: `web/src/features/chat/SessionChat.tsx` (`composerApi.cite` takes a queue key; the dock's sink hands out that function)

**Interfaces:**
- Consumes: `ComposerContext`, `useComposer`; dock PR 4's registration of `SessionChat`'s `cite` for `useCiteSink` (Global Constraints).
- Produces: `ComposerApi = { cite: (c: Citation, queueKey?: string) => void }`; `PendingCitation` gains `queueKey?: string`; `withCited(pending, c, queueKey?): PendingCitation[]` in `cite.ts`; `focusSend(root?: ParentNode): void` in `composerFocus.ts`; Send and Steer carry `data-composer-send`. `useCiteSink(session)?.(c, queueKey)` is what the artifact panel calls (Task 4); `focusSend` needs no context: it reads the document.

- [x] **Step 1: Write the failing test** — `web/src/features/chat/composerFocus.test.ts`:

```ts
import { afterEach, describe, expect, it } from "vitest";
import { focusSend } from "./composerFocus";

afterEach(() => {
  document.body.innerHTML = "";
});

describe("focusSend", () => {
  it("focuses Send when it can send", () => {
    document.body.innerHTML =
      '<textarea role="combobox" aria-label="Message"></textarea><button data-composer-send="" type="button">Send</button>';
    focusSend();
    expect(document.activeElement?.textContent).toBe("Send");
  });

  it("focuses the box while Send is disabled, so what is typed next is what is sent", () => {
    document.body.innerHTML =
      '<textarea role="combobox" aria-label="Message"></textarea><button data-composer-send="" disabled type="button">Send</button>';
    focusSend();
    expect(document.activeElement?.getAttribute("aria-label")).toBe("Message");
  });

  it("does nothing without a composer", () => {
    expect(() => focusSend()).not.toThrow();
  });
});
```

- [x] **Step 2: Run it to see it fail**

Run: `bun run test src/features/chat/composerFocus.test.ts`
Expected: FAIL: cannot resolve `./composerFocus`.

- [x] **Step 3: Write `web/src/features/chat/composerFocus.ts`**

```ts
/** Send, or Steer while a turn runs: the composer's one primary button (`ComposerButtons`). */
const SEND = "button[data-composer-send]:not(:disabled)";
const BOX = 'textarea[role="combobox"][aria-label="Message"]';

/**
 * Moves the focus to the composer's Send, which never sends by itself; to its box while Send cannot send (nothing typed
 * or cited yet). An artifact's `window.lavish.sendQueuedPrompts()` asks for this (spec §4).
 */
export function focusSend(root: ParentNode = document): void {
  (root.querySelector<HTMLElement>(SEND) ?? root.querySelector<HTMLElement>(BOX))?.focus();
}
```

- [x] **Step 4: Mark Send, widen the context** — in `ComposerButtons.tsx`, add `data-composer-send=""` to the last `InputGroupButton` (the one with `aria-label={busy ? "Steer" : "Send"}`).

In `cite.ts`, the `ComposerApi` block becomes (its default stays a no-op):

```ts
/** The chat page's composer, for whatever else on the page puts a citation in it. */
type ComposerApi = {
  /** Add `c` to the next message, and focus the box; a `queueKey` replaces an unsent citation queued under the same one. */
  readonly cite: (c: Citation, queueKey?: string) => void;
};

export const ComposerContext = createContext<ComposerApi>({ cite: () => undefined });
```

- [x] **Step 4b: An answer queued again replaces the unsent one** — lavish's rule: "pass `queueKey` (or `data-lavish-question`) when multiple pre-send updates should replace the prior unsent answer for the same question" (`dist/cli.mjs:232`), and its SDK derives a `_lavishQueueKey` for a form answer (`cli.mjs:5281`, `6100`). In `cite.ts`, `PendingCitation` (`:34`) becomes `Citation & { readonly id: string; readonly queueKey?: string }` and, after `toPending`, add (`toPending` keeps its one parameter: `Composer.test.tsx:131` maps it over a list):

```ts
/**
 * `pending` with `c` added at the end; a citation queued under the same `queueKey` as one already waiting replaces it,
 * in its place (lavish's rule for a question answered again before Send).
 */
export function withCited(
  pending: readonly PendingCitation[],
  c: Citation,
  queueKey?: string,
): PendingCitation[] {
  const next: PendingCitation = { ...toPending(c), ...(queueKey === undefined ? {} : { queueKey }) };
  const at = queueKey === undefined ? -1 : pending.findIndex((p) => p.queueKey === queueKey);
  return at === -1 ? [...pending, next] : pending.map((p, i) => (i === at ? next : p));
}
```

and to `cite.test.ts` (importing `withCited`):

```ts
describe("withCited", () => {
  const cited = (excerpt: string): Citation => ({ excerpt, source: main.source });

  it("adds at the end, and replaces in place a citation queued under the same key", () => {
    const first = withCited([], cited("a"), "art-1:plan");
    const two = withCited(first, cited("b"));
    const again = withCited(two, cited("c"), "art-1:plan");
    expect(again.map((p) => p.excerpt)).toEqual(["c", "b"]);
    expect(again[0]?.id).not.toBe(first[0]?.id);
    expect(withCited(again, cited("d"), "art-2:plan").map((p) => p.excerpt)).toEqual(["c", "b", "d"]);
  });
});
```

- [x] **Step 5: The chat's `cite` takes a queue key** — in `web/src/features/chat/SessionChat.tsx`: import `withCited` from `./cite` (in place of `toPending`, which `SessionChat` no longer uses); `composerApi` becomes

```ts
  const composerApi = useMemo(
    () => ({
      cite: (c: Citation, queueKey?: string) => setCited((now) => withCited(now, c, queueKey)),
    }),
    [],
  );
```

The provider stays where it is, around `Transcript`, `Queued` and `Composer`. This is the function dock PR 4 registers for `useCiteSink` (find the registration in `SessionChat.tsx` by grepping `useCiteSink` or the registry it feeds): if it registers another function, give that one this body. Where the sink's type is declared, widen `(c: Citation) => void` to `(c: Citation, queueKey?: string) => void`.

- [x] **Step 6: Run the tests and the gate**

Run: `bun run test src/features/chat/`
Expected: PASS.

Run: `bun run typecheck && bun run lint`
Expected: PASS.

- [x] **Step 7: Commit**

```bash
git add web/src/features/chat/
git commit -m "feat(web): a queued answer replaces the unsent one; focusSend moves to Send without sending"
```

---
### Task 4: Cite a passage or an element: the popover over the frame

**Files:**
- Create: `web/src/features/artifacts/useCiting.ts`, `web/src/features/artifacts/ArtifactCite.tsx`, `web/src/features/artifacts/openChat.ts`
- Modify: `web/src/features/chat/CiteSelection.tsx:8-10` (`FIELD_WIDTH`, `FIELD_ROOM`), `:80-84` (`clamp`), `:86-91` (`CLIP`): all four exported
- Modify: `web/src/features/artifacts/ArtifactFrameView.tsx`, `web/src/features/artifacts/ArtifactPanel.tsx`
- Test: `web/src/features/artifacts/ArtifactPanel.test.tsx`

**Interfaces:**
- Consumes: PR 3's `ArtifactPanel` (and its `DockRow`), `ArtifactFrameView`, `readFrameMessage`; Task 1's `FrameMessage` (`overlord:selection`, `overlord:element`, `overlord:unselect`), `CITE_ELEMENT`; Task 2's `artifactSource`; the dock's `useCiteSink(session)` with Task 3's widened `cite`; `CommentField`; `Toggle`.
- Produces:
  - `useCiting({ artifact, title, open, frame })` → `{ citing: boolean; setCiting: (on: boolean) => void; onMessage: (m: FrameMessage) => void; pick: Pick | null; startWriting: () => void; cancel: () => void; reloaded: () => void; save: (comment: string) => void; chatless: boolean }` where `artifact: ArtifactView | undefined`, `title: string`, `open: boolean` (the review is open), `frame: RefObject<HTMLIFrameElement | null>`; `chatless` is true once the artifact is known and its session's chat is not mounted (the sink is null); `type Pick = { seq; kind: "selection" | "element"; picked: Picked; frame: { height; width }; at: ScrollPos; now: ScrollPos; writing: boolean }`; `type ScrollPos = { x: number; y: number }`. `reloaded` is what a load of the page does to a pick: it drops a Cite button (the page it stood under is gone) and keeps an open comment field, so a typed comment survives the reload a tab's return brings (PR 3, Spec correction 10).
  - `useOpenChat(session: string | undefined): () => void` (openChat.ts): navigates to `/sessions/<session>` keeping the whole search (`project`, and `artifact=<id>`, so the dock keeps the tab); a no-op without a session.
  - `ArtifactCite({ pick, chat, onWrite, onCancel, onSave })`, `chat: { session: string; open: () => void } | null`: the Cite button (a selection, until pressed) or the comment field, clipped to the frame's box at `z-pane-popover`; with a `chat`, pressing Cite (or an element pick) shows "<session>'s chat isn't open" with "Open <session>'s chat" instead of the field.
  - `ArtifactFrameView` gains props `citing: boolean` (posted to the bridge as `overlord:citeElement {on}` when it changes and after each load) and `onLoad: () => void` (stable; called after each load).

- [x] **Step 1: Share the popover's geometry** — in `web/src/features/chat/CiteSelection.tsx`, add `export` to `const FIELD_WIDTH`, `const FIELD_ROOM`, `function clamp` and `const CLIP`.

- [x] **Step 2: Write the failing tests** — in `web/src/features/artifacts/ArtifactPanel.test.tsx` (PR 3's), add `beforeEach` to the vitest import and `import type { Citation } from "@/features/chat/cite";`; add module-level mocks and a `picked` fixture. The panel is tested apart from the dock and the router, so the dock's `useCiteSink` and the router's `useNavigate` are replaced; `renderPanel` is PR 3's, unchanged:

```tsx
const cite = vi.fn<(c: Citation, queueKey?: string) => void>();
const navigate = vi.fn();
/** What the dock's `useCiteSink` answers for Ann's chat: its `cite`, or null while that chat is not mounted. */
let sink: typeof cite | null = cite;

vi.mock("@/features/dock/store", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/features/dock/store")>()),
  useCiteSink: () => sink,
}));
vi.mock("@tanstack/react-router", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-router")>()),
  useNavigate: () => navigate,
}));

const PICKED = { rect: { height: 18, width: 120, x: 40, y: 200 }, selector: "#plans", tag: "p", text: "Two months free" };

/** The page posts `data` from the current load until the panel (which waits for the artifact's record) takes it. */
async function say(frame: HTMLIFrameElement, data: Record<string, unknown>, until: () => void): Promise<void> {
  await waitFor(() => {
    fromFrame(frame, { artifact_load_token: "tok-1", ...data });
    until();
  });
}

beforeEach(() => {
  cite.mockReset();
  navigate.mockReset();
  sink = cite;
});
```

Add the cases:

```tsx
describe("citing from the page", () => {
  it("offers Cite under a selection, takes a comment and puts the cited part in the composer", async () => {
    routes();
    renderPanel();
    const frame = await frameEl();
    await say(frame, { ...PICKED, type: "overlord:selection" }, () =>
      expect(screen.getByRole("button", { name: "Cite" })).toBeInTheDocument(),
    );
    await userEvent.click(screen.getByRole("button", { name: "Cite" }));
    await userEvent.type(
      screen.getByRole("textbox", { name: "Comment on the cited part of the artifact" }),
      "Yearly is the draw",
    );
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(cite).toHaveBeenCalledExactlyOnceWith({
      comment: "Yearly is the draw",
      excerpt: "Two months free",
      source: {
        file: "/w/.lavish/billing/index.html",
        id: ID,
        kind: "artifact",
        selector: "#plans",
        title: "Billing options",
      },
    });
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("cites bare when the comment is left empty, and drops the Cite button when the page drops the selection", async () => {
    routes();
    renderPanel();
    const frame = await frameEl();
    await say(frame, { ...PICKED, type: "overlord:selection" }, () =>
      expect(screen.getByRole("button", { name: "Cite" })).toBeInTheDocument(),
    );
    fromFrame(frame, { artifact_load_token: "tok-1", type: "overlord:unselect" });
    await waitFor(() => expect(screen.queryByRole("button", { name: "Cite" })).toBeNull());
    await say(frame, { ...PICKED, type: "overlord:selection" }, () =>
      expect(screen.getByRole("button", { name: "Cite" })).toBeInTheDocument(),
    );
    await userEvent.click(screen.getByRole("button", { name: "Cite" }));
    fromFrame(frame, { artifact_load_token: "tok-1", type: "overlord:unselect" });
    expect(screen.getByRole("textbox", { name: "Comment on the cited part of the artifact" })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(cite).toHaveBeenCalledOnce();
    expect(cite.mock.calls[0]?.[0]).not.toHaveProperty("comment");
  });

  it("opens the comment field at once on a cited element, and keeps its Escape from the dock", async () => {
    routes();
    const dock = vi.fn();
    renderPanel((panel) => <div onKeyDown={dock}>{panel}</div>);
    const frame = await frameEl();
    await say(frame, { ...PICKED, selector: "#plans > div:nth-of-type(2)", type: "overlord:element" }, () =>
      expect(screen.getByRole("textbox", { name: "Comment on the cited part of the artifact" })).toBeInTheDocument(),
    );
    await userEvent.keyboard("{Escape}");
    expect(cite).not.toHaveBeenCalled();
    expect(dock).not.toHaveBeenCalled();
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("offers the session's chat while none is mounted, and cites nothing meanwhile", async () => {
    routes();
    sink = null;
    renderPanel();
    const frame = await frameEl();
    await say(frame, { ...PICKED, selector: "#plans > div:nth-of-type(2)", type: "overlord:element" }, () =>
      expect(screen.getByRole("button", { name: "Open Ann's chat" })).toBeInTheDocument(),
    );
    expect(screen.queryByRole("textbox")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Open Ann's chat" }));
    expect(navigate).toHaveBeenCalledWith({ params: { name: "Ann" }, search: true, to: "/sessions/$name" });
    expect(cite).not.toHaveBeenCalled();
  });

  it("switches Cite element on and off in the page, again after a reload", async () => {
    routes();
    renderPanel();
    const frame = await frameEl();
    const post = vi.spyOn(frame.contentWindow as Window, "postMessage");
    await userEvent.click(screen.getByRole("button", { name: "Cite element" }));
    expect(post).toHaveBeenCalledWith({ on: true, type: "overlord:citeElement" }, "*");
    post.mockClear();
    fireEvent.load(frame);
    expect(post).toHaveBeenCalledWith({ on: true, type: "overlord:citeElement" }, "*");
    await userEvent.click(screen.getByRole("button", { name: "Cite element" }));
    expect(post).toHaveBeenLastCalledWith({ on: false, type: "overlord:citeElement" }, "*");
  });

  it("keeps an open comment field across a reload of the page, and drops a Cite button the reload outdated", async () => {
    routes();
    renderPanel();
    const frame = await frameEl();
    await say(frame, { ...PICKED, selector: "#plans > div:nth-of-type(2)", type: "overlord:element" }, () =>
      expect(screen.getByRole("textbox", { name: "Comment on the cited part of the artifact" })).toBeInTheDocument(),
    );
    fireEvent.load(frame);
    expect(screen.getByRole("textbox", { name: "Comment on the cited part of the artifact" })).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await say(frame, { ...PICKED, type: "overlord:selection" }, () =>
      expect(screen.getByRole("button", { name: "Cite" })).toBeInTheDocument(),
    );
    fireEvent.load(frame);
    expect(screen.queryByRole("button", { name: "Cite" })).toBeNull();
  });

  it("takes nothing from an ended review: no Cite element, a selection ignored", async () => {
    routes("ended");
    renderPanel();
    const frame = await frameEl();
    await screen.findByText(/This review has ended/u);
    expect(screen.queryByRole("button", { name: "Cite element" })).toBeNull();
    fromFrame(frame, { ...PICKED, artifact_load_token: "tok-1", type: "overlord:selection" });
    expect(screen.queryByRole("button", { name: "Cite" })).toBeNull();
  });
});
```

(`toHaveBeenCalledExactlyOnceWith` is vitest 3's; use `expect(cite).toHaveBeenCalledOnce(); expect(cite).toHaveBeenCalledWith({...})` if the installed vitest 5.1 lacks it — it has it.)

- [x] **Step 3: Run them to see them fail**

Run: `bun run test src/features/artifacts/ArtifactPanel.test.tsx`
Expected: FAIL: no Cite button, no Cite element toggle.

- [x] **Step 4: Write `web/src/features/artifacts/openChat.ts` and `web/src/features/artifacts/useCiting.ts`**

```ts
import { useNavigate } from "@tanstack/react-router";

/**
 * Takes the user to `session`'s chat, keeping the search (the workspace, and `artifact=<id>`: the dock keeps the Artifacts
 * tab open across the page change, and the pick waiting in the panel with it).
 */
export function useOpenChat(session: string | undefined): () => void {
  const navigate = useNavigate();
  return () => {
    if (session !== undefined) {
      void navigate({ params: { name: session }, search: true, to: "/sessions/$name" });
    }
  };
}
```

```ts
import { type RefObject, useCallback, useRef, useState } from "react";
import { artifactSource } from "@/features/chat/cite";
import { useCiteSink } from "@/features/dock/DockProvider";
import type { ArtifactView } from "./api";
import { ELEMENT as ELEMENT_REPORT, SELECTION, UNSELECT } from "./kit/messages";
import { type FrameMessage, SCROLL } from "./lavishProtocol";
import type { Picked } from "./kit/messages";

/** A page's scroll position, in CSS pixels. */
export type ScrollPos = { readonly x: number; readonly y: number };

/** What the user picked in the page and where the popover stands for it. */
export type Pick = {
  /** Tells one pick from the next, so a new one starts the popover afresh. */
  readonly seq: number;
  readonly kind: "selection" | "element";
  readonly picked: Picked;
  /** The frame's size when it was picked. */
  readonly frame: { readonly height: number; readonly width: number };
  /** The page's scroll when it was picked, and now: the popover follows the text as the page scrolls. */
  readonly at: ScrollPos;
  readonly now: ScrollPos;
  /** The comment field is open (a selection starts with a Cite button, an element with the field). */
  readonly writing: boolean;
};

/**
 * Citing from an artifact's page (spec §4): the bridge's selection and element reports become a `Pick`, which
 * `ArtifactCite` draws as a popover; saving it hands the cited part to the authoring session's composer through the
 * dock's `useCiteSink`. Only an open review takes a cite, and only once its record is known (the marker names its
 * file). `chatless` says the session's chat is not mounted, so there is no composer to hand it to.
 */
export function useCiting({
  artifact,
  title,
  open,
  frame,
}: {
  readonly artifact: ArtifactView | undefined;
  readonly title: string;
  readonly open: boolean;
  readonly frame: RefObject<HTMLIFrameElement | null>;
}) {
  // No session has an empty name: until the record is read, the sink is null and nothing can be cited anyway.
  const sink = useCiteSink(artifact?.session ?? "");
  const [pick, setPick] = useState<Pick | null>(null);
  const [citing, setCiting] = useState(false);
  const scroll = useRef<ScrollPos>({ x: 0, y: 0 });
  const seq = useRef(0);
  const onMessage = useCallback(
    (message: FrameMessage) => {
      if (message.type === SCROLL) {
        scroll.current = { x: message.x, y: message.y };
        setPick((now) => (now === null ? now : { ...now, now: scroll.current }));
      } else if (message.type === UNSELECT) {
        setPick((now) => (now === null || now.writing ? now : null));
      } else if ((message.type === SELECTION || message.type === ELEMENT_REPORT) && open && artifact !== undefined) {
        const box = frame.current?.getBoundingClientRect();
        seq.current += 1;
        setPick({
          at: scroll.current,
          frame: { height: box?.height ?? 0, width: box?.width ?? 0 },
          kind: message.type === ELEMENT_REPORT ? "element" : "selection",
          now: scroll.current,
          picked: { rect: message.rect, selector: message.selector, tag: message.tag, text: message.text },
          seq: seq.current,
          writing: message.type === ELEMENT_REPORT,
        });
      }
    },
    [artifact, frame, open],
  );
  const save = (comment: string): void => {
    if (pick !== null && artifact !== undefined && sink !== null) {
      sink({
        excerpt: pick.picked.text,
        source: artifactSource({ file: artifact.file, id: artifact.id, title }, pick.picked.selector),
        ...(comment === "" ? {} : { comment }),
      });
    }
    setPick(null);
  };
  const cancel = useCallback(() => setPick(null), []);
  const reloaded = useCallback(() => setPick((now) => (now === null || now.writing ? now : null)), []);
  return {
    cancel,
    chatless: artifact !== undefined && sink === null,
    citing: citing && open,
    onMessage,
    pick,
    reloaded,
    save,
    setCiting,
    startWriting: () => setPick((now) => (now === null ? now : { ...now, writing: true })),
  };
}
```

Tidy the imports (`Picked` with the other `./kit/messages` names) and rename `ELEMENT_REPORT` to `ELEMENT` as `bun run lint` asks.

- [x] **Step 5: Write `web/src/features/artifacts/ArtifactCite.tsx`**

```tsx
import { cn } from "cn";
import { TextQuoteIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { CLIP, clamp, FIELD_ROOM, FIELD_WIDTH } from "@/features/chat/CiteSelection";
import { CommentField } from "@/features/chat/CommentField";
import type { Pick } from "./useCiting";

/** Room under a selection for the Cite button, in px. */
const BUTTON_ROOM = 44;

/** The authoring session's chat when it is not mounted: where the cited part cannot go yet, and the way to it. */
export type ChatToOpen = { readonly session: string; readonly open: () => void };

/**
 * What a pick in the artifact's page opens, over the frame (`CiteSelection`'s look, at `--z-pane-popover`, clipped to
 * the frame's box so it never draws past the panel): a Cite button under a selection, which becomes the comment field
 * when pressed, and the field itself for a cited element. Save puts the part in the composer with the comment (none when
 * left empty); Cancel, or Escape, drops it. With a `chat` to open (the session's chat is not mounted) the field is
 * replaced by that offer, the pick kept: the dock keeps this panel across the page change. The popover follows the text
 * as the page scrolls and hides while the text is out of view, its draft kept. Its Escape stops here: the dock's
 * Escape (Full screen) is not this one.
 */
export function ArtifactCite({
  pick,
  chat,
  onWrite,
  onCancel,
  onSave,
}: {
  readonly pick: Pick;
  readonly chat: ChatToOpen | null;
  readonly onWrite: () => void;
  readonly onCancel: () => void;
  readonly onSave: (comment: string) => void;
}) {
  const { frame, picked } = pick;
  const width = frame.width > 0 ? frame.width : FIELD_WIDTH + 16;
  const top = picked.rect.y + pick.at.y - pick.now.y;
  const bottom = top + picked.rect.height;
  const centre = picked.rect.x + picked.rect.width / 2 + pick.at.x - pick.now.x;
  const away = frame.height > 0 && (bottom < 0 || top > frame.height);
  if (pick.writing) {
    const below = frame.height - bottom >= FIELD_ROOM;
    return (
      <div className={CLIP}>
        <div
          className={cn(
            "pointer-events-auto absolute -translate-x-1/2 rounded-lg bg-popover p-2 text-popover-foreground shadow-md ring-1 ring-foreground/10",
            away && "invisible",
          )}
          inert={away}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.stopPropagation();
              if (chat !== null) {
                onCancel();
              }
            }
          }}
          style={{
            left: clamp(centre, FIELD_WIDTH, width),
            width: Math.min(FIELD_WIDTH, width - 16),
            ...(below ? { top: bottom + 6 } : { bottom: frame.height - top + 6 }),
          }}
        >
          {chat === null ? (
            <CommentField
              label="Comment on the cited part of the artifact"
              onCancel={onCancel}
              onSave={onSave}
            />
          ) : (
            <div className="flex flex-col gap-2">
              <p className="text-sm">{chat.session}'s chat isn't open, so there is nowhere to put this yet.</p>
              <div className="flex justify-end gap-2">
                <Button onClick={onCancel} size="sm" variant="ghost">
                  Cancel
                </Button>
                {/* biome-ignore lint/a11y/noAutofocus: the offer is the popover's one action, opened on a click */}
                <Button autoFocus onClick={chat.open} size="sm">
                  Open {chat.session}'s chat
                </Button>
              </div>
            </div>
          )}
        </div>
      </div>
    );
  }
  const below = frame.height - bottom >= BUTTON_ROOM;
  return (
    <div className={CLIP}>
      <Button
        className={cn(
          "pointer-events-auto absolute -translate-x-1/2 shadow-md pointer-coarse:h-11",
          away && "invisible",
        )}
        inert={away}
        onClick={onWrite}
        size="sm"
        style={{ left: clamp(centre, 80, width), top: below ? bottom + 6 : top - 38 }}
        variant="outline"
      >
        <TextQuoteIcon aria-hidden="true" />
        Cite
      </Button>
    </div>
  );
}
```

If the repo's lint config has no `noAutofocus` rule (or names it differently), drop the `biome-ignore` comment and keep `autoFocus`; if it forbids `autoFocus` outright, focus the button from a ref in an effect.

- [x] **Step 6: The frame tells the bridge** — in `web/src/features/artifacts/ArtifactFrameView.tsx` (PR 3's): import `CITE_ELEMENT` with `SCHEME` from `./kit/messages`; add props to the destructuring and type:

```tsx
  citing,
  onLoad,
```

```tsx
  /** Cite element is on: the bridge outlines the hovered element and reports a click on it. */
  readonly citing: boolean;
  /** Called after each load of the page, a reload included; stable across renders. */
  readonly onLoad: () => void;
```

add after the scheme effect:

```tsx
  useEffect(() => {
    postToFrame(frame.current?.contentWindow ?? null, { on: citing, type: CITE_ELEMENT });
  }, [frame, citing]);
```

and in `loaded`, before `loads.current += 1`:

```tsx
    postToFrame(win, { on: citing, type: CITE_ELEMENT });
```

and after `loads.current += 1;`: `onLoad();`. Update the component doc: "…on each load it tells the page the scheme and whether Cite element is on, switches lavish's own card off…".

- [x] **Step 7: The panel** — in `web/src/features/artifacts/ArtifactPanel.tsx` (PR 3's: a `DockRow`, the banner, the frame):

Imports: add `MousePointerClickIcon` to the lucide list; `import { Toggle } from "@/components/ui/toggle";`, `import { ArtifactCite } from "./ArtifactCite";`, `import { useOpenChat } from "./openChat";`, `import { useCiting } from "./useCiting";`.

In `ArtifactPanel`, replace PR 3's `onMessage` with:

```tsx
  const state = artifact?.state ?? view.frame?.state ?? null;
  const title = named ?? view.frame?.title ?? artifact?.title ?? artifactId;
  const citing = useCiting({ artifact, frame, open: state === "open", title });
  const openChat = useOpenChat(artifact?.session);
  const { onMessage: onCite } = citing;
  const onMessage = useCallback(
    (message: FrameMessage) => {
      if (message.type === DOCUMENT_META) {
        setNamed(message.title ?? null);
      } else {
        onCite(message);
      }
    },
    [onCite],
  );
```

(move the `state` and `title` lines above it; delete PR 3's old `onMessage`.) The `DockRow`'s `actions` becomes (Cite element first, End review as PR 3 left it, both only while the review is open):

```tsx
        actions={
          state === "open" ? (
            <>
              <Toggle
                aria-label="Cite element"
                onPressedChange={citing.setCiting}
                pressed={citing.citing}
                size="sm"
                title="Click an element of the page to cite it"
              >
                <MousePointerClickIcon aria-hidden="true" />
                Cite element
              </Toggle>
              <Button disabled={end.isPending} onClick={() => end.mutate()} size="sm" variant="ghost">
                End review
              </Button>
            </>
          ) : null
        }
```

Replace the `ArtifactFrameView` block by a wrapper that also holds the popover:

```tsx
      {view.frame === undefined ? null : (
        <div className="relative flex min-h-0 flex-1 flex-col">
          <ArtifactFrameView
            citing={citing.citing}
            frame={frame}
            onLoad={citing.reloaded}
            onMessage={onMessage}
            scheme={scheme}
            src={view.frame.src}
            title={`Artifact: ${title}`}
          />
          {citing.pick === null ? null : (
            <ArtifactCite
              chat={
                citing.chatless && artifact !== undefined ? { open: openChat, session: artifact.session } : null
              }
              key={citing.pick.seq}
              onCancel={citing.cancel}
              onSave={citing.save}
              onWrite={citing.startWriting}
              pick={citing.pick}
            />
          )}
        </div>
      )}
```

(The iframe is `flex-1` inside the wrapper, so the popover's clip, `absolute inset-0`, is the frame's own box.)

- [x] **Step 8: Run the tests and the gate**

Run: `bun run test src/features/artifacts/ src/features/chat/CiteSelection.test.tsx`
Expected: PASS.

Run: `bun run typecheck && bun run lint`
Expected: PASS.

- [x] **Step 9: Commit**

```bash
git add web/src/features/artifacts/ web/src/features/chat/CiteSelection.tsx
git commit -m "feat(web): cite a passage or an element of an artifact in the chat's own popover"
```

---

### Task 5: A form's answer becomes a pending citation

**Files:**
- Modify: `web/src/features/artifacts/useCiting.ts`, `web/src/features/artifacts/ArtifactPanel.tsx`
- Test: `web/src/features/artifacts/ArtifactPanel.test.tsx`

**Interfaces:**
- Consumes: Task 4's `useCiting` (and its sink), `useOpenChat`, Task 1's `lavish:queuePrompt` / `lavish:sendQueuedPrompts` messages, Task 3's `focusSend` (it reads the document, no context).
- Produces: a `lavish:queuePrompt {prompt}` of an open review hands the sink a citation `{excerpt: prompt.text, comment: prompt.prompt, source: artifactSource(…, prompt.selector)}`, queued under `<artifact id>:<prompt._lavishQueueKey>` when lavish gave the answer a key, so an answer given again replaces the unsent one (Task 3, Step 4b); with no chat mounted (a null sink) it queues nothing and the panel says so, under its `DockRow`, offering "Open <session>'s chat"; `lavish:sendQueuedPrompts` focuses Send and sends nothing. `useCiting` also returns `waiting: boolean` and `dismissWaiting: () => void`.

- [x] **Step 1: Write the failing tests** — in `ArtifactPanel.test.tsx`, add `const focusSend = vi.fn();` and `vi.mock("@/features/chat/composerFocus", () => ({ focusSend: () => focusSend() }));` beside Task 4's mocks, `focusSend.mockReset();` to its `beforeEach`, and in `describe("citing from the page", …)`:

```tsx
  it("queues a form's answer as a citation: its text, its selector, its answer with the context data as the comment", async () => {
    routes();
    renderPanel();
    const frame = await frameEl();
    const prompt = {
      prompt: 'Pick: Yearly\n\nContext data:\n{\n  "plan": "Yearly"\n}',
      selector: "form > button",
      tag: "button",
      text: "Queue my pick",
      uid: "u1",
    };
    await say(frame, { prompt, type: "lavish:queuePrompt" }, () => expect(cite).toHaveBeenCalled());
    expect(cite).toHaveBeenCalledWith({
      comment: prompt.prompt,
      excerpt: "Queue my pick",
      source: {
        file: "/w/.lavish/billing/index.html",
        id: ID,
        kind: "artifact",
        selector: "form > button",
        title: "Billing options",
      },
    });
  });

  it("replaces the unsent answer when the page queues one again under the same key: the key goes with it, held per artifact", async () => {
    routes();
    renderPanel();
    const frame = await frameEl();
    const prompt = { _lavishQueueKey: "plan", prompt: "Pick: Yearly", selector: "form > button", text: "Queue my pick" };
    await say(frame, { prompt, type: "lavish:queuePrompt" }, () => expect(cite).toHaveBeenCalled());
    expect(cite).toHaveBeenCalledWith(expect.objectContaining({ comment: "Pick: Yearly" }), `${ID}:plan`);
  });

  it("cites a form's answer with no selector against the whole page", async () => {
    routes();
    renderPanel();
    const frame = await frameEl();
    await say(frame, { prompt: { prompt: "Yes" }, type: "lavish:queuePrompt" }, () => expect(cite).toHaveBeenCalled());
    expect(cite.mock.calls[0]?.[0]).toMatchObject({ excerpt: "", source: { selector: "html" } });
  });

  it("only moves the focus to Send when the page asks for its answers to go", async () => {
    routes();
    renderPanel();
    const frame = await frameEl();
    await say(frame, { type: "lavish:sendQueuedPrompts" }, () => expect(focusSend).toHaveBeenCalledOnce());
    expect(cite).not.toHaveBeenCalled();
  });

  it("says so when a form's answer has no chat to go to, offers the chat, and queues nothing", async () => {
    routes();
    sink = null;
    renderPanel();
    const frame = await frameEl();
    await say(frame, { prompt: { prompt: "Yes" }, type: "lavish:queuePrompt" }, () =>
      expect(screen.getByText(/Ann's chat isn't open, so that answer wasn't queued/u)).toBeInTheDocument(),
    );
    await userEvent.click(screen.getByRole("button", { name: "Open Ann's chat" }));
    expect(navigate).toHaveBeenCalledWith({ params: { name: "Ann" }, search: true, to: "/sessions/$name" });
    await userEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByText(/wasn't queued/u)).toBeNull();
    expect(cite).not.toHaveBeenCalled();
  });

  it("takes no form answer from an ended review", async () => {
    routes("ended");
    renderPanel();
    const frame = await frameEl();
    await screen.findByText(/This review has ended/u);
    fromFrame(frame, { artifact_load_token: "tok-1", prompt: { prompt: "Yes" }, type: "lavish:queuePrompt" });
    fromFrame(frame, { artifact_load_token: "tok-1", type: "lavish:sendQueuedPrompts" });
    expect(cite).not.toHaveBeenCalled();
    expect(focusSend).not.toHaveBeenCalled();
  });
```

- [x] **Step 2: Run them to see them fail**

Run: `bun run test src/features/artifacts/ArtifactPanel.test.tsx`
Expected: FAIL: `cite` never called, `focusSend` never called, no "Open Ann's chat" offer for the answer.

- [x] **Step 3: Handle the two messages** — in `web/src/features/artifacts/useCiting.ts`: import `QUEUE_PROMPT`, `SEND_QUEUED_PROMPTS` with `SCROLL` from `./lavishProtocol` and `focusSend` from `@/features/chat/composerFocus`; add `const [unsent, setUnsent] = useState(false);` beside the other state; split the callback's tail into a helper to keep it simple, and add two branches in `onMessage` before the selection branch:

```ts
      } else if (message.type === QUEUE_PROMPT) {
        if (open && artifact !== undefined) {
          if (sink === null) {
            setUnsent(true);
          } else {
            const { prompt } = message;
            const answer = {
              comment: prompt.prompt,
              excerpt: prompt.text ?? "",
              source: artifactSource({ file: artifact.file, id: artifact.id, title }, prompt.selector ?? ""),
            };
            // The key is the page's own: held per artifact, it makes a repeated answer replace the unsent one.
            const key = prompt._lavishQueueKey;
            if (key === undefined || key === "") {
              sink(answer);
            } else {
              sink(answer, `${artifact.id}:${key}`);
            }
          }
        }
      } else if (message.type === SEND_QUEUED_PROMPTS) {
        if (open) {
          focusSend();
        }
```

(dependency list of the `useCallback` gains `sink`, `title`.) `focusSend` reads the document: with the chat mounted it finds Send, without one it finds nothing. Return two more values: `waiting: unsent && sink === null` (a form's answer found no chat, and none has mounted since) and `dismissWaiting: () => setUnsent(false)`. If `bun run lint` flags the callback's size, extract `onPrompt(message)` and `onPick(message)` helpers inside the hook, same behaviour.

- [x] **Step 4: Say so in the panel** — in `ArtifactPanel.tsx`, after the closed-review banner and before the error block, add:

```tsx
      {citing.waiting && artifact !== undefined ? (
        <div
          className="flex shrink-0 items-center gap-2 border-border-faint border-b bg-muted px-4 py-1.5 text-muted-foreground text-xs"
          role="status"
        >
          <span className="min-w-0 flex-1">
            {artifact.session}'s chat isn't open, so that answer wasn't queued. Open it, then answer again.
          </span>
          <Button onClick={openChat} size="sm" variant="ghost">
            Open {artifact.session}'s chat
          </Button>
          <Button onClick={citing.dismissWaiting} size="sm" variant="ghost">
            Dismiss
          </Button>
        </div>
      ) : null}
```

The banner goes by itself once the chat mounts (`waiting` is false while a sink exists).

- [x] **Step 5: Run the tests and the gate**

Run: `bun run test src/features/artifacts/`
Expected: PASS.

Run: `bun run typecheck && bun run lint`
Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add web/src/features/artifacts/
git commit -m "feat(web): an artifact form's answer queues as a citation; its send request focuses Send"
```

---
### Task 6: A sent citation's chip opens the artifact at the cited part

**Files:**
- Create: `web/src/features/artifacts/opener.ts`
- Modify: `web/src/features/artifacts/ArtifactFrameView.tsx`, `web/src/features/artifacts/ArtifactPanel.tsx`
- Modify: `web/src/features/chat/Cited.tsx`
- Test: `web/src/features/artifacts/ArtifactPanel.test.tsx`, `web/src/features/chat/Cited.test.tsx`

**Interfaces:**
- Consumes: Task 1's `REVEAL_ELEMENT` and `ToFrame`'s `lavish:revealElement`; Task 2's `isArtifactSource` and `ArtifactSource`; the dock's `useDock` with `openArtifact(id)` (PR 3 Global Constraints): a chip opens its artifact in the Artifacts tab from any page, whichever chat shows the message.
- Produces: in `opener.ts`, `type Reveal = { readonly id: string; readonly selector: string; readonly seq: number }`, `revealArtifact(id, selector)` (a request to show a part of artifact `id`), `consumeReveal(seq)`, `useReveal(id): Reveal | null`, `useArtifactOpener(): (id: string, selector: string) => void` (the dock's `openArtifact`, then a reveal request); `ArtifactFrameView` takes `reveal: Reveal | null`, posts `lavish:revealElement {selector}` once the page has loaded and takes the request off; `ArtifactPanel` reads `useReveal(artifactId)`; `Cited` draws an artifact citation's source line as a button calling the opener.

- [x] **Step 1: Write the failing tests** — in `web/src/features/chat/Cited.test.tsx` (`vi` is already imported), mock the dock's store (a transcript renders a citation without the dock's provider, and only an artifact chip needs the store) and extend the artifact `describe`:

```tsx
import { useReveal } from "@/features/artifacts/opener";

const openArtifact = vi.fn();
vi.mock("@/features/dock/store", () => ({
  useDock: (select: (dock: { openArtifact: typeof openArtifact }) => unknown) => select({ openArtifact }),
}));

/** What a chip asked the open artifact to show. */
function Revealed() {
  const reveal = useReveal("art-k3j9x2qd");
  return <output data-testid="revealed">{reveal?.selector ?? "none"}</output>;
}
```

with `openArtifact.mockReset();` in the file's `beforeEach` (add one if absent), and:

```tsx
  const source = artifactSource(
    { file: "/w/.lavish/billing/index.html", id: "art-k3j9x2qd", title: "Billing options" },
    "#plans > div:nth-of-type(2)",
  );

  it("opens the artifact in the dock at the cited part when the source line is pressed, in a sent message", async () => {
    render(
      <>
        <Cited citation={{ excerpt: "Two months free", source }} jump={true} />
        <Revealed />
      </>,
    );
    await userEvent.click(screen.getByRole("button", { name: "Artifact Billing options" }));
    expect(openArtifact).toHaveBeenCalledWith("art-k3j9x2qd");
    expect(screen.getByTestId("revealed").textContent).toBe("#plans > div:nth-of-type(2)");
  });

  it("draws the source as text in the composer, where nothing opens it", () => {
    render(<Cited citation={{ excerpt: "Two months free", source }} />);
    expect(screen.queryByRole("button", { name: "Artifact Billing options" })).toBeNull();
    expect(screen.getByText("Artifact Billing options")).toBeTruthy();
  });
```

(Remove the `source` literal from the Task 2 case in favour of this shared one, or keep both: the Task 2 case still passes.)

In `web/src/features/artifacts/ArtifactPanel.test.tsx` (PR 3's, with Task 4's mocks), add `act` to the Testing Library import and `import { revealArtifact } from "./opener";`, and the case:

```tsx
describe("revealing a cited part", () => {
  const SELECTOR = "#plans > div:nth-of-type(2)";

  it("asks the page to show the part once it has loaded, once per request", async () => {
    routes();
    act(() => revealArtifact(ID, SELECTOR));
    renderPanel();
    const frame = await frameEl();
    const post = vi.spyOn(frame.contentWindow as Window, "postMessage");
    expect(post).not.toHaveBeenCalledWith(expect.objectContaining({ type: "lavish:revealElement" }), "*");
    fireEvent.load(frame);
    expect(post).toHaveBeenCalledWith({ selector: SELECTOR, type: "lavish:revealElement" }, "*");
    post.mockClear();
    fireEvent.load(frame);
    expect(post).not.toHaveBeenCalledWith(expect.objectContaining({ type: "lavish:revealElement" }), "*");
    act(() => revealArtifact(ID, SELECTOR));
    expect(post).toHaveBeenCalledWith({ selector: SELECTOR, type: "lavish:revealElement" }, "*");
  });
});
```

Keep this `describe` last in the file: the request store is module state.

- [x] **Step 2: Run them to see them fail**

Run: `bun run test src/features/chat/Cited.test.tsx src/features/artifacts/ArtifactPanel.test.tsx`
Expected: FAIL: cannot resolve `@/features/artifacts/opener`.

- [x] **Step 3: Write `web/src/features/artifacts/opener.ts`**

```ts
import { useCallback, useSyncExternalStore } from "react";
import { useDock } from "@/features/dock/store";

/** A request to show a cited part of an artifact: `seq` tells one request from the next, so the same part can be shown again. */
export type Reveal = { readonly id: string; readonly selector: string; readonly seq: number };

let current: Reveal | null = null;
const listeners = new Set<() => void>();

function publish(next: Reveal | null): void {
  current = next;
  for (const listener of listeners) {
    listener();
  }
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * Asks artifact `id`'s page to show `selector`. The chat that holds a chip and the dock that holds the panel share no
 * ancestor of ours, so the request waits here until the panel's frame has loaded and takes it (`consumeReveal`).
 */
export function revealArtifact(id: string, selector: string): void {
  publish({ id, selector, seq: (current?.seq ?? 0) + 1 });
}

/** Takes request `seq` off once it was shown, so reopening the artifact later does not show it again. */
export function consumeReveal(seq: number): void {
  if (current?.seq === seq) {
    publish(null);
  }
}

/** The request waiting for artifact `id`; null for none, or for another artifact's. */
export function useReveal(id: string): Reveal | null {
  const waiting = useSyncExternalStore(subscribe, () => current);
  return waiting?.id === id ? waiting : null;
}

/** How a sent citation's chip opens its artifact at the cited part: the dock's `openArtifact`, then a request to show it. */
export function useArtifactOpener(): (id: string, selector: string) => void {
  const openArtifact = useDock((dock) => dock.openArtifact);
  return useCallback(
    (id, selector) => {
      openArtifact(id);
      revealArtifact(id, selector);
    },
    [openArtifact],
  );
}
```

- [x] **Step 4: The frame shows a part on request** — in `ArtifactFrameView.tsx`: import `REVEAL_ELEMENT` from `./lavishProtocol` and `consumeReveal`, `type Reveal` from `./opener`; add above the component:

```tsx
/** Asks the page to show `reveal`'s element, and takes the request off: one request, one showing. */
function show(win: Window | null, reveal: Reveal | null): void {
  if (reveal === null) {
    return;
  }
  postToFrame(win, { selector: reveal.selector, type: REVEAL_ELEMENT });
  consumeReveal(reveal.seq);
}
```

add the prop (`reveal`, type `readonly reveal: Reveal | null;` with the doc "A cited part to show, once the page has loaded") and in the body:

```tsx
  useEffect(() => {
    if (loads.current > 0) {
      show(frame.current?.contentWindow ?? null, reveal);
    }
  }, [frame, reveal]);
```

and in `loaded`, after `loads.current += 1;` and before `onLoad();`: `show(win, reveal);`.

- [x] **Step 5: The panel hands it the request** — in `ArtifactPanel.tsx`: `import { useReveal } from "./opener";`, `const reveal = useReveal(artifactId);` beside `useScheme()`, and `reveal={reveal}` on `ArtifactFrameView`.

- [x] **Step 6: The chip** — in `web/src/features/chat/Cited.tsx`: import `import { useArtifactOpener } from "@/features/artifacts/opener";` and `type ArtifactSource` from `./cite`, and add above `Cited`:

```tsx
const CAPTION_BUTTON =
  "truncate rounded-sm underline-offset-2 outline-none hover:text-foreground hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 pointer-coarse:py-2";

/** An artifact citation's source line in a sent message: opens the artifact in the dock at the cited part. */
function ArtifactCaption({ from, source }: { readonly from: ArtifactSource; readonly source: string }) {
  const openArtifact = useArtifactOpener();
  return (
    <button
      className={CAPTION_BUTTON}
      onClick={() => openArtifact(from.id, from.selector)}
      title="Open the artifact at this part"
      type="button"
    >
      {source}
    </button>
  );
}

/** A citation's source line: a button in a sent message to the cited message, or to the cited part of an artifact. */
function Caption({
  citation,
  jump,
  source,
}: {
  readonly citation: Citation;
  readonly jump: boolean;
  readonly source: string;
}) {
  const from = citation.source;
  if (jump && isArtifactSource(from)) {
    return <ArtifactCaption from={from} source={source} />;
  }
  if (jump && from.key !== null) {
    return (
      <button
        className={CAPTION_BUTTON}
        onClick={() => showCited(from.key)}
        title="Show the cited message"
        type="button"
      >
        {source}
      </button>
    );
  }
  return <span className="truncate">{source}</span>;
}
```

and in `Cited`'s `figcaption`, replace the whole `jump === true && … ? (<button …>) : (<span …>)` expression with `<Caption citation={citation} jump={jump === true} source={source} />`. The dock's store is read only by `ArtifactCaption`, so a message with no artifact citation renders without the dock's provider, as before.

- [x] **Step 7: Run the tests and the gate**

Run: `bun run test src/features/chat/ src/features/artifacts/`
Expected: PASS.

Run: `bun run typecheck && bun run lint`
Expected: PASS.

- [x] **Step 8: Commit**

```bash
git add web/src/features/artifacts/ web/src/features/chat/
git commit -m "feat(web): a sent artifact citation's chip opens the artifact in the dock and shows the cited part"
```

---

### Task 7: End to end on the fake stack, and the screenshots

**Files:**
- Modify: `web/e2e/scenarios.spec.ts` (the `artifact` block PR 3 added)
- Modify: `web/e2e/fake/artifact-shots.ts`

**Interfaces:**
- Consumes: PR 3's `artifact` scenario (`web/e2e/fake/scenarios/artifact.ts`, its page's `#plans` cards and its "Queue my pick" form, its stand-in SDK's `queuePrompt`), the dock's tab, `tabpanel` and "Close Artifacts" names (PR 3's Task 9), everything above.
- Produces: two Playwright cases: a cited passage, a cited element, a form answer, Send and the chip, on the authoring session's chat; and a cite from a page whose chat is not mounted, which offers the chat. Before/after shots of the popover, the chat offer, the composer and the chip.

- [x] **Step 1: The Playwright cases** — in `web/e2e/scenarios.spec.ts`, inside `if (name === "artifact") { … }` after PR 3's three tests:

```ts
      test("a cited passage, a cited element and a form answer reach the composer, and a sent citation reopens the artifact", async ({
        page,
      }) => {
        test.setTimeout(90_000);
        await page.setViewportSize({ height: 900, width: 1440 });
        await page.goto(`/sessions/Ann?artifact=art-demo0001&project=${encodeURIComponent("/test/workspace")}`);
        const panel = page.getByRole("tabpanel", { name: "Artifacts" });
        const inside = page.frameLocator('iframe[title="Artifact: Billing options"]');
        const cited = page.getByRole("list", { name: "Cited in the next message" });

        // A passage: three clicks select the paragraph, the bridge reports it, Cite opens the field.
        await inside.getByText("Cancel any time; the default today.").click({ clickCount: 3 });
        await page.getByRole("button", { exact: true, name: "Cite" }).click();
        await page.getByRole("textbox", { name: "Comment on the cited part of the artifact" }).fill("Monthly stays the default");
        await page.keyboard.press("Enter");
        await expect(cited.getByText("Cancel any time; the default today.")).toBeVisible();
        await expect(cited.getByText("Monthly stays the default")).toBeVisible();
        await expect(cited.getByText("Artifact Billing options")).toBeVisible();

        // An element: Cite element on, a click on the second card opens the field at once.
        await panel.getByRole("button", { name: "Cite element" }).click();
        await inside.locator("#plans article").nth(1).click();
        await page.getByRole("textbox", { name: "Comment on the cited part of the artifact" }).fill("Check the price");
        await page.keyboard.press("Enter");
        await expect(cited.getByRole("listitem")).toHaveCount(2);

        // A form: with Cite element off the page's own button works, and its answer is queued as a citation.
        await panel.getByRole("button", { name: "Cite element" }).click();
        await inside.getByRole("button", { name: "Queue my pick" }).click();
        await expect(cited.getByRole("listitem")).toHaveCount(3);
        await expect(cited.getByText(/Context data/u)).toBeVisible();

        // Send: one message, its citations shown as chips that reopen the artifact in the dock.
        await page.getByRole("combobox", { name: "Message" }).fill("Thanks, going with yearly");
        await page.getByRole("button", { name: "Send" }).click();
        const chip = page.getByRole("log", { name: "Conversation" }).getByRole("button", { name: "Artifact Billing options" }).first();
        await expect(chip).toBeVisible();
        await page.getByRole("button", { name: "Close Artifacts" }).click();
        await expect(page.getByRole("tab", { name: "Artifacts" })).toHaveCount(0);
        await chip.click();
        await expect(page.getByRole("tab", { name: "Artifacts" })).toHaveAttribute("aria-selected", "true");
        await expect(page).toHaveURL(/artifact=art-demo0001/u);
      });

      test("citing from a page whose chat is not open offers the chat, and the pick waits there", async ({ page }) => {
        test.setTimeout(60_000);
        await page.setViewportSize({ height: 900, width: 1440 });
        await page.goto(`/tasks?artifact=art-demo0001&project=${encodeURIComponent("/test/workspace")}`);
        const inside = page.frameLocator('iframe[title="Artifact: Billing options"]');
        const field = page.getByRole("textbox", { name: "Comment on the cited part of the artifact" });
        await inside.getByText("Cancel any time; the default today.").click({ clickCount: 3 });
        await page.getByRole("button", { exact: true, name: "Cite" }).click();
        await expect(field).toHaveCount(0);
        await page.getByRole("button", { name: "Open Ann's chat" }).click();
        await expect(page).toHaveURL(/\/sessions\/Ann\?.*artifact=art-demo0001/u);
        await expect(page.getByRole("combobox", { name: "Message" })).toBeVisible();
        await expect(field).toBeVisible();
      });
```

- [x] **Step 2: Run it**

Run: `bun run e2e --project scenarios -g artifact` (from `web/`)
Expected: PASS: the five artifact cases and "every page loads without an error".

- [x] **Step 3: The screenshots** — in `web/e2e/fake/artifact-shots.ts`, in the desktop loop after `panel-dock-<theme>`'s shot (and before the full-screen one; the page is `/`, where no chat of Ann's is mounted), add:

```ts
    const inside = page.frameLocator('iframe[title="Artifact: Billing options"]');
    const cite = page.getByRole("button", { exact: true, name: "Cite" });
    // On the base branch nothing answers a selection: the same steps, no popover.
    const offered = () => cite.waitFor({ timeout: 3000 }).then(() => true, () => false);
    await inside.getByText("Cancel any time; the default today.").click({ clickCount: 3 });
    if (await offered()) {
      await cite.click();
      await shoot(page, `cite-chat-${theme}`);
    }
    await page.goto(`${WEB}/sessions/Ann?project=${PROJECT}&artifact=art-demo0001`);
    await inside.getByText("Cancel any time; the default today.").click({ clickCount: 3 });
    if (await offered()) {
      await shoot(page, `cite-popover-${theme}`);
      await cite.click();
      await page.getByRole("textbox", { name: "Comment on the cited part of the artifact" }).fill("Monthly stays the default");
      await page.keyboard.press("Enter");
      await shoot(page, `composer-${theme}`);
    }
```

Update the file's doc: "…and, from the cite PR on, the chat offer, the popover and the composer's pending citation (`<label>-cite-chat-*`, `<label>-cite-popover-*`, `<label>-composer-*`)". Take the shots as in the viewer plan's Task 9 Step 6: "before" on the base branch (PR 3's head, with this task's changes to this one file copied in), "after" on this branch, into `docs/pr/lavish-cite/`. Look at the "after" shots: the chat offer sits over the frame with its two buttons, the Cite button sits under the selected paragraph, the field is the chat's own, the composer shows the pending citation headed by the artifact's title, in both themes.

- [x] **Step 4: Gate**

Run: `bun run typecheck && bun run lint && bun run test`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add web/e2e/scenarios.spec.ts web/e2e/fake/artifact-shots.ts docs/pr/lavish-cite/
git commit -m "test(web): cite a passage, an element and a form answer on the fake stack, with the PR's screenshots"
```

---

### Task 8: Whole-tree verification

- [x] **Step 1:** Run: `just check` — Expected: PASS.
- [x] **Step 2:** Run: `RS_TEST_BUDGET=180 just test` — Expected: PASS (this PR changes no Rust).
- [x] **Step 3:** Run: `just web-gate` — Expected: PASS (the contract test among the units).
- [x] **Step 4:** Run: `just web-check` — Expected: PASS.
- [x] **Step 5:** By hand on `just web-fake artifact`, then on the user's install once PR 2 and PR 3 are in (the spec's by-hand list, from "a selection cites with a comment" on): select a passage and cite it with a comment; cite an element with Cite element on; answer a form and see the queued citation; press the page's "send" and see the focus land on Send; Send delivers one message to that session headed `[cite · artifact …]` (read it in the chat's transcript or the session's terminal); click the chip and see the artifact open and the part scroll into view; end the review and see the Cite element toggle go and a selection take no popover.

---

## Self-review

- **Spec coverage.** §4 Messages table: `overlord:selection` and `overlord:element` → Tasks 1, 4; `lavish:queuePrompt` → Tasks 1, 5; `lavish:sendQueuedPrompts` → Tasks 1, 5 (with Task 3); `lavish:documentMeta` → PR 3; "anything else ignored" → `readFrameMessage` (PR 3, Task 1 tests). To the frame: `setAnnotationMode`, `restoreScroll` → PR 3; `revealElement` → Task 6; `overlord:citeElement` → Tasks 1, 4. The head's "Cite element" toggle → Task 4, now in the panel's `DockRow` (PR 3, Spec correction 12). The composer: `Citation.source` union, marker, `parseCited` reading both, selector cut to 200, chips → Tasks 2, 6. D8's lavish card off → PR 3. §8's web contract test, with the fixture file name `sdk-message-types.json` → Task 1. `lavishProtocol.ts` as the only module naming lavish types → Tasks 1, 5 (the hook reads `message.type` through the module's constants), 6 (`REVEAL_ELEMENT`). The dock contract's cite story (`useCiteSink`, "Open <session>'s chat") → Tasks 3, 4, 5.
- **Placeholders.** None; where a name is PR 3's it is the one PR 3's plan defines (`ArtifactPanel` with `artifactId`, `ArtifactFrameView`, `readFrameMessage`, `LAVISH_TYPES`); where it is the dock's (`useDock`, `openArtifact`, `useCiteSink`) it is the dock spec's contract, adapted at the use site if the dock lands other names (Global Constraints).
- **Type consistency.** `Pick` / `ScrollPos` (Task 4) are `ArtifactCite`'s props, and `ChatToOpen` (Task 4) is what `ArtifactPanel` builds from `useCiting().chatless` and `useOpenChat`; `Reveal` (Task 6) is what `useReveal` hands `ArtifactPanel` and `ArtifactFrameView` takes, and `revealArtifact` is what `useArtifactOpener` calls after the dock's `openArtifact`; `ArtifactSource` fields (`kind`, `id`, `title`, `file`, `selector`) are what the hook builds with `artifactSource`, the marker writes and `parseCited` reads; the widened `cite(c, queueKey?)` (Task 3) is what `useCiteSink` hands `useCiting` (Task 5); `LAVISH_TYPES`'s eight entries (Task 1) are what the contract test pins.

## Spec corrections

1. **"The quote to the excerpt length chat citations already allow"** has no referent: chat citations carry the whole excerpt (`web/src/features/chat/cite.ts:68-76`, no cap anywhere). No cut is applied to the quote here; the bridge already bounds a selection's text at 2000 characters (PR 3, `bridgeCore.ts`), and lavish's own element text is cut at 240 (`dist/cli.mjs:5798-5801`).
2. **The panel cannot reach the composer from the dock.** `ComposerContext` lives inside `SessionChat` (`SessionChat.tsx:238-276`), and the dock sits above every page, so a panel in the dock is out of its reach. The dock's contract gives `useCiteSink(session)` instead: the `cite` of that session's mounted `SessionChat`, or null. Task 3 widens that function by a queue key; Tasks 4 and 5 call it, and with a null sink the panel offers "Open <session>'s chat". `ComposerContext` stays where it is.
3. **`focusSend` and the marker's title.** Spec §4 says `lavish:sendQueuedPrompts` "focuses the composer's Send"; Send is disabled while nothing is typed or cited (`ComposerButtons.tsx:104`), so the focus goes to the message box then (Task 3). A title with a double quote or a line break is stored with single quotes and one line (`artifactSource`), so the marker reads back exactly.
4. **An empty selector** (a form answer lavish gave none) is cited against `html`, the whole page, which `lavish:revealElement` accepts (`cli.mjs:7176`).
5. **The recorded SDK list** is PR 2's (`crates/overlord/tests/fixtures/lavish/0.1.100/sdk-message-types.json`, 27 entries); PR 4 only reads it, as the spec's §8 says for the web side.
6. **An answer queued again replaces the unsent one.** lavish's SDK gives a form answer a `_lavishQueueKey` (from `data-lavish-question`, an id or a name: `dist/cli.mjs:5281`, `6100`) and its chrome replaces the unsent answer of the same key (`cli.mjs:232`). Spec §4 has each `lavish:queuePrompt` become a pending citation; appended blindly, a changed mind would send both answers to the agent. The pending citation therefore carries the key (`<artifact id>:<key>`) and a later one replaces it in place (Task 3, Step 4b; Task 5).
7. **A reload keeps an open comment field.** A tab's return reloads the page (PR 3, Spec correction 10); the pick's Cite button goes with the old page, an open comment field and its draft stay (`reloaded`, Task 4).
8. **A form's answer with no chat mounted.** The dock contract says a null sink means offering "Open <session>'s chat". That fits a pick (the popover has an anchor); a form's answer has none, and queueing it nowhere would lose it silently. Task 5 shows a status line under the `DockRow` with the same offer and queues nothing; the page's button is then answered again once the chat is open.
9. **Escape belongs to the dock.** The dock leaves Full screen, closes the sheet and deselects the Ticket task on Escape; the popover's own Escape (a cancel) stops propagation so it does not also leave Full screen (Task 4).

## Open questions

- **A cited element opens the comment field at once** (Task 4), where a selection first shows a Cite button. Spec §4 says "the same popover, anchored on the element". Recommendation: keep the direct field: with Cite element on, the click already is the decision to cite, and a second press would only repeat it.
- **lavish's reveal marker** (`lavish:revealElement`) is drawn by lavish's SDK inside its shadow root with its own colours for 2.4 s (`cli.mjs:7178-7203`), not in Overlord's palette; the same hard-coded styling that made D8 reject lavish's card. Recommendation: accept it: it is brief and not a surface Overlord designs.
- **Where `useCiteSink` lives and what it accepts** (Global Constraints). The dock spec names the hook and says it returns "the `cite` function", without a file or a signature. This plan imports it from `@/features/dock/store` and needs `(c: Citation, queueKey?: string) => void` (Task 3, Step 5). Recommendation: tell the dock's author, so its PR 4 types the sink that way and registers `SessionChat`'s `cite`.
- **A form's answer with no chat mounted shows a status line, not the popover** (Spec correction 8). Recommendation: keep: there is no anchor to open a popover on.

## Dock facts confirmed by its author (2026-12-06), overriding the text above where they differ

- `useCiteSink` is exported from `@/features/dock/DockProvider`, not `store`. Its type in #970 is `useCiteSink(session: string): ((citation: Citation) => void) | null`. This PR widens it to `(citation: Citation, queueKey?: string) => void` in DockProvider (`citeSinks`, `registerCiteSink`, `useCiteSink`) and in `SessionChat`'s `composerApi.cite`, which DockProvider registers as is. Open question "Where `useCiteSink` lives and what it accepts" is settled by this.
- The whole dock lands as ONE PR, spare-cycles/overlord#970.

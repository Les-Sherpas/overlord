import type { ArtifactView } from "@overlord/api/artifacts/api";
import { entryOf } from "@overlord/core/artifacts/entries";

/** The instant the fixtures' ages are written against (ms), as the stories draw the page at. */
export const NOW = 1_800_000_000_000;

const STATE = "/Users/octocat/.local/state/overlord/artifacts/octocat-acme";

/** One artifact as `GET /api/artifacts` answers it; `ago` is its age in seconds. */
function view(
  over: Partial<ArtifactView> & Pick<ArtifactView, "id" | "kind" | "title">,
  ago: number,
): ArtifactView {
  return {
    createdTs: NOW / 1000 - ago,
    endedTs: null,
    file: `${STATE}/${over.id}/${over.id}`,
    files: [`${STATE}/${over.id}/${over.id}`],
    pr: null,
    project: "auth",
    session: "Ann",
    slug: "sign-in-rework",
    state: "open",
    ticketTitle: "Rework the sign-in screen",
    updatedTs: NOW / 1000 - ago,
    ...over,
  };
}

/** The Markdown report of the merged pull request, its pictures beside it. */
export const REPORT_PATH = `${STATE}/art-r3p0rt01/sign-in-rework.md`;
export const DOC_PATH = `${STATE}/art-d0c00001/release-notes.md`;
export const DIAGRAM_PATH = `${STATE}/art-d1agram1/session-flow.svg`;
export const PICTURE_PATHS = [
  `${STATE}/art-1mages01/sign-in-before.png`,
  `${STATE}/art-1mages01/sign-in-after.png`,
  `${STATE}/art-1mages01/sign-in-phone.png`,
] as const;

/** Every kind, newest first: a merged report, a document, a lavish page, a diagram, a set of three pictures, and more. */
export const VIEWS: readonly ArtifactView[] = [
  view(
    {
      files: [REPORT_PATH],
      id: "art-r3p0rt01",
      kind: "report",
      pr: { number: 412, repo: "acme/app" },
      session: null,
      title: "Sign-in rework: what changed and why",
    },
    600,
  ),
  view(
    { files: [DOC_PATH], id: "art-d0c00001", kind: "doc", title: "Release notes for 2.4" },
    5400,
  ),
  view(
    {
      id: "art-1avish01",
      kind: "lavish",
      session: "Ann",
      title: "Billing options",
    },
    12_000,
  ),
  view(
    {
      files: [DIAGRAM_PATH],
      id: "art-d1agram1",
      kind: "diagram",
      project: null,
      session: "Lead",
      slug: null,
      ticketTitle: null,
      title: "How a session reaches the shell",
    },
    90_000,
  ),
  view(
    {
      files: [...PICTURE_PATHS],
      id: "art-1mages01",
      kind: "images",
      session: "Bo",
      slug: "billing-page",
      ticketTitle: "Billing page",
      title: "Sign-in screen, before and after",
    },
    200_000,
  ),
  view(
    {
      id: "art-1avish02",
      kind: "lavish",
      project: "billing",
      session: "Bo",
      slug: "billing-page",
      state: "ended",
      ticketTitle: "Billing page",
      title: "Invoice layout",
    },
    400_000,
  ),
  view(
    {
      files: [`${STATE}/art-r3p0rt02/rate-limits.md`],
      id: "art-r3p0rt02",
      kind: "report",
      pr: { number: 388, repo: "acme/api" },
      project: "billing",
      session: null,
      slug: "billing-page",
      ticketTitle: "Billing page",
      title: "Rate limits: research",
    },
    900_000,
  ),
];

export const ENTRIES = VIEWS.map(entryOf);

export const REPORT = `# Sign-in rework: what changed and why

**Result:** the sign-in screen now asks for the email first, then the method, and the error says what to do.

## What changed

- The method picker follows the email field; a returning user sees their last method first.
- A failed code keeps the email and says "That code expired. Send a new one."
- The page is one column down to 320px.

## Checks

| check | result |
| --- | --- |
| unit | 214 passed |
| e2e: sign-in | 6 passed |

\`\`\`ts
const method = lastMethod(email) ?? "code";
\`\`\`

Pull request: acme/app#412.
`;

export const DOC = `# Release notes for 2.4

## New

- Sign in with a code sent by email.
- Invoices download as PDF.

## Fixed

- The billing page no longer jumps while the plan loads.
`;

/** A hand-drawn diagram: three boxes and two arrows, in the app's neutral tones. */
export const DIAGRAM_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 480 160" width="480" height="160" font-family="system-ui, sans-serif" font-size="13">
  <rect width="480" height="160" fill="#ffffff"/>
  <g fill="#f4f4f5" stroke="#52525b" stroke-width="1.5">
    <rect x="16" y="48" width="120" height="56" rx="8"/>
    <rect x="180" y="48" width="120" height="56" rx="8"/>
    <rect x="344" y="48" width="120" height="56" rx="8"/>
  </g>
  <g fill="#18181b" text-anchor="middle">
    <text x="76" y="81">session</text>
    <text x="240" y="81">overlordd</text>
    <text x="404" y="81">shell</text>
  </g>
  <g stroke="#52525b" stroke-width="1.5" fill="none">
    <path d="M136 76H180"/><path d="M300 76H344"/>
  </g>
</svg>`;

/** A wireframe of the sign-in screen at `width`, drawn as an SVG a picture stands in for; `after` adds the method row. */
function screen(width: number, height: number, after: boolean, label: string): string {
  const row = after
    ? `<rect x="24" y="${height - 150}" width="${width - 48}" height="36" rx="6" fill="#f4f4f5" stroke="#a1a1aa"/>`
    : "";
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}" width="${width}" height="${height}" font-family="system-ui, sans-serif" font-size="14">
  <rect width="${width}" height="${height}" fill="#ffffff"/>
  <text x="24" y="44" font-size="18" font-weight="600" fill="#18181b">${label}</text>
  <rect x="24" y="72" width="${width - 48}" height="36" rx="6" fill="#ffffff" stroke="#a1a1aa"/>
  <text x="36" y="95" fill="#71717a">Email</text>
  ${row}
  <rect x="24" y="${height - 96}" width="${width - 48}" height="40" rx="6" fill="#0f766e"/>
  <text x="${width / 2}" y="${height - 71}" text-anchor="middle" fill="#ffffff">Continue</text>
</svg>`;
}

/** What each picture of the set shows when the story serves it, by path. */
export const PICTURES: Readonly<Record<string, string>> = {
  [PICTURE_PATHS[0]]: screen(640, 360, false, "Sign in (before)"),
  [PICTURE_PATHS[1]]: screen(640, 360, true, "Sign in (after)"),
  [PICTURE_PATHS[2]]: screen(320, 480, true, "Sign in (phone)"),
};

/** The text each file of the fixtures reads as, by path. */
export const TEXTS: Readonly<Record<string, string>> = {
  [DIAGRAM_PATH]: DIAGRAM_SVG,
  [DOC_PATH]: DOC,
  [REPORT_PATH]: REPORT,
};

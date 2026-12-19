/**
 * The panel's client of the agentation server behind overlordd's same-origin proxy (`/agentation/{project}/…`).
 * `<Agentation>` posts the annotations of the page's own elements itself; the mockups (a lens, a lavish artifact) are
 * opaque-origin frames it cannot reach, so the panel posts those through the same proxy, to the session of the mockup's
 * page url (`overlord://lens/<id>`, `overlord://artifact/<id>`).
 */
import type { FrameRect, Picked } from "@overlord/core/artifacts/kit/messages";

/** The attributes Agentation names an element by: its own defaults, then the frames' ids. */
export const IDENTIFYING_ATTRIBUTES = [
  "data-testid",
  "data-test",
  "data-qa",
  "data-cy",
  "data-component",
  "data-lens-id",
  "data-artifact-id",
] as const;

/** The proxy's base for `project` (a workspace key), which `<Agentation endpoint>` appends its routes to. */
export function endpointFor(project: string): string {
  return `${location.origin}/agentation/${encodeURIComponent(project)}`;
}

/** The page url of a lens in the agentation server. */
export const lensPage = (lensId: string): string => `overlord://lens/${lensId}`;
/** The page url of an artifact in the agentation server. */
export const artifactPage = (artifactId: string): string => `overlord://artifact/${artifactId}`;

/** One session per endpoint and page url, for the life of the page: the promise is shared by posts racing to create it. */
const sessions = new Map<string, Promise<string>>();

async function jsonOf(response: Response, what: string): Promise<unknown> {
  if (!response.ok) {
    throw new Error(`${what}: ${response.status}`);
  }
  return response.json();
}

/** The id of the session of `page` on `endpoint`, created on first use. A failed creation is forgotten, so a retry asks again. */
export function sessionFor(endpoint: string, page: string): Promise<string> {
  const key = `${endpoint}\n${page}`;
  let session = sessions.get(key);
  if (session === undefined) {
    session = fetch(`${endpoint}/sessions`, {
      body: JSON.stringify({ url: page }),
      headers: { "Content-Type": "application/json" },
      method: "POST",
    })
      .then((response) => jsonOf(response, "Creating the agentation session failed"))
      .then((created) => {
        const { id } = created as { id?: unknown };
        if (typeof id !== "string") {
          throw new Error("The agentation server returned no session id");
        }
        return id;
      });
    session.catch(() => sessions.delete(key));
    sessions.set(key, session);
  }
  return session;
}

/**
 * Posts the annotation of an element picked in a mockup's frame. `frameRect` is the frame's box in the window, which
 * puts the element's box (in the frame's viewport) in the window's: `x` is the click point's percent of the window's
 * width, `y` its distance in pixels from the top of the document, as Agentation records its own. `timestamp` (ms) is
 * required: the server's sqlite store refuses an annotation without one (`NOT NULL constraint failed`, a 400).
 */
export async function postMockupAnnotation({
  endpoint,
  page,
  picked,
  comment,
  frameRect,
}: {
  readonly endpoint: string;
  readonly page: string;
  readonly picked: Picked;
  readonly comment: string;
  readonly frameRect: FrameRect;
}): Promise<void> {
  const id = await sessionFor(endpoint, page);
  const box = {
    height: picked.rect.height,
    width: picked.rect.width,
    x: frameRect.x + picked.rect.x,
    y: frameRect.y + picked.rect.y + window.scrollY,
  };
  const body = {
    boundingBox: box,
    comment,
    element: picked.tag,
    elementPath: picked.selector,
    nearbyText: picked.text === "" ? undefined : picked.text,
    timestamp: Date.now(),
    url: page,
    x: ((box.x + box.width / 2) / window.innerWidth) * 100,
    y: box.y + box.height / 2,
  };
  await jsonOf(
    await fetch(`${endpoint}/sessions/${id}/annotations`, {
      body: JSON.stringify(body),
      headers: { "Content-Type": "application/json" },
      method: "POST",
    }),
    "Sending the annotation failed",
  );
}

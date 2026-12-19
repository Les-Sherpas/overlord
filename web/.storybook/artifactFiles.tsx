/**
 * The files an artifact story reads off the host: `useFile`'s fetch answered from the fixtures' texts, and the pictures
 * (`<img src=".../api/files/read?path=…">`, which no fetch stub reaches) pointed at their drawings once they mount.
 */

import type { Decorator } from "@storybook/react-vite";
import { type ReactNode, useEffect, useState } from "react";
import { PICTURES, TEXTS } from "@/features/artifacts/fixtures";

const READ = "/api/files/read";

/** The path a file read asks for, or null for any other URL. */
function askedPath(url: string): string | null {
  const at = new URL(url, "http://storybook.test");
  return at.pathname === READ ? at.searchParams.get("path") : null;
}

/** Answers `GET /api/files/read` for the fixtures' texts (Markdown, SVG as text); any other path is denied. */
function fakeRead(real: typeof fetch): typeof fetch {
  return (input, init) => {
    const path = askedPath(String(input instanceof Request ? input.url : input));
    if (path === null) {
      return real(input, init);
    }
    const text = TEXTS[path];
    return Promise.resolve(
      text === undefined
        ? Response.json({ error: "denied: not a fixture" }, { status: 403 })
        : new Response(text, {
            headers: {
              "x-overlord-kind": path.endsWith(".md") ? "markdown" : "text",
              "x-overlord-size": String(new Blob([text]).size),
              "x-overlord-truncated": "0",
            },
          }),
    );
  };
}

/** Points each picture of the fixtures at its drawing. */
function draw(root: ParentNode): void {
  for (const img of root.querySelectorAll("img")) {
    const path = askedPath(img.src);
    const svg = path === null ? undefined : PICTURES[path];
    if (svg !== undefined) {
      img.src = `data:image/svg+xml,${encodeURIComponent(svg)}`;
    }
  }
}

function Served({ children }: { readonly children: ReactNode }) {
  const [real] = useState(() => globalThis.fetch);
  useState(() => {
    globalThis.fetch = fakeRead(real);
  });
  useEffect(() => {
    draw(document);
    const observer = new MutationObserver(() => draw(document));
    observer.observe(document.body, { attributes: true, childList: true, subtree: true });
    return () => {
      observer.disconnect();
      globalThis.fetch = real;
    };
  }, [real]);
  return children;
}

/** Serves the artifact fixtures' files to the story. */
export const withArtifactFiles: Decorator = (Story) => (
  <Served>
    <Story />
  </Served>
);

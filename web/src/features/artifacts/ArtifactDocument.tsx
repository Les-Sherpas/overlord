import { fileUrl, useFile } from "@overlord/api/files/useFile";
import {
  type ArtifactEntry,
  KIND_WORDS,
  prRef,
  prUrl,
  ticketOf,
} from "@overlord/core/artifacts/entries";
import { cn } from "cn";
import { DownloadIcon, ExternalLinkIcon, ImageOffIcon } from "lucide-react";
import { useMemo, useRef, useState } from "react";
import { buttonVariants } from "@/components/atoms/Button";
import { DockRow } from "@/components/atoms/DockRow";
import { Tip } from "@/components/atoms/Tooltip";
import { ViewableImage } from "@/components/molecules/ImageViewer";
import { DockFullScreen } from "@/features/dock/DockFullScreen";
import { useFocusRequest } from "@/features/dock/DockProvider";
import { FileBody } from "@/features/files/FileBody";
import { useObjectUrl } from "@/features/files/useObjectUrl";
import { KIND_ICONS } from "./columns";

/** What the body says while a file is read, and why it could not be. */
function Reading({ failed }: { readonly failed: string | null }) {
  return failed === null ? (
    <p className="text-muted-foreground text-sm" role="status">
      Reading…
    </p>
  ) : (
    <p className="text-destructive text-sm" role="alert">
      This file can't be opened: {failed}
    </p>
  );
}

/** A report's or a document's Markdown, rendered as the Files tab renders it, its pictures beside it on the host. */
function MarkdownBody({ path }: { readonly path: string }) {
  const read = useFile(path);
  return read.data === undefined ? (
    <Reading failed={read.isError ? read.error.message : null} />
  ) : (
    <FileBody file={read.data} line={null} path={path} />
  );
}

/**
 * A diagram's SVG drawn as a picture: overlordd serves an SVG as text (never as a page that could run its scripts), so
 * its text becomes an `image/svg+xml` blob an `<img>` draws, where no script runs and no link is followed.
 */
function DiagramBody({ path, title }: { readonly path: string; readonly title: string }) {
  const read = useFile(path);
  const text = read.data?.text ?? null;
  const blob = useMemo(
    () => (text === null ? null : new Blob([text], { type: "image/svg+xml" })),
    [text],
  );
  const url = useObjectUrl(blob);
  if (read.data === undefined) {
    return <Reading failed={read.isError ? read.error.message : null} />;
  }
  if (text === null) {
    return <Reading failed="it is no SVG text" />;
  }
  return url === null ? null : (
    <ViewableImage className="block w-full" name={title} src={url}>
      <img alt={title} className="h-auto w-full" src={url} />
    </ViewableImage>
  );
}

/** One picture of a set, at the panel's width with its file name under it; a click opens the viewer. */
function Picture({
  path,
  name,
  caption,
}: {
  readonly path: string;
  readonly name: string;
  readonly caption: string;
}) {
  const [failed, setFailed] = useState(false);
  const src = fileUrl(path);
  return (
    <figure className="flex flex-col gap-1.5">
      {failed ? (
        <span
          aria-label={`${name}: could not load ${path}`}
          className="flex items-start gap-2 rounded-md border border-border-strong border-dashed px-3 py-2 text-muted-foreground text-sm"
          role="img"
        >
          <ImageOffIcon aria-hidden="true" className="mt-0.5 size-4 shrink-0" />
          <span className="min-w-0 [overflow-wrap:anywhere]">Could not load this picture.</span>
        </span>
      ) : (
        <ViewableImage className="block w-fit max-w-full" name={name} src={src}>
          <img
            alt={name}
            className="h-auto max-w-full rounded-md ring-1 ring-foreground/10"
            loading="lazy"
            onError={() => setFailed(true)}
            src={src}
          />
        </ViewableImage>
      )}
      <figcaption className="font-mono text-2xs text-muted-foreground [overflow-wrap:anywhere]">
        {caption}
      </figcaption>
    </figure>
  );
}

/** An image set's pictures in reading order, one under the other, each numbered when there are several. */
function ImagesBody({ files }: { readonly files: readonly string[] }) {
  return (
    <ol aria-label="Pictures" className="flex flex-col gap-6">
      {files.map((path, index) => {
        const file = path.split("/").pop() ?? path;
        const name = files.length === 1 ? file : `Picture ${index + 1} of ${files.length}`;
        return (
          <li key={path}>
            <Picture
              caption={files.length === 1 ? file : `${index + 1}/${files.length} · ${file}`}
              name={name}
              path={path}
            />
          </li>
        );
      })}
    </ol>
  );
}

/** The kind's body: Markdown for a report or a document, the picture for a diagram, the pictures of a set. */
function Body({ entry }: { readonly entry: ArtifactEntry }) {
  const [first] = entry.files;
  if (first === undefined) {
    return <p className="text-muted-foreground text-sm">This artifact has no file.</p>;
  }
  switch (entry.kind) {
    case "report":
    case "doc":
      return <MarkdownBody path={first} />;
    case "diagram":
      return <DiagramBody path={first} title={entry.title} />;
    case "images":
      return <ImagesBody files={entry.files} />;
    case "lavish":
      // The dock frames a lavish artifact in `ArtifactPanel`; it never reaches this reader.
      return null;
  }
}

/**
 * A report, a document, a diagram or an image set as the body of the dock's Artifacts tab, read straight off its files,
 * never framed (only a lavish artifact runs in the sandbox): the dock's `DockRow` (the kind's icon, the title, the kind,
 * the ticket and, for a report merged from a pull request, its link; Full screen and Download of a single file as
 * actions), then the content in a region the keyboard can scroll. The dock asks for the focus, which lands on the panel.
 */
export function ArtifactDocument({ entry }: { readonly entry: ArtifactEntry }) {
  const root = useRef<HTMLElement>(null);
  useFocusRequest("artifacts", () => root.current?.focus());
  const Icon = KIND_ICONS[entry.kind];
  const ticket = ticketOf(entry);
  const single = entry.kind === "images" ? null : (entry.files[0] ?? null);
  return (
    <section
      aria-label={`Artifact ${entry.title}`}
      className="flex min-h-0 min-w-0 flex-1 flex-col bg-card text-card-foreground outline-none"
      ref={root}
      tabIndex={-1}
    >
      <DockRow
        actions={
          <>
            <DockFullScreen />
            {single === null ? null : (
              <Tip text="Download">
                <a
                  aria-label="Download"
                  // `cn` merges the base `border-transparent` away so the outline variant keeps its border.
                  className={cn(
                    buttonVariants({ size: "dense", iconOnly: true, variant: "outline" }),
                  )}
                  download={single.split("/").pop() ?? single}
                  href={fileUrl(single, true)}
                >
                  <DownloadIcon aria-hidden="true" />
                </a>
              </Tip>
            )}
          </>
        }
        facts={
          <>
            <Icon aria-hidden="true" className="size-3.5 shrink-0 text-subtle-foreground" />
            <Tip text={entry.title}>
              <span className="min-w-12 truncate font-semibold text-foreground">{entry.title}</span>
            </Tip>
            <span className="shrink-0">{KIND_WORDS[entry.kind].one}</span>
            {ticket === "" ? null : (
              <Tip text={entry.slug ?? undefined}>
                <span className="min-w-0 truncate @max-md/row:hidden">{ticket}</span>
              </Tip>
            )}
            {entry.pr === null ? null : (
              <Tip text={`Pull request ${prRef(entry.pr)} on GitHub`}>
                <a
                  className="inline-flex shrink-0 items-center gap-1 font-mono text-primary underline-offset-2 hover:underline"
                  href={prUrl(entry.pr)}
                  rel="noreferrer"
                  target="_blank"
                >
                  {prRef(entry.pr)}
                  <ExternalLinkIcon aria-hidden="true" className="size-3" />
                </a>
              </Tip>
            )}
          </>
        }
      />
      <section
        aria-label={`Content of ${entry.title}`}
        className="min-h-0 flex-1 overflow-auto px-5 py-4 outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
        // biome-ignore lint/a11y/noNoninteractiveTabindex: a long document scrolls by keyboard only from a focusable region (axe scrollable-region-focusable).
        tabIndex={0}
      >
        <Body entry={entry} />
      </section>
    </section>
  );
}

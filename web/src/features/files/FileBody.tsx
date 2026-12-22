import { fileUrl, type OpenFile } from "@overlord/api/files/useFile";
import { type Lang, langOfPath } from "@overlord/core/files/highlight/languages";
import {
  BLOCK,
  linesOf,
  type TokenBlocks,
  type TokenLine,
} from "@overlord/core/files/highlight/protocol";
import { sizeWords } from "@overlord/core/files/size";
import { fullDateTime } from "@overlord/core/time";
import { DownloadIcon, ImageOffIcon } from "lucide-react";
import { memo, type RefObject, useEffect, useMemo, useRef, useState } from "react";
import { buttonVariants } from "@/components/atoms/Button";
import { Tokens } from "@/components/atoms/Tokens";
import { ViewableImage } from "@/components/molecules/ImageViewer";
import { Markdown, type MarkdownImage } from "@/components/organisms/Markdown";
import { useHighlight } from "@/lib/highlight/useHighlight";
import { useObjectUrl } from "./useObjectUrl";

/**
 * A picture a Markdown file names on the host, embedded at its own size within the panel's width, loaded as it comes
 * into view; a click opens the viewer. One that cannot load (missing, outside the readable roots) says so with its
 * alt text and path.
 */
const FileImage: MarkdownImage = ({ src, path, name }) => {
  const [failed, setFailed] = useState<string | null>(null);
  if (failed === src) {
    return (
      <span
        className="my-1 inline-flex max-w-full items-start gap-2 rounded-md border border-dashed border-border-strong px-3 py-2 text-sm text-muted-foreground"
        role="img"
        aria-label={`${name}: could not load ${path}`}
      >
        <ImageOffIcon aria-hidden="true" className="mt-0.5 size-4 shrink-0" />
        <span className="min-w-0 [overflow-wrap:anywhere]">
          <span className="block font-medium text-foreground">{name}</span>
          <span className="block font-mono text-xs">{path}</span>
          <span className="block text-xs">Could not load this image.</span>
        </span>
      </span>
    );
  }
  return (
    <ViewableImage className="inline-block max-w-full align-top" name={name} src={src}>
      <img
        alt={name}
        className="h-auto max-w-full rounded-md"
        loading="lazy"
        onError={() => setFailed(src)}
        src={src}
      />
    </ViewableImage>
  );
};

/**
 * One `BLOCK` of numbered lines, coloured once its `tokens` arrive; memoised, so a block arriving re-renders only
 * its own lines. A line longer than the panel wraps under its own number, never scrolling sideways. Off screen it is
 * neither laid out nor painted, its height held at its lines' (`leading-5`, one row each until first drawn), so a
 * long file costs what is in view.
 */
const Block = memo(function Block({
  start,
  lines,
  tokens,
  line,
  target,
}: {
  /** The block's first line, 1-based. */
  readonly start: number;
  readonly lines: readonly string[];
  readonly tokens: readonly TokenLine[] | null;
  /** The `:line` when it falls in this block, else null. */
  readonly line: number | null;
  readonly target: RefObject<HTMLDivElement | null>;
}) {
  const rows = lines.map((content, i) => {
    const n = start + i;
    const here = n === line;
    const coloured = tokens?.[i];
    return (
      <div
        className={here ? "flex bg-warn-core/20 dark:bg-warn-core/10" : "flex"}
        data-line={n}
        key={n}
        ref={here ? target : undefined}
      >
        <span
          aria-hidden="true"
          className={`w-12 shrink-0 select-none pr-4 text-right ${here ? "text-foreground" : "text-subtle-foreground"}`}
        >
          {n}
        </span>
        <span className="min-w-0 flex-1 whitespace-pre-wrap [overflow-wrap:anywhere]">
          {coloured === undefined ? content : <Tokens line={coloured} />}
        </span>
      </div>
    );
  });
  return (
    <div
      style={{
        containIntrinsicSize: `auto 0px auto ${lines.length * 1.25}rem`,
        contentVisibility: "auto",
      }}
    >
      {rows}
    </div>
  );
});

/** `text` as numbered lines, coloured by `blocks` as they arrive; `line` (1-based) tinted and scrolled into view. */
export function NumberedLines({
  text,
  line,
  blocks = null,
}: {
  readonly text: string;
  readonly line: number | null;
  /** The worker's blocks; null, or a block not yet arrived, renders that text plain. */
  readonly blocks?: TokenBlocks | null;
}) {
  const target = useRef<HTMLDivElement | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: replacement text can move or introduce the requested line.
  useEffect(() => {
    if (line !== null) {
      target.current?.scrollIntoView?.({ block: "center" });
    }
  }, [line, text]);
  const chunks = useMemo(() => {
    const lines = linesOf(text);
    return Array.from({ length: Math.ceil(lines.length / BLOCK) }, (_, b) =>
      lines.slice(b * BLOCK, (b + 1) * BLOCK),
    );
  }, [text]);
  return (
    <div className="font-mono text-xs leading-5" data-testid="file-lines">
      {chunks.map((lines, b) => {
        const start = b * BLOCK + 1;
        const inside = line !== null && line >= start && line < start + lines.length;
        return (
          <Block
            // biome-ignore lint/suspicious/noArrayIndexKey: a block is its place in the file.
            key={b}
            line={inside ? line : null}
            lines={lines}
            start={start}
            target={target}
            tokens={blocks?.[b] ?? null}
          />
        );
      })}
    </div>
  );
}

/**
 * `text` pretty-printed when it parses as JSON (a cut view does not), else as it is. Only for a view with no `:line`:
 * a line number names a line of the file on disk, so a view aimed at one numbers the file as it is.
 */
function pretty(text: string): string {
  try {
    return JSON.stringify(JSON.parse(text), null, 2);
  } catch {
    return text;
  }
}

/** The panel's one-line summary of a file: its kind, size, line count and modification time, and a cut view said so. */
export function fileFacts(file: OpenFile): string {
  const kind =
    file.kind === "json" ? "JSON" : `${file.kind.slice(0, 1).toUpperCase()}${file.kind.slice(1)}`;
  const lines = file.text === null ? null : linesOf(file.text).length;
  const at = file.mtime === null ? null : fullDateTime(file.mtime);
  const preview = file.downloadable
    ? "first 2 MB shown, download for the rest"
    : "first 2 MB shown, file too large to download";
  return [
    kind,
    sizeWords(file.size),
    lines === null ? null : `${lines} lines`,
    at === null ? null : `modified ${at}`,
    file.truncated ? preview : null,
  ]
    .filter((part): part is string => part !== null)
    .join(" · ");
}

/** A picture the panel shows from its bytes, inline; a click opens it in the viewer. */
function Picture({ blob, name }: { readonly blob: Blob | null; readonly name: string }) {
  const url = useObjectUrl(blob);
  return url === null ? null : (
    <ViewableImage className="block max-w-full" name={name} src={url}>
      <img alt="" className="max-w-full" src={url} />
    </ViewableImage>
  );
}

/** Code or JSON as numbered lines, coloured in `lang` as the highlight worker answers; plain while it has not. */
function Code({
  text,
  lang,
  line,
}: {
  readonly text: string;
  readonly lang: Lang | null;
  readonly line: number | null;
}) {
  const blocks = useHighlight(text, lang);
  return <NumberedLines blocks={blocks} line={line} text={text} />;
}

/** The file's content by its kind: Markdown rendered with its fences coloured, code and JSON numbered and coloured,
 * text numbered, pictures shown. */
export function FileBody({
  file,
  path,
  line,
}: {
  readonly file: OpenFile;
  readonly path: string;
  readonly line: number | null;
}) {
  const name = path.split("/").pop() ?? path;
  if (file.kind === "markdown" && file.text !== null) {
    return (
      <div className="text-sm leading-relaxed [overflow-wrap:anywhere]">
        <Markdown
          dir={path.slice(0, Math.max(path.lastIndexOf("/"), 0)) || "/"}
          fit={true}
          highlight={true}
          image={FileImage}
          text={file.text}
        />
      </div>
    );
  }
  if (file.kind === "json" && file.text !== null) {
    return (
      <Code
        key={path}
        lang="json"
        line={line}
        text={line === null ? pretty(file.text) : file.text}
      />
    );
  }
  if (file.kind === "code" && file.text !== null) {
    return <Code key={path} lang={langOfPath(path)} line={line} text={file.text} />;
  }
  if (file.text !== null) {
    return <NumberedLines key={path} line={line} text={file.text} />;
  }
  if (file.kind === "image") {
    return <Picture blob={file.blob} name={name} />;
  }
  if (!file.downloadable) {
    return (
      <p className="text-muted-foreground text-sm">
        This file can't be shown here. It's too large to download.
      </p>
    );
  }
  return (
    <div className="flex flex-col items-start gap-3 text-sm">
      <p className="text-muted-foreground">
        This file can't be shown here. Download it to open it.
      </p>
      <a
        className={buttonVariants({ size: "dense", variant: "outline" })}
        download={name}
        href={fileUrl(path, true)}
      >
        <DownloadIcon aria-hidden="true" />
        Download {name}
      </a>
    </div>
  );
}

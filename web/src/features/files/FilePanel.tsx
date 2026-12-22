import { fileUrl, type OpenFile, useFile } from "@overlord/api/files/useFile";
import { cn } from "cn";
import { ArrowLeftIcon, ArrowRightIcon, DownloadIcon } from "lucide-react";
import { useRef } from "react";
import { Button, buttonVariants } from "@/components/atoms/Button";
import { DockRow } from "@/components/atoms/DockRow";
import { Tip } from "@/components/atoms/Tooltip";
import { CopyButton } from "@/components/molecules/CopyButton";
import { DockFullScreen } from "@/features/dock/DockFullScreen";
import { useDock, useFocusRequest } from "@/features/dock/DockProvider";
import { FileBody, fileFacts } from "./FileBody";

/** The row's facts after the name: the file's facts once read, "reading…" until then, nothing when the read failed. */
function factsLine(file: OpenFile | undefined, failed: boolean): string {
  if (file !== undefined) {
    return fileFacts(file);
  }
  return failed ? "" : "reading…";
}

/**
 * A file off the host in the dock's Files tab, opened from a path a session wrote, a pin or a link: the second row (back
 * and forward through the tab's files, the name and folder, the file's facts; Copy path, Full screen, Download), then
 * its content in a region the keyboard can scroll. A sheet has no Full screen: it already is the focus.
 */
export function FilePanel({ path, line }: { readonly path: string; readonly line: number | null }) {
  const dock = useDock();
  const read = useFile(path);
  const root = useRef<HTMLElement>(null);
  useFocusRequest("files", () => root.current?.focus());
  const parts = path.split("/");
  const name = parts.pop() ?? path;
  const history = dock.state.files;
  return (
    <section
      aria-label={`File ${name}`}
      className="flex min-h-0 flex-1 flex-col bg-card text-card-foreground outline-none"
      ref={root}
      tabIndex={-1}
    >
      <DockRow
        actions={
          <>
            <CopyButton label="path" text={path} />
            <DockFullScreen />
            {!read.isError && read.data?.downloadable === true ? (
              <Tip text="Download">
                <a
                  aria-label="Download"
                  // `cn` merges the base `border-transparent` away so the outline variant keeps its border.
                  className={cn(
                    buttonVariants({ size: "dense", iconOnly: true, variant: "outline" }),
                  )}
                  download={name}
                  href={fileUrl(path, true)}
                >
                  <DownloadIcon aria-hidden="true" />
                </a>
              </Tip>
            ) : null}
          </>
        }
        facts={
          <>
            <Button
              aria-label="Back to the previous file"
              disabled={history === null || history.cursor === 0}
              onClick={dock.fileBack}
              size="dense"
              iconOnly
              title="Back"
              variant="ghost"
            >
              <ArrowLeftIcon />
            </Button>
            <Button
              aria-label="Forward to the next file"
              disabled={history === null || history.cursor >= history.entries.length - 1}
              onClick={dock.fileForward}
              size="dense"
              iconOnly
              title="Forward"
              variant="ghost"
            >
              <ArrowRightIcon />
            </Button>
            <Tip text={path}>
              <span className="min-w-12 truncate font-semibold text-foreground">{name}</span>
            </Tip>
            <Tip text={path}>
              <span className="min-w-0 truncate font-mono text-2xs [direction:rtl] max-w-[40%] @max-xl/row:hidden">
                {parts.join("/")}
              </span>
            </Tip>
            <span className="min-w-0 flex-1 truncate" role="status">
              {factsLine(read.data, read.isError)}
            </span>
          </>
        }
      />
      <section
        aria-label={`Content of ${name}`}
        className="min-h-0 flex-1 overflow-auto px-5 py-4 outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
        // biome-ignore lint/a11y/noNoninteractiveTabindex: a long file scrolls by keyboard only from a focusable region (axe scrollable-region-focusable).
        tabIndex={0}
      >
        {read.isError ? (
          <p className="text-sm text-destructive">
            This file can't be opened: {read.error.message}
          </p>
        ) : null}
        {read.data === undefined ? null : <FileBody file={read.data} line={line} path={path} />}
      </section>
    </section>
  );
}

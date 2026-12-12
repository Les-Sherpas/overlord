import type { Images, ToolRun } from "@overlord/core/chat/fold";
import { cn } from "cn";
import { CircleXIcon, WrenchIcon } from "lucide-react";
import { memo } from "react";
import { Spinner } from "@/components/ui/spinner";
import { ImageStrip, numbered } from "./ChatImage";
import { EventLine } from "./EventLine";
import { IrcLine } from "./IrcLine";

type Props = {
  /** The call's tool line (`bash: bun test`), or its tool's name when only the result is in view. */
  readonly line: string;
  /** The result's text from its persisted entry, or the live run's; null while none came. */
  readonly result: string | null;
  /** The result's pictures (a `read` of a screenshot), drawn under its text. */
  readonly images: Images;
  readonly error: boolean;
  /** The live run, when this stream saw it: its full arguments, whether it is still running, or its job backgrounded. */
  readonly run: ToolRun | undefined;
  /** The call's key in the transcript's open rows. */
  readonly openKey?: string | undefined;
};

/** The message a `write agent://<pid>` call sent, with its recipient: null for any other call, or one that failed. */
function sentOverIrc(
  line: string,
  run: ToolRun | undefined,
  error: boolean,
): { readonly peer: string; readonly text: string } | null {
  const pid = /^write: agent:\/\/([^\s/?]+)/u.exec(line)?.[1];
  const args = run?.args;
  if (error || pid === undefined || typeof args !== "object" || args === null) {
    return null;
  }
  const text = "content" in args ? args.content : undefined;
  return typeof text === "string" && text.trim() !== "" ? { peer: `agent ${pid}`, text } : null;
}

const BLOCK =
  "max-h-80 overflow-auto rounded-md bg-muted p-2 whitespace-pre-wrap font-mono [overflow-wrap:anywhere]";

/** A result of one short line reads as plain text under its call; anything longer sits in a box. */
const SHORT_RESULT = 100;

/**
 * One tool call, folded to its name and first argument; open, its arguments, its result and its pictures. A failed call
 * opens by itself, so the failure is where the summary says it is.
 */
export const ToolCall = memo(function ToolCall({
  error,
  images,
  line,
  openKey,
  result,
  run,
}: Props) {
  const sent = sentOverIrc(line, run, error);
  if (sent !== null) {
    return <IrcLine openKey={openKey} outgoing peer={sent.peer} text={sent.text} />;
  }
  const running = run !== undefined && !run.done;
  const backgrounded = run?.background === true;
  const short = result !== null && result.length <= SHORT_RESULT && !result.includes("\n");
  return (
    <EventLine
      body={
        <div className="flex flex-col gap-1">
          {run?.args === undefined ? null : (
            <pre className={BLOCK}>{JSON.stringify(run.args, null, 2)}</pre>
          )}
          {result === null && images.length === 0 ? (
            <p>{running ? "Running…" : "No result recorded."}</p>
          ) : null}
          {/* A result of pictures alone draws them, not an empty text block above. */}
          {result === null || (result === "" && images.length > 0) ? null : short ? (
            <p className={cn("font-mono [overflow-wrap:anywhere]", error && "text-destructive")}>
              {result}
            </p>
          ) : (
            <pre className={cn(BLOCK, error && "text-destructive")}>{result}</pre>
          )}
          {images.length === 0 ? null : (
            <ImageStrip images={numbered(images)} label="Images the tool returned" />
          )}
        </div>
      }
      className={cn(error && "text-destructive")}
      defaultOpen={error}
      detail={line}
      icon={running ? <Spinner /> : error ? <CircleXIcon /> : <WrenchIcon />}
      mono
      openKey={openKey}
      status={
        running || backgrounded || error ? (
          <>
            {running ? <span>running</span> : null}
            {backgrounded ? <span>backgrounded</span> : null}
            {error ? <span>failed</span> : null}
          </>
        ) : undefined
      }
      title={line}
    />
  );
});

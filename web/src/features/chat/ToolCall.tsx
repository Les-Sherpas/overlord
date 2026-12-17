import type { Images, ToolRun } from "@overlord/core/chat/fold";
import type { IrcSent } from "@overlord/core/chat/irc";
import { IrcNamesContext, recipientOf } from "@overlord/core/chat/ircNames";
import { cn } from "cn";
import { CircleXIcon, WrenchIcon } from "lucide-react";
import { memo, use } from "react";
import { ImageStrip, numbered } from "@/components/ImageThumb";
import { Spinner } from "@/components/ui/spinner";
import { EventLine } from "./EventLine";
import { IrcLine } from "./IrcLine";
import { transcriptText } from "./transcript.i18n";

type Props = {
  /** The call's tool line (`bash: bun test`), or its tool's name when only the result is in view. */
  readonly line: string;
  /** What a `write` to another agent sent, with the pid or name it went to: its words are not in the tool line. */
  readonly sent: IrcSent | null;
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
  sent,
}: Props) {
  const names = use(IrcNamesContext);
  if (sent !== null && !error) {
    return <IrcLine openKey={openKey} outgoing peer={recipientOf(sent, names)} text={sent.text} />;
  }
  // A message that failed: its recipient by name, never a pid to look up.
  const said = sent === null ? line : `write: ${recipientOf(sent, names)}`;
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
            <p>{transcriptText(running ? "running" : "noResult")}</p>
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
            <ImageStrip images={numbered(images)} label={transcriptText("toolImages")} />
          )}
        </div>
      }
      className={cn(error && "text-destructive")}
      defaultOpen={error}
      detail={said}
      icon={running ? <Spinner /> : error ? <CircleXIcon /> : <WrenchIcon />}
      mono
      openKey={openKey}
      status={
        running || backgrounded || error ? (
          <>
            {running ? <span>{transcriptText("statusRunning")}</span> : null}
            {backgrounded ? <span>{transcriptText("statusBackgrounded")}</span> : null}
            {error ? <span>{transcriptText("statusFailed")}</span> : null}
          </>
        ) : undefined
      }
      title={said}
    />
  );
});

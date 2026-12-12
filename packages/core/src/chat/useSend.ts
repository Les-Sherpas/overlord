import type { ImageContent, PromptBody } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import type { Dispatch, RefObject, SetStateAction } from "react";
import { useRef } from "react";
import { type RefRange, toWire } from "./chips";
import { commentOf, formatCited, type PendingCitation } from "./cite";
import { type AttachedFile, stillUploading, withAttachedFiles } from "./files";
import { BODY_CAP, bodyBytes } from "./images";
import { echoes } from "./outbox";
import { type Builtin, parseSlash } from "./slash";
import type { AttachedImage } from "./useAttachedImages";

/** Runs once a prompt was taken, with the text that went (what the agent's queue will list it as). */
export type Admitted = (message: string) => void;

type Sending = {
  /** The box's text and its chips: what a send from the box carries. */
  readonly text: string;
  readonly refs: readonly RefRange[];
  /** The text the box last drew: an agent command that lands clears the box only if nothing was typed since it went. */
  readonly drawnText: RefObject<string>;
  readonly cited: readonly PendingCitation[];
  readonly setCited: Dispatch<SetStateAction<readonly PendingCitation[]>>;
  readonly images: readonly AttachedImage[];
  readonly dropImages: (sent: readonly AttachedImage[]) => void;
  /** Files the prompt names by their path on the host, each stored before it goes. */
  readonly files: readonly AttachedFile[];
  readonly dropFiles: (sent: readonly AttachedFile[]) => void;
  /** Why nothing can be sent now; null when it can. */
  readonly disabled: string | null;
  /**
   * Posts the prompt. A message the agent echoes back (`echoes`) is drawn at once by the page, which keeps its failure and
   * its retry: this never rejects for one. Any other rejects when the prompt is refused.
   */
  readonly prompt: (body: PromptBody) => Promise<unknown>;
  readonly setError: (error: string | null) => void;
  /** Empties the box. */
  readonly clear: () => void;
  /** Runs a command the page handles itself. */
  readonly run: (command: Builtin, args: string) => void;
};

/**
 * Whether `words` are too few to send: nothing, with no image or file (they alone make a prompt) and no citation that
 * carries its own comment. Citations need words, the message's or each one's own comment: a message ends with them, so
 * its last excerpt is never what the server's trim reaches.
 */
function wordless(words: string, cited: readonly PendingCitation[], attached: number): boolean {
  const commented = cited.length > 0 && cited.every((c) => commentOf(c) !== "");
  return words === "" && !commented && (attached === 0 || cited.length > 0);
}

/** Why the prompt must wait for what it carries: an image still being prepared or failed, a file still uploading. */
export function holdingOf(
  images: readonly AttachedImage[],
  files: readonly AttachedFile[],
): string | null {
  if (images.some((image) => image.error !== null)) {
    return "An image did not attach: retry or remove it.";
  }
  if (images.some((image) => image.content === null)) {
    return "An image is still being prepared.";
  }
  const uploading = stillUploading(files);
  return uploading === undefined ? null : `${uploading.name} is still uploading.`;
}

/**
 * The prompt that sends `message`, and the excerpts it `carried`: an agent command (`/skill:x`) must start the message
 * to run, so it goes without the citations, which wait.
 */
function promptOf(
  message: string,
  attached: {
    readonly cited: readonly PendingCitation[];
    readonly images: readonly ImageContent[];
    readonly files: readonly AttachedFile[];
  },
  streamingBehavior: PromptBody["streamingBehavior"],
): { readonly body: PromptBody; readonly carried: readonly PendingCitation[] } {
  const carried = message.startsWith("/") ? [] : attached.cited;
  const body: PromptBody = {
    message: withAttachedFiles(formatCited(carried, message), attached.files),
    ...(streamingBehavior === undefined ? {} : { streamingBehavior }),
    ...(attached.images.length === 0 ? {} : { images: [...attached.images] }),
  };
  return { body, carried };
}

/**
 * What the composer sends: `send` posts the box's text (or a command's `raw` insert) with the images and excerpts it
 * carries; a command the page handles itself runs instead. `empty` is true when there is nothing to send (`wordless`).
 */
export function useSend({
  clear,
  cited,
  disabled,
  drawnText,
  dropFiles,
  dropImages,
  files,
  images,
  prompt,
  refs,
  run,
  setCited,
  setError,
  text,
}: Sending) {
  // Prompts posted and not yet answered: while one is, the agent is about to run a turn, so the next message steers it.
  const inFlight = useRef(0);

  /** Posts the prompt; false when it is refused here (over the body cap), true once it is on its way. */
  const post = (
    message: string,
    streamingBehavior: PromptBody["streamingBehavior"],
    admitted: Admitted | undefined,
  ): boolean => {
    const echoed = echoes(message);
    const behavior = streamingBehavior ?? (echoed && inFlight.current > 0 ? "steer" : undefined);
    const ready = images.flatMap((image) => (image.content === null ? [] : [image.content]));
    const { body, carried } = promptOf(message, { cited, files, images: ready }, behavior);
    if (bodyBytes(body) > BODY_CAP) {
      setError("The prompt is over 960 KiB: take an image out or shorten the text.");
      return false;
    }
    const carriedIds = new Set(carried.map((c) => c.id));
    const sentText = text;
    const sentImages = images;
    const sentFiles = files;
    const emptied = () => {
      dropImages(sentImages);
      dropFiles(sentFiles);
      setCited((now) => now.filter((c) => !carriedIds.has(c.id)));
    };
    inFlight.current += 1;
    const done = () => {
      inFlight.current -= 1;
    };
    if (echoed) {
      // The page draws the message, so the box empties with the send; a refusal comes back on the message, to retry.
      clear();
      emptied();
      void prompt(body)
        .then(() => admitted?.(body.message))
        .finally(done);
      return true;
    }
    prompt(body)
      .then(
        () => {
          // Only what went: text typed, an image attached or an excerpt cited while the prompt was in flight stays for
          // the next one.
          if (drawnText.current === sentText) {
            clear();
          }
          emptied();
          admitted?.(body.message);
        },
        (thrown: unknown) => setError(messageOf(thrown)),
      )
      .finally(done);
    return true;
  };

  const holding = holdingOf(images, files);

  /**
   * Sends `raw` (the box's text or a command's insert). True when it went: a prompt on its way, or a command run; false
   * when nothing happened (no words, not ready, an attachment held, over the cap), the reason on `setError` where there is
   * one. `admitted` runs with the prompt's text once the prompt was taken, never for a command or a refusal.
   */
  const send = (
    raw: string,
    streamingBehavior: PromptBody["streamingBehavior"],
    admitted?: Admitted,
  ): boolean => {
    // Chips go as the text the agent reads: only from the box's own text, never a command's insert.
    const message = (raw === text ? toWire(text, refs) : raw).trim();
    if (wordless(message, cited, images.length + files.length)) {
      return false;
    }
    if (disabled !== null) {
      setError(`Not sent: ${disabled}`);
      return false;
    }
    if (holding !== null) {
      setError(`Not sent: ${holding} Send once it is ready.`);
      return false;
    }
    setError(null);
    const command = parseSlash(message);
    if ("command" in command) {
      clear();
      run(command.command, command.args);
      return true;
    }
    return post(command.prompt, streamingBehavior, admitted);
  };

  return { empty: wordless(text.trim(), cited, images.length + files.length), holding, send };
}

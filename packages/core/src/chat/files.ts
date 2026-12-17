/**
 * Files attached to a prompt that cannot ride in it: a video, a PDF, an archive, anything but an image. The agent reads
 * each rpc command as one JSONL line of at most 1 MiB (`images.ts`), so such a file goes to overlordd first
 * (`POST /sessions/{id}/uploads`, stored in the session's own directory) and the prompt names its path: the agent opens
 * it with its own tools (ffmpeg for a video). overlordd takes up to `UPLOAD_MAX`; above it the file is refused where it
 * was added, saying why and what to do.
 */
import { sizeWords } from "../files/size";
import { chatText } from "./chat.i18n";

/** overlordd's cap on one upload (`UPLOAD_BODY_MAX`), in bytes. */
export const UPLOAD_MAX = 100 * 1024 * 1024;

/** A file the next prompt names; `path` is null while it uploads. */
export type AttachedFile = {
  readonly id: number;
  readonly name: string;
  readonly size: number;
  readonly type: string;
  readonly path: string | null;
};

/** What a file brings when it is added: its bytes, name and media type. */
export type AddedFile = Blob & { readonly name: string };

/** Why `file` cannot attach, in words that say what to do; null when it can. */
export function uploadRefusal(file: {
  readonly name: string;
  readonly size: number;
}): string | null {
  if (file.size <= UPLOAD_MAX) {
    return null;
  }
  return chatText("uploadTooBig", {
    max: sizeWords(UPLOAD_MAX),
    name: file.name,
    size: sizeWords(file.size),
  });
}

/** The first file still uploading; a prompt waits for it. */
export function stillUploading(files: readonly AttachedFile[]): AttachedFile | undefined {
  return files.find((file) => file.path === null);
}

/**
 * `message` with a line per stored file after it: its path, media type and size, which is all the agent needs to open
 * it. A file still uploading is left out (`stillUploading` keeps a prompt from going before it is stored).
 */
export function withAttachedFiles(message: string, files: readonly AttachedFile[]): string {
  const lines = files.flatMap((file) =>
    file.path === null
      ? []
      : [
          // i18n-ignore: line read by the agent
          `Attached file: ${file.path} (${file.type || "unknown type"}, ${sizeWords(file.size)})`,
        ],
  );
  if (lines.length === 0) {
    return message;
  }
  return message === "" ? lines.join("\n") : `${message}\n\n${lines.join("\n")}`;
}

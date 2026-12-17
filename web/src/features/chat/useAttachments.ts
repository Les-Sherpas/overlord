import { useUploadFile } from "@overlord/api/chat/uploads";
import type { Draft } from "@overlord/core/chat/draft";
import { useAttachedFiles } from "@overlord/core/chat/useAttachedFiles";
import { type Previews, useAttachedImages } from "@overlord/core/chat/useAttachedImages";
import type { ClipboardEvent, DragEvent } from "react";
import { splitFiles } from "./AttachmentChips";
import { browserCanvas } from "./browserCanvas";
import { composerText } from "./composer.i18n";

/** Local previews of added images. */
const objectUrls: Previews = {
  create: (file) => URL.createObjectURL(file),
  revoke: (url) => URL.revokeObjectURL(url),
};

/**
 * What the next prompt carries besides its text: images (`useAttachedImages`), sent in the prompt itself, and any other
 * file (`useAttachedFiles`), stored on the host and named by its path. Both come from pasting into the box, dropping on
 * the composer, or the attach button's picker (`attach`). `kept`: a kept draft, whose attachments come back.
 */
export function useAttachments(
  session: string,
  project: string,
  report: (error: string | null) => void,
  kept: Draft | null,
) {
  const images = useAttachedImages(report, browserCanvas, objectUrls, kept?.images);
  const files = useAttachedFiles(report, useUploadFile(session, project), kept?.files);
  const attach = (added: readonly File[]) => {
    const split = splitFiles(added);
    if (split.images.length > 0) {
      images.attach(split.images);
    }
    if (split.others.length > 0) {
      files.attach(split.others);
    }
  };
  return {
    attach,
    /** The bytes of each attached image, in order: what a kept draft holds. */
    imageBlobs: images.blobs,
    dropFiles: files.drop,
    dropImages: images.drop,
    files: files.files,
    images: images.images,
    /**
     * A dropped file never opens in the tab, which would lose the draft: it attaches while the session can take
     * messages (`notReady` null), else the drop says why nothing attached.
     */
    onDrop: (event: DragEvent<HTMLDivElement>, notReady: string | null) => {
      if (!event.dataTransfer.types.includes("Files")) {
        return;
      }
      event.preventDefault();
      if (notReady === null) {
        attach([...event.dataTransfer.files]);
      } else {
        report(composerText("notAttached", { reason: notReady }));
      }
    },
    /** A paste that carries files attaches them instead of pasting their names as text. */
    onPaste: (event: ClipboardEvent<HTMLTextAreaElement>) => {
      const pasted = [...event.clipboardData.files];
      if (pasted.length > 0) {
        event.preventDefault();
        attach(pasted);
      }
    },
    removeFile: files.remove,
    removeImage: images.remove,
    retryImage: images.retry,
  };
}

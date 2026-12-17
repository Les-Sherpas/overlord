import type { AttachedFile } from "@overlord/core/chat/files";
import type { AttachedImage } from "@overlord/core/chat/useAttachedImages";
import { sizeWords } from "@overlord/core/files/size";
import { cn } from "cn";
import { FileIcon, FileVideoIcon, RotateCwIcon, XIcon } from "lucide-react";
import { ViewableImage } from "@/components/ImageViewer";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { composerText } from "./composer.i18n";

/** The files a paste, a drop or the picker carries: images ride in the prompt, any other file is uploaded. */
export function splitFiles(files: readonly File[]): { images: File[]; others: File[] } {
  const images: File[] = [];
  const others: File[] = [];
  for (const file of files) {
    (file.type.startsWith("image/") ? images : others).push(file);
  }
  return { images, others };
}

/** The other files the next prompt names, each with its size, a spinner while it uploads, and a way to take it out. */
export function FileChips({
  files,
  remove,
}: {
  readonly files: readonly AttachedFile[];
  readonly remove: (id: number) => void;
}) {
  if (files.length === 0) {
    return null;
  }
  return (
    <ul aria-label={composerText("attachedFiles")} className="flex flex-wrap gap-2">
      {files.map((file) => {
        const Icon = file.type.startsWith("video/") ? FileVideoIcon : FileIcon;
        return (
          <li
            className="flex h-8 max-w-full items-center gap-1.5 rounded-md bg-muted/50 pr-1 pl-2 text-xs ring-1 ring-foreground/10"
            key={file.id}
          >
            {file.path === null ? (
              <Spinner aria-hidden="true" className="size-3.5 shrink-0" />
            ) : (
              <Icon aria-hidden="true" className="size-3.5 shrink-0 text-muted-foreground" />
            )}
            <span className="truncate" title={file.path ?? file.name}>
              {file.name}
            </span>
            <span className="shrink-0 text-muted-foreground tabular-nums">
              {file.path === null
                ? composerText("uploadingSize", { size: sizeWords(file.size) })
                : sizeWords(file.size)}
            </span>
            <Button
              aria-label={composerText("removeFile", { name: file.name })}
              className="shrink-0 pointer-coarse:size-8"
              onClick={() => remove(file.id)}
              size="icon-xs"
              variant="ghost"
            >
              <XIcon />
            </Button>
          </li>
        );
      })}
    </ul>
  );
}

/**
 * The images the next prompt carries, as thumbnails the user can take back out. Each shows its local preview from the
 * moment it is added: a spinner while it is prepared, a retry when preparing failed.
 */
export function ImageChips({
  images,
  remove,
  retry,
}: {
  readonly images: readonly AttachedImage[];
  readonly remove: (id: number) => void;
  readonly retry: (id: number) => void;
}) {
  if (images.length === 0) {
    return null;
  }
  return (
    <ul aria-label={composerText("attachedImages")} className="flex flex-wrap gap-2">
      {images.map((image, index) => {
        const name = composerText("attachedImage", { n: index + 1, total: images.length });
        return (
          <li className="relative" key={image.id}>
            <ViewableImage className="block" name={name} src={image.preview}>
              <img
                alt=""
                className={cn(
                  "size-14 rounded-md object-cover ring-1 ring-foreground/10",
                  image.content === null && "opacity-60",
                )}
                src={image.preview}
              />
            </ViewableImage>
            {image.content === null && image.error === null ? (
              <span
                className="pointer-events-none absolute inset-0 flex items-center justify-center"
                role="status"
              >
                <Spinner
                  aria-label={composerText("preparingImage", { n: index + 1 })}
                  className="size-5"
                />
              </span>
            ) : null}
            {image.error === null ? null : (
              <Button
                aria-label={composerText("retryImage", { error: image.error, n: index + 1 })}
                className="absolute inset-x-1 bottom-1 h-5 text-xs"
                onClick={() => retry(image.id)}
                size="xs"
                title={image.error}
                variant="destructive"
              >
                <RotateCwIcon /> {composerText("retry")}
              </Button>
            )}
            <Button
              aria-label={composerText("removeImage", { n: index + 1 })}
              className="absolute top-1 right-1 pointer-coarse:size-8"
              onClick={() => remove(image.id)}
              size="icon-xs"
              variant="secondary"
            >
              <XIcon />
            </Button>
          </li>
        );
      })}
    </ul>
  );
}

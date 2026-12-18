import { cn } from "cn";
import { ViewableImage } from "@/components/molecules/ImageViewer";

/** One picture to show: where its bytes are (a data URI or the image route) and what to call it. */
type Picture = { readonly src: string; readonly name: string };

/**
 * A picture as a thumbnail; a click opens it in the viewer. Every picture in the chat and in asks is drawn by this one;
 * `small` is a line's thumbnail (a queued message's row), not a message's.
 */
export function ImageThumb({ src, name, small = false }: Picture & { readonly small?: boolean }) {
  return (
    <ViewableImage className="inline-block align-top" name={name} src={src}>
      <img
        alt=""
        className={cn(
          "rounded-md object-cover ring-1 ring-foreground/10",
          small ? "size-7 rounded-sm" : "size-20",
        )}
        src={src}
      />
    </ViewableImage>
  );
}

/** Several pictures as a row of thumbnails, wrapping; `label` names the list; `small` as `ImageThumb`'s. */
export function ImageStrip({
  className,
  images,
  label,
  small = false,
}: {
  readonly className?: string;
  readonly images: readonly Picture[];
  readonly label: string;
  readonly small?: boolean;
}) {
  return (
    <ul aria-label={label} className={cn("flex flex-wrap", small ? "gap-1" : "gap-2", className)}>
      {images.map((image, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: a picture is its place in the list.
        <li className={small ? "flex" : undefined} key={index}>
          <ImageThumb name={image.name} small={small} src={image.src} />
        </li>
      ))}
    </ul>
  );
}

/** A message's or a result's pictures, numbered as they come: `Image 1 of 2`. */
export function numbered(
  images: readonly { readonly data: string; readonly mimeType: string }[],
): Picture[] {
  return images.map((image, index) => ({
    name: `Image ${index + 1} of ${images.length}`,
    src: `data:${image.mimeType};base64,${image.data}`,
  }));
}

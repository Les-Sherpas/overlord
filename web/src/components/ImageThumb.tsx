import { cn } from "cn";
import { ViewableImage } from "./ImageViewer";
import { kitText } from "./kit.i18n";

/** One picture to show: where its bytes are (a data URI or the image route) and what to call it. */
type Picture = { readonly src: string; readonly name: string };

/** A picture as a thumbnail; a click opens it in the viewer. Every picture in the chat and in asks is drawn by this one. */
export function ImageThumb({ src, name }: Picture) {
  return (
    <ViewableImage className="inline-block align-top" name={name} src={src}>
      <img alt="" className="size-20 rounded-md object-cover ring-1 ring-foreground/10" src={src} />
    </ViewableImage>
  );
}

/** Several pictures as a row of thumbnails, wrapping; `label` names the list. */
export function ImageStrip({
  className,
  images,
  label,
}: {
  readonly className?: string;
  readonly images: readonly Picture[];
  readonly label: string;
}) {
  return (
    <ul aria-label={label} className={cn("flex flex-wrap gap-2", className)}>
      {images.map((image, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: a picture is its place in the list.
        <li key={index}>
          <ImageThumb name={image.name} src={image.src} />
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
    name: kitText("imageNumbered", { count: images.length, index: index + 1 }),
    src: `data:${image.mimeType};base64,${image.data}`,
  }));
}

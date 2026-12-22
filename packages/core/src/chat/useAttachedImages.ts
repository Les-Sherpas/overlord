import type { ImageContent } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useCallback, useEffect, useRef, useState } from "react";
import { admit, type Canvas, digestOf, encodeImage, MAX_IMAGES } from "./images";

/**
 * An image the next prompt carries. It joins the list the moment it is pasted, dropped or picked, with a local
 * `preview`; `content` is the prompt-ready encoding, null while it is being prepared (`error` null) or after it failed
 * (`error` says why, `retry` tries again).
 */
export type AttachedImage = {
  readonly id: number;
  readonly preview: string;
  readonly content: ImageContent | null;
  readonly error: string | null;
};

/** Local previews of an added image: the platform's object URLs. */
export type Previews = {
  readonly create: (file: Blob) => string;
  readonly revoke: (url: string) => void;
};

type AttachedImages = {
  readonly images: readonly AttachedImage[];
  /** Shows each file at once, then encodes it; a duplicate of an attached image is taken out and reported. */
  readonly attach: (added: readonly Blob[]) => void;
  readonly remove: (id: number) => void;
  /** Prepares an image whose encoding failed once more. */
  readonly retry: (id: number) => void;
  /** Takes out the images a prompt carried: one attached while it was in flight stays for the next. */
  readonly drop: (sent: readonly AttachedImage[]) => void;
  /** The bytes of each attached image, in the order shown: what a kept draft holds. */
  readonly blobs: () => readonly Blob[];
};

/**
 * The images the next prompt carries, each shown before it is encoded; failures stay on their image. `initial`: the
 * images of a kept draft, attached again once mounted.
 */
export function useAttachedImages(
  report: (error: string | null) => void,
  canvas: Canvas<ImageBitmap>,
  previews: Previews,
  initial: readonly Blob[] = [],
): AttachedImages {
  const [images, setImages] = useState<readonly AttachedImage[]>([]);
  // The platform owns a preview for its whole lifetime, including effect replay.
  const [previewOwner] = useState(() => previews);
  const active = useRef(false);
  // As the last change left them, ahead of the render: work that settles later reads what the others did meanwhile.
  const latest = useRef<readonly AttachedImage[]>([]);
  const nextId = useRef(0);
  const sources = useRef(new Map<number, Blob>());
  const digests = useRef(new Map<number, string>());
  const put = (next: readonly AttachedImage[]) => {
    latest.current = next;
    setImages(next);
  };
  const present = (id: number) => active.current && latest.current.some((image) => image.id === id);
  const take = (ids: ReadonlySet<number>) => {
    for (const image of latest.current) {
      if (ids.has(image.id)) {
        previewOwner.revoke(image.preview);
        sources.current.delete(image.id);
        digests.current.delete(image.id);
      }
    }
    put(latest.current.filter((image) => !ids.has(image.id)));
  };
  const change = (id: number, patch: Partial<AttachedImage>) =>
    put(latest.current.map((image) => (image.id === id ? { ...image, ...patch } : image)));
  const fail = (id: number, error: string) => {
    change(id, { content: null, error });
    report(error);
  };

  const encode = async (id: number, file: Blob) => {
    try {
      const encoded = await encodeImage(file, canvas);
      if (!present(id)) {
        return;
      }
      const ready = latest.current.flatMap((image) =>
        image.id !== id && image.content !== null ? [image.content] : [],
      );
      const result = admit(ready, encoded);
      if ("refused" in result) {
        fail(id, result.refused);
      } else {
        change(id, { content: encoded, error: null });
      }
    } catch (thrown) {
      if (present(id)) {
        fail(id, messageOf(thrown));
      }
    }
  };

  // The earliest image with a content hash stays; a later one with the same hash is the same picture pasted again.
  const dedupe = async (id: number, file: Blob) => {
    let digest: string;
    try {
      digest = await digestOf(file);
    } catch {
      return;
    }
    if (!present(id)) {
      return;
    }
    digests.current.set(id, digest);
    const [, ...later] = latest.current.filter((image) => digests.current.get(image.id) === digest);
    if (later.length > 0) {
      take(new Set(later.map((image) => image.id)));
      report("That image is already attached.");
    }
  };

  const attach = (added: readonly Blob[]) => {
    report(null);
    let refused = 0;
    for (const file of added) {
      if (latest.current.length >= MAX_IMAGES) {
        refused += 1;
        continue;
      }
      nextId.current += 1;
      const id = nextId.current;
      sources.current.set(id, file);
      put([
        ...latest.current,
        { content: null, error: null, id, preview: previewOwner.create(file) },
      ]);
      void dedupe(id, file);
      void encode(id, file);
    }
    if (refused > 0) {
      report(`A prompt carries at most ${MAX_IMAGES} images: ${refused} not attached.`);
    }
  };

  // Reads refs alone: one function for the hook's life, so an effect may depend on it.
  const blobs = useCallback(
    () =>
      latest.current.flatMap((image) => {
        const source = sources.current.get(image.id);
        return source === undefined ? [] : [source];
      }),
    [],
  );

  useEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
      const released = latest.current;
      if (released.length === 0) {
        return;
      }
      // StrictMode cleans up and immediately sets up again without releasing the draft or its preview URLs.
      queueMicrotask(() => {
        if (!active.current) {
          for (const image of released) {
            previewOwner.revoke(image.preview);
          }
        }
      });
    };
  }, [previewOwner]);

  // Once, on mount: the draft's images are the ones this mount starts with, never attached again on a later render.
  const restored = useRef(false);
  useEffect(() => {
    if (!restored.current && initial.length > 0) {
      restored.current = true;
      attach(initial);
    }
  });

  return {
    attach,
    blobs,
    drop: (sent) => take(new Set(sent.map((image) => image.id))),
    images,
    remove: (id) => take(new Set([id])),
    retry: (id) => {
      const file = sources.current.get(id);
      if (file !== undefined) {
        change(id, { error: null });
        void encode(id, file);
      }
    },
  };
}

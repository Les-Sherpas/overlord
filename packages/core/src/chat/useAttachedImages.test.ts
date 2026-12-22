// @vitest-environment jsdom
import type { ImageContent } from "@overlord/api/client/types.gen";
import { act, renderHook, waitFor } from "@testing-library/react";
import { StrictMode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type * as Images from "./images";
import { type Previews, useAttachedImages } from "./useAttachedImages";

/** Each image encoding in flight, in call order, settled by the test. */
const encodings = vi.hoisted(
  () => [] as { resolve: (image: ImageContent) => void; reject: (e: unknown) => void }[],
);

vi.mock("./images", async (importOriginal) => {
  const actual = await importOriginal<typeof Images>();
  return {
    ...actual,
    encodeImage: vi.fn(() => {
      const { promise, resolve, reject } = Promise.withResolvers<ImageContent>();
      encodings.push({ reject, resolve });
      return promise;
    }),
  };
});

const canvas = { decode: vi.fn(), encode: vi.fn() };

function fakePreviews() {
  let made = 0;
  const revoked: string[] = [];
  const previews: Previews = {
    create: () => {
      made += 1;
      return `blob:preview-${made}`;
    },
    revoke: (url) => revoked.push(url),
  };
  return { previews, revoked };
}

const png = (bytes: string) => new Blob([bytes], { type: "image/png" });
const content = (data: string): ImageContent => ({ data, mimeType: "image/jpeg", type: "image" });

beforeEach(() => {
  encodings.length = 0;
});

describe("the images a prompt carries", () => {
  it("keeps a restored draft image usable through StrictMode's effect replay", async () => {
    const { previews, revoked } = fakePreviews();
    const file = png("kept");
    const { result, unmount } = renderHook(
      () => useAttachedImages(vi.fn(), canvas, previews, [file]),
      { wrapper: StrictMode },
    );
    await act(async () => encodings.at(-1)?.resolve(content("kept")));
    const preview = result.current.images[0]?.preview;
    expect(result.current.images).toMatchObject([{ content: content("kept") }]);
    expect(result.current.blobs()).toEqual([file]);
    expect(revoked).not.toContain(preview);

    await act(async () => unmount());
    expect(revoked).toContain(preview);
  });

  it("shows a pasted image with its local preview at once, preparing, then ready", async () => {
    const { previews } = fakePreviews();
    const { result } = renderHook(() => useAttachedImages(vi.fn(), canvas, previews));
    act(() => result.current.attach([png("shot")]));
    expect(result.current.images).toEqual([
      { content: null, error: null, id: 1, preview: "blob:preview-1" },
    ]);
    await act(async () => encodings[0]?.resolve(content("c2hvdA==")));
    expect(result.current.images).toMatchObject([{ content: content("c2hvdA=="), error: null }]);
  });

  it("keeps one image when the same one is pasted twice, and says it is already there", async () => {
    const report = vi.fn();
    const { previews, revoked } = fakePreviews();
    const { result } = renderHook(() => useAttachedImages(report, canvas, previews));
    act(() => result.current.attach([png("same")]));
    act(() => result.current.attach([png("same")]));
    await waitFor(() => expect(result.current.images.map((i) => i.id)).toEqual([1]));
    expect(revoked).toEqual(["blob:preview-2"]);
    expect(report).toHaveBeenLastCalledWith("That image is already attached.");
    // The duplicate's encoding settling later adds nothing back.
    await act(async () => {
      encodings[1]?.resolve(content("dup"));
      encodings[0]?.resolve(content("one"));
    });
    expect(result.current.images).toMatchObject([{ content: content("one"), id: 1 }]);
  });

  it("keeps both of two different images pasted back to back, in paste order", async () => {
    const { previews } = fakePreviews();
    const { result } = renderHook(() => useAttachedImages(vi.fn(), canvas, previews));
    act(() => result.current.attach([png("one")]));
    act(() => result.current.attach([png("two")]));
    await act(async () => {
      encodings[1]?.resolve(content("two"));
      encodings[0]?.resolve(content("one"));
    });
    expect(result.current.images.map((i) => i.content?.data)).toEqual(["one", "two"]);
  });

  it("marks an image whose encoding failed, and a retry prepares it again", async () => {
    const { previews } = fakePreviews();
    const { result } = renderHook(() => useAttachedImages(vi.fn(), canvas, previews));
    act(() => result.current.attach([png("broken")]));
    await act(async () => encodings[0]?.reject(new Error("this browser cannot draw the image")));
    expect(result.current.images).toMatchObject([
      { content: null, error: "this browser cannot draw the image", id: 1 },
    ]);
    act(() => result.current.retry(1));
    expect(result.current.images).toMatchObject([{ content: null, error: null, id: 1 }]);
    await act(async () => encodings[1]?.resolve(content("ok")));
    expect(result.current.images).toMatchObject([{ content: content("ok"), error: null }]);
  });

  it("marks an image the prompt body cannot hold with the reason", async () => {
    const { previews } = fakePreviews();
    const { result } = renderHook(() => useAttachedImages(vi.fn(), canvas, previews));
    act(() => result.current.attach([png("huge")]));
    await act(async () => encodings[0]?.resolve(content("x".repeat(1024 * 1024))));
    expect(result.current.images).toMatchObject([
      { content: null, error: "The image is over 960 KiB even scaled down." },
    ]);
  });

  it("refuses a fifth image at once and keeps the four", () => {
    const report = vi.fn();
    const { previews } = fakePreviews();
    const { result } = renderHook(() => useAttachedImages(report, canvas, previews));
    act(() => result.current.attach(["a", "b", "c", "d", "e"].map(png)));
    expect(result.current.images).toHaveLength(4);
    expect(report).toHaveBeenLastCalledWith("A prompt carries at most 4 images: 1 not attached.");
  });

  it("drops only the images a prompt carried, and frees their previews", async () => {
    const { previews, revoked } = fakePreviews();
    const { result } = renderHook(() => useAttachedImages(vi.fn(), canvas, previews));
    act(() => result.current.attach([png("one")]));
    const sent = result.current.images;
    act(() => result.current.attach([png("two")]));
    act(() => result.current.drop(sent));
    expect(result.current.images.map((i) => i.id)).toEqual([2]);
    expect(revoked).toEqual(["blob:preview-1"]);
    act(() => result.current.remove(2));
    expect(result.current.images).toEqual([]);
    expect(revoked).toEqual(["blob:preview-1", "blob:preview-2"]);
  });
});

// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { type AddedFile, UPLOAD_MAX } from "./files";
import { type Upload, useAttachedFiles } from "./useAttachedFiles";

function added(name: string, size: number, type = "video/mp4"): AddedFile {
  const file = new Blob(["x"], { type });
  Object.defineProperty(file, "size", { value: size });
  return Object.assign(file, { name });
}

/** An upload the test settles: each call's resolve and reject, in call order. */
function pendingUploads() {
  const calls: { name: string; resolve: (path: string) => void; reject: (e: unknown) => void }[] =
    [];
  const upload: Upload = (file, name) => {
    const { promise, resolve, reject } = Promise.withResolvers<{ path: string; size: number }>();
    calls.push({ name, reject, resolve: (path) => resolve({ path, size: file.size }) });
    return promise;
  };
  return { calls, upload };
}

describe("the files a prompt names", () => {
  it("shows a large video uploading at once, then its stored path", async () => {
    const report = vi.fn();
    const { calls, upload } = pendingUploads();
    const { result } = renderHook(() => useAttachedFiles(report, upload));
    act(() => result.current.attach([added("clip.mp4", 11_296_009)]));
    expect(result.current.files).toMatchObject([
      { name: "clip.mp4", path: null, size: 11_296_009 },
    ]);
    await act(async () => calls[0]?.resolve("/s/uploads/1-clip.mp4"));
    expect(result.current.files).toMatchObject([{ path: "/s/uploads/1-clip.mp4" }]);
    expect(report).toHaveBeenLastCalledWith(null);
  });

  it("refuses a file over the cap by name without uploading it, and still uploads the rest", () => {
    const report = vi.fn();
    const { calls, upload } = pendingUploads();
    const { result } = renderHook(() => useAttachedFiles(report, upload));
    act(() =>
      result.current.attach([
        added("talk.mov", UPLOAD_MAX + 1),
        added("ok.pdf", 10, "application/pdf"),
      ]),
    );
    expect(calls.map((c) => c.name)).toEqual(["ok.pdf"]);
    expect(result.current.files.map((f) => f.name)).toEqual(["ok.pdf"]);
    expect(report).toHaveBeenLastCalledWith(
      "talk.mov is 100.0 MB: a prompt attaches files up to 100.0 MB. Cut or compress it, or give the agent its path on the host.",
    );
  });

  it("takes a file overlordd refused back out and says why, in overlordd's words", async () => {
    const report = vi.fn();
    const { calls, upload } = pendingUploads();
    const { result } = renderHook(() => useAttachedFiles(report, upload));
    act(() => result.current.attach([added("clip.mp4", 5)]));
    await act(async () => calls[0]?.reject({ error: "no session q" }));
    expect(result.current.files).toEqual([]);
    expect(report).toHaveBeenLastCalledWith("clip.mp4 did not attach: no session q");
  });

  it("keeps a file attached while a prompt was in flight, and one removed mid-upload stays out", async () => {
    const { calls, upload } = pendingUploads();
    const { result } = renderHook(() => useAttachedFiles(vi.fn(), upload));
    act(() => result.current.attach([added("one.mp4", 1)]));
    await act(async () => calls[0]?.resolve("/s/one.mp4"));
    const sent = result.current.files;
    act(() => result.current.attach([added("two.mp4", 1), added("three.mp4", 1)]));
    act(() => result.current.remove(result.current.files[2]?.id ?? -1));
    await act(async () => calls[2]?.resolve("/s/three.mp4"));
    act(() => result.current.drop(sent));
    expect(result.current.files.map((f) => f.name)).toEqual(["two.mp4"]);
  });
});

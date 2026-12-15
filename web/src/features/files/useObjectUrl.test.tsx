import { renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useObjectUrl } from "./useObjectUrl";

describe("useObjectUrl", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("makes a URL per blob, revokes the old one, and never reads it for another blob", () => {
    let made = 0;
    vi.spyOn(URL, "createObjectURL").mockImplementation(() => `blob:${++made}`);
    const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => undefined);
    const first = new Blob(["a"]);
    const second = new Blob(["b"]);
    const drawn: (string | null)[] = [];
    const { rerender, result, unmount } = renderHook(
      ({ blob }: { blob: Blob | null }) => {
        const url = useObjectUrl(blob);
        drawn.push(url);
        return url;
      },
      { initialProps: { blob: first as Blob | null } },
    );
    expect(result.current).toBe("blob:1");
    drawn.length = 0;
    rerender({ blob: second });
    expect(revoke).toHaveBeenCalledWith("blob:1");
    expect(result.current).toBe("blob:2");
    expect(drawn).not.toContain("blob:1");
    drawn.length = 0;
    rerender({ blob: null });
    expect(drawn).toEqual([null]);
    expect(revoke).toHaveBeenCalledWith("blob:2");
    unmount();
  });
});

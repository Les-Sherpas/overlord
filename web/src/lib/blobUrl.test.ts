import { afterEach, describe, expect, it, vi } from "vitest";
import { REVOKE_AFTER_MS, revokingUrl } from "./blobUrl";

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("a revoking object URL", () => {
  it("stays alive for the grace and is revoked after it", () => {
    vi.useFakeTimers();
    vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:one");
    const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => undefined);
    expect(revokingUrl(new Blob(["x"]))).toBe("blob:one");
    vi.advanceTimersByTime(REVOKE_AFTER_MS - 1);
    expect(revoke).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(revoke).toHaveBeenCalledWith("blob:one");
  });
});

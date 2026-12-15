import type { Notice, NoticeEntry } from "@overlord/core/notify/notify";
import { notifications } from "@/features/notify/notify";

/** Every notification posted so far in this test, newest first (the store is reset after each test). */
export function posted(): readonly NoticeEntry[] {
  return notifications.snapshot().entries;
}

/** The newest notification posted, or undefined while none was. */
export function lastNotice(): Notice | undefined {
  return posted()[0]?.notice;
}

/** The newest notification of `kind`, or undefined. */
export function lastOfKind(kind: Notice["kind"]): Notice | undefined {
  return posted().find((entry) => entry.notice.kind === kind)?.notice;
}

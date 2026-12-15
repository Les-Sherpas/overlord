import { useMediaQuery } from "@/lib/media";

const MOBILE_BREAKPOINT = 768;

const narrowByWidth = () => globalThis.innerWidth < MOBILE_BREAKPOINT;

/** The query's own answer when the browser has it; the viewport width is the fallback. */
export function useIsMobile(): boolean {
  return useMediaQuery(`(max-width: ${MOBILE_BREAKPOINT - 1}px)`, narrowByWidth);
}

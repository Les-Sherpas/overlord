import * as React from "react";

const MOBILE_BREAKPOINT = 768;

/** The query's own answer when the browser has it; the viewport width is the fallback. */
function isNarrowViewport(): boolean {
  const mql = globalThis.matchMedia?.(`(max-width: ${MOBILE_BREAKPOINT - 1}px)`);
  return mql?.matches ?? globalThis.innerWidth < MOBILE_BREAKPOINT;
}

export function useIsMobile() {
  const [isMobile, setIsMobile] = React.useState(isNarrowViewport);

  React.useEffect(() => {
    const mql = globalThis.matchMedia?.(`(max-width: ${MOBILE_BREAKPOINT - 1}px)`);
    const onChange = () => {
      setIsMobile(isNarrowViewport());
    };
    mql?.addEventListener("change", onChange);
    onChange();
    return () => mql?.removeEventListener("change", onChange);
  }, []);

  return isMobile;
}

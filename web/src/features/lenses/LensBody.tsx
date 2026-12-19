import {
  LENS_BRIDGE,
  LENS_RESPONSE,
  type LensRequest,
  lensRequestOf,
} from "@overlord/core/lenses/bridge";
import {
  LENS_THEME,
  type LensTheme,
  lensBaseSheet,
  lensHeightOf,
  lensSrcDoc,
} from "@overlord/core/lenses/frame";
import { THEME_TOKENS } from "@overlord/core/theme/themeTokens";
import { cn } from "cn";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { LENS_KIT_SHEET } from "./lensKit";

/** Before the frame reports its height: about four lines of text, so a lens does not jump from nothing. */
const FIRST_HEIGHT = 96;

/** The theme as the page resolves it where the frame sits: inside `.reading`, the chat's own tokens apply. */
function themeAt(element: Element): LensTheme {
  const style = getComputedStyle(element);
  const read = (property: string) => style.getPropertyValue(property).trim();
  return {
    colours: Object.fromEntries(THEME_TOKENS.map((token) => [token, read(`--${token}`)])),
    scheme: document.documentElement.classList.contains("dark") ? "dark" : "light",
    text: {
      family: read("--reading-font") || style.fontFamily,
      leading: read("--chat-leading"),
      mono: read("--font-mono"),
      size: read("--chat-label"),
    },
  };
}

/**
 * The only way a lens's HTML is drawn: in a frame that runs its scripts and nothing else. `sandbox="allow-scripts"`
 * alone gives it an opaque origin, so it reads none of this app's storage or cookies and cannot reach its DOM or submit
 * forms, and the CSP closes the network (`LENS_CSP`). The buttons are never in the body: the host draws them outside
 * the frame (`LensMessage`). The body is drawn on the chat's theme (`lensBaseSheet`), a change of theme is posted to the
 * frame without reloading it, and the frame is as tall as its content, up to a cap past which it scrolls.
 */
export function LensBody({
  html,
  title,
  className,
  onRequest,
}: {
  readonly html: string;
  readonly title: string;
  readonly className?: string | undefined;
  /** Set for a lens: the frame gets `window.overlord`, and each request it posts is handed here with how to answer it. */
  readonly onRequest?: (
    request: LensRequest,
    reply: (status: number, body: string) => void,
  ) => void;
}) {
  const handler = useRef(onRequest);
  handler.current = onRequest;
  const bridged = onRequest !== undefined;
  const frame = useRef<HTMLIFrameElement>(null);
  const [srcDoc, setSrcDoc] = useState<string | null>(null);
  const [height, setHeight] = useState(FIRST_HEIGHT);
  const sheet = useRef("");

  useLayoutEffect(() => {
    if (frame.current === null) {
      return;
    }
    sheet.current = lensBaseSheet(themeAt(frame.current));
    setSrcDoc(lensSrcDoc(html, sheet.current, LENS_KIT_SHEET, bridged ? LENS_BRIDGE : undefined));
  }, [html, bridged]);

  useEffect(() => {
    const restyle = () => {
      const el = frame.current;
      if (el === null) {
        return;
      }
      const next = lensBaseSheet(themeAt(el));
      if (next !== sheet.current) {
        sheet.current = next;
        el.contentWindow?.postMessage({ kind: LENS_THEME, sheet: next }, "*");
      }
    };
    // The scheme is `<html>`'s class, a colour theme its inline style, the Reading settings its data attributes.
    const watch = new MutationObserver(restyle);
    watch.observe(document.documentElement, { attributes: true });
    const heard = (event: MessageEvent) => {
      const target = frame.current?.contentWindow;
      if (target === undefined || target === null || event.source !== target) {
        return;
      }
      const reported = lensHeightOf(event.data);
      if (reported !== null) {
        setHeight(reported);
      }
      const request = lensRequestOf(event.data);
      if (request !== null) {
        handler.current?.(request, (status, body) =>
          target.postMessage({ body, call: request.call, kind: LENS_RESPONSE, status }, "*"),
        );
      }
    };
    window.addEventListener("message", heard);
    return () => {
      watch.disconnect();
      window.removeEventListener("message", heard);
    };
  }, []);

  return (
    <iframe
      className={cn("block max-h-[min(40rem,70svh)] w-full bg-transparent", className)}
      ref={frame}
      referrerPolicy="no-referrer"
      sandbox="allow-scripts"
      srcDoc={srcDoc ?? undefined}
      style={{ height }}
      title={title}
    />
  );
}

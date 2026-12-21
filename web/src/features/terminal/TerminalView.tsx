/**
 * A terminal tab's body: xterm.js on the shell's WebSocket (`crates/overlord/src/terminal`). Keys go to the shell as
 * bytes, its output is drawn, the window follows the tab's size. A dropped socket attaches again (the shell outlives it
 * two minutes and replays its screen); the shell's end, or another tab taking it, is said in a line under the screen.
 * Copy and paste are the browser's: select to copy, paste with the platform's keys.
 */

import { terminalSocketPath } from "@overlord/api/terminal/terminal";
import {
  RETRY_LIMIT,
  resizeFrame,
  retryDelay,
  socketUrl,
  verdictOf,
} from "@overlord/core/terminal/socket";
import { TYPE_SCALE } from "@overlord/core/tokens/typography";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { webPlatform } from "@/platform";

/** What the line under the screen says; `live` says nothing. */
type Link = "connecting" | "live" | "retrying" | "ended" | "taken" | "lost";

const WORDS: Record<Exclude<Link, "live">, string> = {
  connecting: "Connecting…",
  ended: "The shell ended. Close this tab, or open a new terminal.",
  lost: "The shell cannot be reached: it ended while this tab was away.",
  retrying: "Reconnecting…",
  taken: "This terminal is open in another tab.",
};

/**
 * The page's own colours, as xterm takes them: each token resolved by the browser to `rgb(r, g, b)`, which xterm parses
 * (the tokens' space-separated `rgb(r g b)` it does not).
 */
function themeOf(el: HTMLElement) {
  const probe = document.createElement("span");
  el.append(probe);
  const color = (token: string) => {
    probe.style.color = `var(${token})`;
    return getComputedStyle(probe).color;
  };
  const theme = {
    background: color("--card"),
    cursor: color("--primary"),
    cursorAccent: color("--card"),
    foreground: color("--foreground"),
    selectionBackground: color("--selection"),
  };
  probe.remove();
  return theme;
}

/** The terminal `id`; "Use it here" remounts the screen, which attaches again and takes it from the other tab. */
export function TerminalView({ id }: { readonly id: string }) {
  const [attempt, setAttempt] = useState(0);
  return <TerminalScreen id={id} key={attempt} onTakeBack={() => setAttempt((n) => n + 1)} />;
}

function TerminalScreen({
  id,
  onTakeBack,
}: {
  readonly id: string;
  readonly onTakeBack: () => void;
}) {
  const screen = useRef<HTMLDivElement | null>(null);
  const [link, setLink] = useState<Link>("connecting");

  useEffect(() => {
    const el = screen.current;
    if (el === null) {
      return;
    }
    const css = getComputedStyle(el);
    const term = new Terminal({
      cursorBlink: true,
      fontFamily: css.getPropertyValue("--font-mono").trim() || "monospace",
      fontSize: Math.round(13 * TYPE_SCALE),
      // The shell's own colours stay readable on the light theme's card: xterm lightens or darkens a colour too close.
      minimumContrastRatio: 4.5,
      scrollback: 5000,
      theme: themeOf(el),
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(el);
    const encoder = new TextEncoder();
    let socket: WebSocket | null = null;
    let tries = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let disposed = false;

    const fitNow = () => {
      // A hidden tab measures zero: its window stays as it was until it shows again.
      if (el.clientWidth > 0 && el.clientHeight > 0) {
        fit.fit();
      }
    };
    const send = (data: string | Uint8Array<ArrayBuffer>) => {
      if (socket?.readyState === WebSocket.OPEN) {
        socket.send(data);
      }
    };
    const connect = () => {
      const ws = new WebSocket(
        socketUrl(webPlatform.baseUrl, window.location.href, terminalSocketPath(id)),
      );
      ws.binaryType = "arraybuffer";
      socket = ws;
      ws.onopen = () => {
        setLink("live");
        // The screen comes back with the scrollback: start from a clean one.
        term.reset();
        fitNow();
        ws.send(resizeFrame(term.cols, term.rows));
      };
      ws.onmessage = (event: MessageEvent<ArrayBuffer | string>) => {
        // Output proves the shell is reachable: a socket that opens and closes at once keeps backing off.
        tries = 0;
        term.write(typeof event.data === "string" ? event.data : new Uint8Array(event.data));
      };
      ws.onclose = (event) => {
        if (disposed || socket !== ws) {
          return;
        }
        const verdict = verdictOf(event.code);
        if (verdict === "ended" || verdict === "taken") {
          setLink(verdict);
        } else if (tries >= RETRY_LIMIT) {
          setLink("lost");
        } else {
          setLink("retrying");
          timer = setTimeout(connect, retryDelay(tries));
          tries += 1;
        }
      };
    };

    const typed = term.onData((data) => send(encoder.encode(data)));
    const binary = term.onBinary((data) =>
      send(Uint8Array.from(data, (c) => c.charCodeAt(0) & 0xff)),
    );
    const resized = term.onResize(({ cols, rows }) => send(resizeFrame(cols, rows)));
    const observer = new ResizeObserver(fitNow);
    observer.observe(el);
    // A theme switched while the tab is open (light, dark, a colour theme) recolours the screen in place.
    const themed = new MutationObserver(() => {
      term.options.theme = themeOf(el);
    });
    themed.observe(document.documentElement, { attributeFilter: ["class", "style", "data-theme"] });
    connect();

    return () => {
      disposed = true;
      clearTimeout(timer);
      observer.disconnect();
      themed.disconnect();
      typed.dispose();
      binary.dispose();
      resized.dispose();
      // Unmounting is the tab closing or the page leaving: the shell stays until its tab's close or its grace ends.
      socket?.close();
      term.dispose();
    };
  }, [id]);

  return (
    <div className="flex min-h-0 flex-1 flex-col bg-card">
      {/* FitAddon counts rows from the border-box height of the element xterm opens into: the padding goes around it,
          never on it, or the last row falls under what follows the dock. */}
      <div className="flex min-h-0 flex-1 flex-col p-2">
        <div className="min-h-0 flex-1" data-terminal={id} ref={screen} />
      </div>
      {link === "live" ? null : (
        <div
          className="flex shrink-0 items-center gap-3 border-t border-border px-4 py-2 text-sm text-muted-foreground"
          role="status"
        >
          <span className="min-w-0 flex-1">{WORDS[link]}</span>
          {link === "taken" ? (
            <Button onClick={onTakeBack} size="dense" variant="outline">
              Use it here
            </Button>
          ) : null}
        </div>
      )}
    </div>
  );
}

import type {
  PluginBridgeToFrame,
  PluginOperation,
  PluginSurface,
  PluginThemeTokens,
  PluginTopic,
} from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { callPluginOperation } from "@overlord/api/plugins/call";
import { pluginFrameQuery, pluginsQuery } from "@overlord/api/plugins/query";
import { onStreamHeard } from "@overlord/api/shell/topicBus";
import type { ScreenBadge } from "@overlord/core/dock/state";
import {
  badgeOf,
  CONTRACT,
  type FrameFailure,
  failureDetails,
  frameToken,
  type HostMessage,
  initFrame,
  type Read,
  readFrameMessage,
  resultFrame,
  rowCitation,
  subtitleOf,
  themeTokensOf,
} from "@overlord/core/plugins/bridge";
import { pluginSettingsAnchor } from "@overlord/core/plugins/githubProblem";
import type { ScreenEntry } from "@overlord/core/plugins/registry";
import { type Follow, followSession } from "@overlord/core/plugins/sessionRelay";
import { relayedTopics } from "@overlord/core/plugins/topics";
import { INTEGRATIONS } from "@overlord/core/settings/rows";
import { sectionId } from "@overlord/core/settings/sections";
import {
  actionDenied,
  callDenied,
  subscribeDenied,
  transcriptDenied,
} from "@overlord/plugin-sdk/grants";
import { useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useCallback, useEffect, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { type FrameKey, SandboxFrame } from "@/components/atoms/SandboxFrame";
import { Skeleton } from "@/components/atoms/Skeleton";
import { useDock } from "@/features/dock/DockProvider";
import { type CiteInMain, useCiteInMain } from "@/lib/cite/useCiteInMain";
import { ConsentDialog } from "./ConsentDialog";

/** The frame's sandbox (README section 3): scripts and forms, and nothing that opens a window or downloads. */
const SANDBOX = "allow-scripts allow-forms";

const readBridge = (event: MessageEvent, win: Window | null, page: string): Read | null => {
  const read = readFrameMessage(event, win, frameToken(page));
  return read.kind === "ignored" ? null : read;
};
const isReady = (read: Read) => read.kind === "message" && read.message.kind === "ready";
const keyOf = (read: Read): FrameKey | null =>
  read.kind === "message" && read.message.kind === "key" ? read.message.key : null;

function themeNow(): PluginThemeTokens {
  const root = document.documentElement;
  const style = getComputedStyle(root);
  return themeTokensOf(
    root.classList.contains("dark") ? "dark" : "light",
    (property) => style.getPropertyValue(property),
    {
      mono: style.getPropertyValue("--font-mono").trim(),
      sans: style.getPropertyValue("--font-sans").trim(),
    },
    Number.parseFloat(style.getPropertyValue("--ui-text-scale")) || 1,
  );
}

function post(win: Window | null, message: PluginBridgeToFrame): void {
  win?.postMessage(message, "*");
}

const ok = (id: number): PluginBridgeToFrame => resultFrame(id, { ok: true, value: null });

type ActionOf = Extract<HostMessage, { kind: "action" }>["action"];
type Target = {
  readonly screen: ScreenEntry;
  readonly project: string;
  /** The workspace's main session, which a `transcript.read` of the main session covers. */
  readonly main: string | null;
  readonly win: Window | null;
};
type Host = Target & {
  readonly setBadge: (badge: ScreenBadge | null) => void;
  readonly setSubtitle: (subtitle: string | null) => void;
  readonly openArtifact: (id: string) => void;
  /** Opens Settings → Plugins at this plugin's own settings. */
  readonly openSettings: () => void;
  /** The main session's cite; null while the workspace has none. */
  readonly citeInMain: CiteInMain | null;
};

/** The answer to a frame's action: the typed refusal its grants call for, else its effect and the acknowledgement. */
function answerAction(host: Host, id: number, action: ActionOf): void {
  const denied = actionDenied(host.screen.permissions, action);
  if (denied !== null) {
    post(host.win, resultFrame(id, { error: denied, ok: false }));
    return;
  }
  if (action.a === "setBadge") {
    host.setBadge(badgeOf(action.count ?? null, action.label));
  } else if (action.a === "setSubtitle") {
    host.setSubtitle(subtitleOf(action.text ?? null));
  } else if (action.a === "openArtifact") {
    host.openArtifact(action.id);
  } else if (action.a === "openSettings") {
    host.openSettings();
  } else if (action.a === "cite") {
    if (host.citeInMain === null) {
      post(
        host.win,
        resultFrame(id, {
          error: { code: "unavailable", message: "There is no chat to cite in yet." },
          ok: false,
        }),
      );
      return;
    }
    const { citation, key } = rowCitation(host.screen.pluginId, host.screen.screenId, action);
    host.citeInMain.cite(citation, key);
  } else {
    window.open(action.url, "_blank", "noopener,noreferrer");
  }
  post(host.win, ok(id));
}

/** The answer to a frame's call: refused here when its grants do not allow it, else run against overlordd. */
async function answerCall(
  host: Target,
  id: number,
  op: PluginOperation,
  params: unknown,
): Promise<void> {
  const denied = callDenied(host.screen.permissions, op, params, host.main);
  const outcome =
    denied === null
      ? await callPluginOperation({
          op,
          params,
          plugin: host.screen.pluginId,
          project: host.project,
        })
      : { error: denied, ok: false as const };
  post(host.win, resultFrame(id, outcome));
}

type FollowOf = Extract<HostMessage, { kind: "follow" }>;

/**
 * The answer to a frame's `follow`: refused when no `transcript.read` covers the session, else the session's stream is
 * joined (replacing an earlier follow of it) and each event goes to the frame as a `session-event`.
 */
function answerFollow(host: Target, follows: Map<string, Follow>, message: FollowOf): void {
  const denied = transcriptDenied(host.screen.permissions, message.session, host.main);
  if (denied !== null) {
    post(host.win, resultFrame(message.id, { error: denied, ok: false }));
    return;
  }
  follows.get(message.session)?.close();
  follows.set(
    message.session,
    followSession({
      after: message.after,
      post: (event) =>
        post(host.win, { event, kind: "session-event", session: message.session, v: 1 }),
      project: host.project,
      session: message.session,
    }),
  );
  post(host.win, ok(message.id));
}

/**
 * One resident or launcher screen of a plugin: its frame from overlordd, and the bridge host that answers the frame.
 * A frame that does not say it is ready in `READY_MS`, or sends a malformed message, or cannot be opened, shows the
 * failed state with Reload and Details; a reload asks for a new frame.
 */
export function PluginFrame({
  screen,
  surface = "tab",
}: {
  readonly screen: ScreenEntry;
  /** Where the frame is drawn: its dock tab, or a dashboard card (`init` tells the page, so one entry draws both). */
  readonly surface?: PluginSurface;
}) {
  const [attempt, setAttempt] = useState(0);
  return (
    <Screen
      attempt={attempt}
      key={attempt}
      onReload={() => setAttempt((n) => n + 1)}
      screen={screen}
      surface={surface}
    />
  );
}

function Screen({
  attempt,
  onReload,
  screen,
  surface,
}: {
  readonly attempt: number;
  readonly onReload: () => void;
  readonly screen: ScreenEntry;
  readonly surface: PluginSurface;
}) {
  const dock = useDock();
  const citeInMain = useCiteInMain();
  const navigate = useNavigate();
  const plugins = useQuery(pluginsQuery(dock.project));
  const granted = screen.grant === "granted";
  const minted = useQuery({
    ...pluginFrameQuery(screen.pluginId, screen.screenId, dock.project, attempt),
    enabled: granted,
  });
  const [reviewing, setReviewing] = useState(false);
  const frame = useRef<HTMLIFrameElement | null>(null);
  const pages = useRef(new Map<string, HTMLIFrameElement>());
  const [shown, setShown] = useState<string | null>(null);
  // Per page (`src`): during a reload the loading page and the shown one both speak, and neither's state is the other's.
  const subscribed = useRef(new Map<string, ReadonlySet<PluginTopic>>());
  const [failure, setFailure] = useState<FrameFailure | null>(null);
  const [details, setDetails] = useState(false);
  const [ready, setReady] = useState(false);
  const failed: FrameFailure | null =
    failure ?? (minted.isError ? { kind: "mint", message: messageOf(minted.error) } : null);
  const src = granted && failed === null ? (minted.data?.src ?? null) : null;
  const framesMounted = src !== null;
  const overlordVersion = plugins.data?.overlord_version ?? "";
  const follows = useRef(new Map<string, Map<string, Follow>>());
  const leavePage = useCallback((page: string): void => {
    const own = follows.current.get(page);
    if (own !== undefined) {
      for (const follow of own.values()) {
        follow.close();
      }
      follows.current.delete(page);
    }
    subscribed.current.delete(page);
  }, []);

  // A page neither shown nor loading is gone: what it followed is no one's now.
  useEffect(() => {
    for (const page of follows.current.keys()) {
      if (page !== shown && page !== src) {
        leavePage(page);
      }
    }
    for (const page of subscribed.current.keys()) {
      if (page !== shown && page !== src) {
        subscribed.current.delete(page);
      }
    }
  }, [leavePage, shown, src]);

  // Failure removes all frames without unmounting Screen. Changing only src keeps the shown page alive.
  useEffect(() => {
    if (!framesMounted) {
      return;
    }
    return () => {
      for (const page of follows.current.keys()) {
        leavePage(page);
      }
      subscribed.current.clear();
    };
  }, [framesMounted, leavePage]);

  // The shown page follows what `<html>` draws: its class (the scheme), its inline style (a colour theme), its data
  // attributes (the Reading settings). next-themes switches the class in its provider's effect, which React runs after
  // this component's, and the colour theme redraws in its own observer after that: a React dependency on the scheme
  // would read the colours of the theme being left. So the frame is posted each time `<html>` changes what it draws.
  useEffect(() => {
    if (!framesMounted || !ready || shown === null) {
      return;
    }
    const win = pages.current.get(shown)?.contentWindow ?? null;
    let sent = "";
    const send = () => {
      const theme = themeNow();
      const drawn = JSON.stringify(theme);
      if (drawn !== sent) {
        sent = drawn;
        post(win, { kind: "theme", theme, v: 1 });
      }
    };
    send();
    const watch = new MutationObserver(send);
    watch.observe(document.documentElement, { attributes: true });
    return () => watch.disconnect();
  }, [framesMounted, ready, shown]);

  // The stream's topics, filtered to what the frame subscribed to (which its grants opened), reach the frame shown.
  useEffect(() => {
    if (!framesMounted || shown === null) {
      return;
    }
    return onStreamHeard((heard) => {
      const own = subscribed.current.get(shown);
      if (heard.kind === "artifact" || own === undefined) {
        return;
      }
      const topics =
        heard.kind === "resync" ? [...own] : relayedTopics(heard.topics, screen.pluginId, own);
      if (topics.length > 0) {
        post(pages.current.get(shown)?.contentWindow ?? null, { kind: "changed", topics, v: 1 });
      }
    });
  }, [framesMounted, screen.pluginId, shown]);

  const onMessage = (read: Read, from: string, win: Window | null): void => {
    if (read.kind === "malformed") {
      setFailure({ kind: "malformed", problem: read.problem });
    } else if (read.kind === "message") {
      const host = { main: dock.main, project: dock.project, screen, win };
      const message = read.message;
      if (message.kind === "action") {
        answerAction(
          {
            ...host,
            setBadge: (badge) => dock.screens.setBadge(screen.key, badge),
            setSubtitle: (subtitle) => dock.screens.setSubtitle(screen.key, subtitle),
            openArtifact: dock.openArtifact,
            // Settings → Integrations, scrolled to the plugin's own settings (PluginsPane reads the hash).
            openSettings: () =>
              void navigate({
                hash: pluginSettingsAnchor(screen.pluginId),
                search: { project: dock.project, section: sectionId(INTEGRATIONS) },
                to: "/settings",
              }),
            citeInMain,
          },
          message.id,
          message.action,
        );
      } else if (message.kind === "subscribe") {
        const denied = subscribeDenied(screen.permissions, message.topics);
        if (denied === null) {
          subscribed.current.set(from, new Set(message.topics));
        }
        post(
          win,
          resultFrame(
            message.id,
            denied === null ? { ok: true, value: null } : { error: denied, ok: false },
          ),
        );
      } else if (message.kind === "call") {
        void answerCall(host, message.id, message.op, message.params);
      } else if (message.kind === "follow") {
        let own = follows.current.get(from);
        if (own === undefined) {
          own = new Map();
          follows.current.set(from, own);
        }
        answerFollow(host, own, message);
      }
    }
  };

  if (!granted) {
    const plugin = plugins.data?.plugins.find((candidate) => candidate.id === screen.pluginId);
    return (
      <NeedsReview onReview={() => setReviewing(true)} title={screen.title}>
        {plugin === undefined ? null : (
          <ConsentDialog onOpenChange={setReviewing} open={reviewing} plugin={plugin} />
        )}
      </NeedsReview>
    );
  }
  if (failed !== null) {
    return (
      <FailedScreen
        details={details}
        failure={failed}
        onDetails={() => setDetails((on) => !on)}
        onReload={onReload}
        title={screen.title}
      />
    );
  }
  if (src === null) {
    return <Skeleton className="m-4 flex-1" />;
  }
  const onReady = (from: string, win: Window | null): void => {
    setReady(true);
    // A page that says ready again is a new document: what the old one followed is no one's now.
    leavePage(from);
    post(
      win,
      initFrame({
        grants: screen.permissions,
        host: { contract: CONTRACT, overlord_version: overlordVersion },
        plugin: {
          id: screen.pluginId,
          screen: screen.screenId,
          version: screen.version,
          workspace: { name: dock.workspace },
        },
        surface,
        theme: themeNow(),
      }),
    );
  };
  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      <SandboxFrame<Read>
        frame={frame}
        isReady={isReady}
        keyOf={keyOf}
        loading={null}
        onFailed={() => setFailure({ kind: "not-ready" })}
        onMessage={onMessage}
        onReady={onReady}
        onShown={setShown}
        pages={pages}
        read={readBridge}
        sandbox={SANDBOX}
        shown={shown}
        src={src}
        title={screen.title}
      />
      {ready ? null : (
        <Skeleton
          aria-label={`Opening ${screen.title}`}
          className="absolute inset-4"
          role="status"
        />
      )}
    </div>
  );
}

function NeedsReview({
  children,
  onReview,
  title,
}: {
  readonly children: React.ReactNode;
  readonly onReview: () => void;
  readonly title: string;
}) {
  return (
    <div className="grid flex-1 place-items-center p-6 text-center">
      <div className="flex flex-col items-center gap-3">
        <p className="font-medium text-foreground text-sm">Needs your review</p>
        <p className="max-w-xs text-muted-foreground text-sm">
          {title} runs only once you have reviewed what it asks for.
        </p>
        <Button onClick={onReview} size="dense" variant="outline">
          Review
        </Button>
        {children}
      </div>
    </div>
  );
}

function FailedScreen({
  details,
  failure,
  onDetails,
  onReload,
  title,
}: {
  readonly details: boolean;
  readonly failure: FrameFailure;
  readonly onDetails: () => void;
  readonly onReload: () => void;
  readonly title: string;
}) {
  return (
    <div className="grid flex-1 place-items-center p-6 text-center">
      <div className="flex flex-col items-center gap-3">
        <p className="font-medium text-foreground text-sm">{title} didn't start</p>
        <div className="flex gap-2">
          <Button onClick={onReload} size="dense" variant="outline">
            Reload
          </Button>
          <Button aria-expanded={details} onClick={onDetails} size="dense" variant="ghost">
            Details
          </Button>
        </div>
        {details ? (
          <p className="max-w-xs text-left text-muted-foreground text-sm">
            {failureDetails(failure)}
          </p>
        ) : null}
      </div>
    </div>
  );
}

import type { Meta, StoryObj } from "@storybook/react-vite";
import { useRef, useState } from "react";
import { SandboxFrame } from "@/components/atoms/SandboxFrame";

type Message = { readonly type: string };

const PAGE = `data:text/html,${encodeURIComponent(
  `<body style="font:14px system-ui;margin:16px"><p>A page in an opaque-origin frame. It tells its host it is ready.</p><script>parent.postMessage({type:"ready"},"*")</script></body>`,
)}`;

function Demo() {
  const frame = useRef<HTMLIFrameElement | null>(null);
  const pages = useRef(new Map<string, HTMLIFrameElement>());
  const [shown, setShown] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  return (
    <div className="flex h-40 w-96 flex-col rounded-lg border">
      <SandboxFrame<Message>
        frame={frame}
        isReady={(m) => m.type === "ready"}
        keyOf={() => null}
        loading={<p className="p-4 text-sm text-muted-foreground">Loading…</p>}
        onFailed={() => setFailed(true)}
        onMessage={() => undefined}
        onShown={setShown}
        pages={pages}
        read={(event, win) =>
          event.source === win && typeof event.data === "object" ? (event.data as Message) : null
        }
        sandbox="allow-scripts"
        shown={shown}
        src={PAGE}
        title="Sandboxed page"
      />
      {failed ? (
        <p className="p-2 text-xs text-destructive">The page never said it was ready.</p>
      ) : null}
    </div>
  );
}

const meta = {
  title: "Atoms/SandboxFrame",
  component: SandboxFrame,
  render: () => <Demo />,
} satisfies Meta;

export default meta;
type Story = StoryObj;

/** The frame artifacts and plugin screens share: an opaque origin, the page shown once loaded, ready reported by message. */
export const Default: Story = {};

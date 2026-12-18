import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { ArtifactFrameView } from "./ArtifactFrameView";

const PAGE = `data:text/html,${encodeURIComponent(
  '<body style="font:14px system-ui;margin:1.5rem"><h1 style="font-size:1.25rem">Billing options</h1><p>Three plans, compared.</p>' +
    '<script>parent.postMessage({ type: "overlord:ready", artifact_load_token: "story" }, "*")</script><!--',
)}?artifact_load_token=story`;

const meta = {
  args: {
    citing: false,
    frame: { current: null },
    onFailed: fn(),
    onLoad: fn(),
    onMessage: fn(),
    readOnly: false,
    reveal: null,
    scheme: "light",
    src: PAGE,
    title: "Artifact: Billing options",
  },
  component: ArtifactFrameView,
  decorators: [
    (Story) => (
      <div className="relative flex h-96 w-[min(40rem,90vw)] flex-col border">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Artifacts/ArtifactFrameView",
} satisfies Meta<typeof ArtifactFrameView>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A published page in its sandboxed frame. */
export const Page: Story = {};

/** The review over: the page scrolls and selects, its forms take no input. */
export const ReadOnly: Story = { args: { readOnly: true } };

/** In the dark scheme. */
export const PageDark: Story = { args: { scheme: "dark" }, globals: { theme: "dark" } };

import { CLOSE_TAKEN } from "@overlord/core/terminal/socket";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { withDock, withDockTab } from "../../../.storybook/dock";
import { TerminalView } from "./TerminalView";

/** What the shell's socket does in a story: answer with a prompt and a command's output, or close as `code`. */
type Script = { readonly close: number | null };

const PROMPT = "\u001b[32mlead@overlord\u001b[0m:\u001b[34m~/w/overlord\u001b[0m$ ";
const OUTPUT = `${PROMPT}git status --short\r\n M web/src/features/shell/Shell.tsx\r\n?? web/src/features/shell/TabBar.tsx\r\n${PROMPT}`;

/** A socket that plays the shell: it opens, then writes the screen, or closes with the script's code. */
function scripted(script: Script) {
  return class {
    static readonly OPEN = 1;
    readyState = 1;
    binaryType = "arraybuffer";
    onopen: (() => void) | null = null;
    onmessage: ((event: { data: string }) => void) | null = null;
    onclose: ((event: { code: number }) => void) | null = null;
    constructor() {
      setTimeout(() => {
        if (script.close !== null) {
          this.onclose?.({ code: script.close });
          return;
        }
        this.onopen?.();
        this.onmessage?.({ data: OUTPUT });
      });
    }
    send() {}
    close() {}
  };
}

const meta = {
  args: { id: "term-1" },
  component: TerminalView,
  decorators: [
    (Story, { parameters }) => {
      window.WebSocket = scripted(parameters.script as Script) as unknown as typeof WebSocket;
      return <Story />;
    },
    withDockTab,
    withDock,
  ],
  parameters: { layout: "fullscreen", script: { close: null } satisfies Script },
  title: "Organisms/Terminal/TerminalView",
} satisfies Meta<typeof TerminalView>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A live shell: its screen in the page's own colours. */
export const Live: Story = {};

/** The same in the dark. */
export const LiveDark: Story = { globals: { theme: "dark" } };

/** Another tab took the shell: say so, and take it back. */
export const Taken: Story = { parameters: { script: { close: CLOSE_TAKEN } } };

import type { Meta, StoryObj } from "@storybook/react-vite";
import { ToolCall } from "./ToolCall";

const PIXEL =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

/** One tool call, folded to its line; open it to see its arguments and result. */
const meta = {
  args: {
    error: false,
    images: [],
    line: "bash: bun test ./test",
    result: " 2470 pass\n 0 fail\nRan 2470 tests across 210 files.",
    run: undefined,
    sent: null,
  },
  component: ToolCall,
  decorators: [
    (Story) => (
      <div className="reading w-[min(40rem,90vw)]">
        <Story />
      </div>
    ),
  ],
  title: "Features/Chat/ToolCall",
} satisfies Meta<typeof ToolCall>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Done: Story = {};

export const Running: Story = {
  args: {
    result: null,
    run: {
      args: { command: "bun test ./test" },
      background: false,
      done: false,
      images: [],
      isError: false,
      name: "bash",
      result: null,
    },
  },
};

/** A `bash` call that backgrounded its job: done, its job still running until its last update says it stopped. */
export const Backgrounded: Story = {
  args: {
    line: "bash: git show e9a2eef3 --stat",
    result:
      "[backgrounded as git-show (incoming message), deadline 300s total; result arrives as follow-up]",
    run: {
      args: { command: "git show e9a2eef3 --stat" },
      background: true,
      done: true,
      images: [],
      isError: false,
      name: "bash",
      result: null,
    },
  },
};

export const Failed: Story = {
  args: {
    error: true,
    line: "edit: src/api/transcript.ts",
    result: "Edit rejected: hash #0000 is not from this session.",
  },
};

/** A `read` of a screenshot: the picture under the result. */
export const WithImage: Story = {
  args: {
    images: [{ data: PIXEL, mimeType: "image/png" }],
    line: "read: web/test-results/shot.png",
    result: "",
  },
};

export const NoResultYet: Story = { args: { result: null } };

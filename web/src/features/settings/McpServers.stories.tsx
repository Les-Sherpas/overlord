import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { MCP_SERVERS, mcpServer } from "./fixtures";
import { McpServers } from "./McpServers";

const meta = {
  title: "Organisms/Settings/McpServers",
  component: McpServers,
  decorators: [(Story) => <div className="w-[min(52rem,95vw)]">{Story()}</div>],
  parameters: { api: { "GET /api/mcp-servers": { servers: MCP_SERVERS } } },
} satisfies Meta<typeof McpServers>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The servers of the agents' mcp.json: each with its state, its tools and its switch. */
export const Listed: Story = {};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

/** No server yet. */
export const Empty: Story = { parameters: { api: { "GET /api/mcp-servers": { servers: [] } } } };

/** A server that failed to mount, and one that waits for a login. */
export const Trouble: Story = {
  parameters: {
    api: {
      "GET /api/mcp-servers": {
        servers: [
          mcpServer({
            error: "connection refused",
            name: "linear",
            state: "error",
            url: "https://mcp.linear.app/sse",
          }),
          mcpServer({
            loginable: true,
            name: "notion",
            state: "needs-login",
            url: "https://mcp.notion.com/mcp",
          }),
        ],
      },
    },
  },
};

/** The Add form, a server started by a command. */
export const AddForm: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: "Add server" }));
    await expect(await within(document.body).findByRole("dialog")).toBeTruthy();
  },
};

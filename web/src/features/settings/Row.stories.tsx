import { client } from "@overlord/api/client/client.gen";
import type { SettingRow } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { expect, waitFor, within } from "storybook/test";
import { settingRow } from "../../../.storybook/settings";
import { Row } from "./Row";

const PROJECT = "/perso/workspace";

/** A listed scout's row, as `overlord config get` gives it: its switch, and the verb that takes it off the list. */
function scout(source: string, name: string, on: boolean): SettingRow {
  return {
    applies: "live",
    changed: false,
    channel: source,
    control: { k: "switch" },
    id: `scout.source.${source}`,
    label: `Scout for ${name}`,
    note: "On: scans this source on its schedule. Off: stops its scans and drops the schedule; what it already read is kept.",
    remove: ["scout", "remove", "--project", PROJECT, "--source", source],
    part: "Scouts",
    section: "Integrations",
    source: "scout_scans table",
    toggle: { enabled: on, off: ["scout", "disable"], on: ["scout", "enable"] },
    value: on ? "on" : "off",
    visible: true,
  };
}

/** The Add row: the sources not listed, with "Choose a source…" at rest. */
const ADD: SettingRow = {
  applies: "live",
  changed: false,
  control: {
    k: "submenu",
    options: [
      { label: "Choose a source…", value: "" },
      { label: "WhatsApp", value: "whatsapp" },
      { label: "iMessage", value: "imessage" },
    ],
  },
  id: "scout.add",
  label: "Add a scout",
  note: "Lists the source with its switch off; turn it on to scan it.",
  part: "Scouts",
  section: "Integrations",
  set: ["scout", "add", "--project", PROJECT, "--source", "{value}"],
  source: "settings scout.sources",
  value: "",
  visible: true,
};

const meta = {
  title: "Organisms/Settings/Row",
  component: Row,
  args: { project: PROJECT, row: scout("slack", "Slack", true) },
  parameters: { layout: "padded" },
  decorators: [
    (Story) => (
      <QueryClientProvider client={new QueryClient()}>
        <ul className="w-[min(56rem,90vw)] divide-y">
          <Story />
        </ul>
      </QueryClientProvider>
    ),
  ],
} satisfies Meta<typeof Row>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A listed scout that runs: its Remove asks to turn it off first. */
export const RunningScout: Story = {
  play: async ({ canvasElement, canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Remove Scout for Slack" }));
    const dialog = within(canvasElement.ownerDocument.body).getByRole("alertdialog");
    await expect(dialog).toHaveTextContent("It is on: Remove turns it off first");
    await expect(within(dialog).getByRole("button", { name: "Turn off and remove" })).toBeDefined();
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  },
};

/** A listed scout that is off: its Remove only takes it off the list. */
export const StoppedScout: Story = {
  args: { row: scout("gmail-work", "Gmail (work)", false) },
  play: async ({ canvasElement, canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Remove Scout for Gmail (work)" }));
    const dialog = within(canvasElement.ownerDocument.body).getByRole("alertdialog");
    await expect(dialog).toHaveTextContent("It comes off the list.");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  },
};

/** The Add row, offering the sources not listed. */
export const AddScout: Story = {
  args: { row: ADD },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("combobox", { name: "Add a scout" })).toHaveTextContent(
      "Choose a source…",
    );
  },
};

/** Every source's scout, each with its logo at the row's left; the two Gmail mailboxes told apart by W and P. */
export const EveryScoutsIcon: Story = {
  render: (args) => (
    <>
      <Row {...args} row={scout("slack", "Slack", true)} />
      <Row {...args} row={scout("gmail-work", "Gmail (work)", true)} />
      <Row {...args} row={scout("gmail-perso", "Gmail (personal)", false)} />
      <Row {...args} row={scout("whatsapp", "WhatsApp", false)} />
      <Row {...args} row={scout("imessage", "iMessage", false)} />
    </>
  ),
  play: async ({ canvas }) => {
    await expect(
      canvas.getByRole("button", { name: "Change Gmail (work) icon" }),
    ).toHaveTextContent("W");
    await expect(
      canvas.getByRole("button", { name: "Change Gmail (personal) icon" }),
    ).toHaveTextContent("P");
    await expect(canvas.queryByRole("button", { name: /^Reset .* icon/u })).toBeNull();
  },
};

/** A picture standing in for one the user uploaded. */
const CUSTOM =
  "data:image/svg+xml," +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="#446080"/>' +
      '<circle cx="32" cy="26" r="12" fill="#e3eaf3"/><rect x="14" y="42" width="36" height="14" rx="7" fill="#e3eaf3"/></svg>',
  );

/** The user's own picture for Slack, uploaded: it fills the circle, and Reset brings the logo back. */
export const CustomIcon: Story = {
  parameters: {
    api: { "GET /api/sources/icons": { icons: [{ source: "slack", url: CUSTOM }] } },
  },
  play: async ({ canvas }) => {
    await expect(
      await canvas.findByRole("button", { name: "Reset Slack icon to its logo" }),
    ).toBeDefined();
  },
};

/**
 * An SVG carrying a script, picked for Slack: the browser redraws it, and what goes to overlordd is a PNG, never the
 * SVG's text.
 */
export const UploadsAnSvgAsAPng: Story = {
  parameters: {
    api: {
      "GET /api/sources/icons": { icons: [] },
      "PUT /api/sources/slack/icon": { source: "slack", url: CUSTOM },
    },
  },
  play: async ({ canvas, canvasElement, userEvent }) => {
    const sent: unknown[] = [];
    const answer = client.getConfig().fetch ?? fetch;
    client.setConfig({
      fetch: async (input, init) => {
        const request = new Request(input, init);
        if (request.method === "PUT") {
          sent.push(await request.clone().json());
        }
        return answer(request);
      },
    });
    const svg = new File(
      [
        '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><script>alert(1)</script>' +
          '<rect width="40" height="20" fill="#E01E5A"/></svg>',
      ],
      "logo.svg",
      { type: "image/svg+xml" },
    );
    const input = canvasElement.querySelector<HTMLInputElement>('input[type="file"]');
    if (input === null) {
      throw new Error("the row has its file input");
    }
    await expect(canvas.getByRole("button", { name: "Change Slack icon" })).toBeDefined();
    await userEvent.upload(input, svg);
    await waitFor(() => expect(sent).toHaveLength(1));
    const body = sent[0] as { data: string; mimeType: string };
    await expect(body.mimeType).toBe("image/png");
    // The PNG signature, and nothing of the SVG's text.
    await expect(atob(body.data).slice(1, 4)).toBe("PNG");
    await expect(atob(body.data)).not.toContain("script");
  },
};

const MODELS = {
  efforts: {
    "mimic/claude-opus-5-5": ["auto", "off", "medium", "high"],
    "mimic/claude-sonnet-5-5": ["auto", "off", "low", "high"],
    "mimic/claude-haiku-5-5": [],
  },
  models: ["mimic/claude-opus-5-5", "mimic/claude-sonnet-5-5", "mimic/claude-haiku-5-5"],
  no_tool_choice: [],
};

const ROLE_ACCESS = {
  servers: ["exa", "hindsight", "slack"],
  serversOff: [],
  sessions: [],
  skills: ["feature", "research", "lint-fix"],
  skillsOff: [],
  verbs: [],
  verbsError: null,
};

const SEALED: NonNullable<SettingRow["sealed"]> = {
  hint: "ghp_…4f2a",
  lastReadTs: 1795435200,
  refs: true,
  rotatedBy: null,
  rotatedTs: null,
  scope: "perso",
  scopeWide: [],
  setTs: 1795435200,
  stored: true,
  usedBy: [{ active: true, applies: "live", consumer: "scout", note: "", via: "env" }],
};

/** Every kind of control a row draws, one row each, as the settings list stacks them. */
export const EveryControl: Story = {
  parameters: {
    api: {
      "GET /api/models": MODELS,
      "GET /api/role-access": ROLE_ACCESS,
      "GET /api/settings/allowlists/whatsapp": {
        available: [{ id: "c2", label: "Family" }],
        error: null,
        selected: [{ id: "c1", label: "Work group" }],
      },
    },
  },
  render: (args) => (
    <>
      <Row
        {...args}
        row={settingRow({
          control: { k: "switch" },
          id: "merge.auto",
          label: "Auto-merge",
          note: "Merges a ready pull request once its checks pass.",
          value: "on",
        })}
      />
      <Row
        {...args}
        row={settingRow({
          control: { k: "text" },
          id: "vigie.url",
          label: "Vigie address",
          section: "Integrations",
          value: "http://127.0.0.1:7700",
        })}
      />
      <Row
        {...args}
        row={settingRow({
          control: { k: "number", min: 1 },
          id: "merge.parallel",
          label: "Merges at once",
          value: "2",
        })}
      />
      <Row
        {...args}
        row={settingRow({
          control: { k: "enum", values: ["squash", "merge", "rebase"] },
          id: "merge.method",
          label: "Merge method",
          value: "squash",
        })}
      />
      <Row
        {...args}
        row={settingRow({
          control: { k: "model" },
          id: "model.worker",
          label: "Worker model",
          section: "Models",
          value: "mimic/claude-sonnet-5-5",
        })}
      />
      <Row
        {...args}
        row={settingRow({
          control: { k: "text" },
          id: "vocab.ticket",
          label: "Ticket",
          section: "Vocabulary",
          value: "story|stories",
        })}
      />
      <Row
        {...args}
        row={settingRow({
          control: { k: "secret" },
          id: "secret.perso.GITHUB_TOKEN",
          label: "GITHUB_TOKEN",
          sealed: SEALED,
          section: "Security",
        })}
      />
      <Row
        {...args}
        row={settingRow({
          control: { k: "allowlist", source: "whatsapp" },
          id: "scout.whatsapp",
          label: "WhatsApp allowlist",
          note: "The chats its scout reads.",
          section: "Integrations",
          value: "1 chats",
        })}
      />
      <Row
        {...args}
        row={settingRow({
          control: { k: "access", kind: "mcp" },
          id: "sessions.mcp.worker",
          label: "MCP servers of the sessions",
          section: "Roles",
          value: "exa",
        })}
      />
      <Row
        {...args}
        row={settingRow({
          control: { k: "prompt" },
          default: "You are {{ W }}.",
          id: "prompt.worker",
          label: "Agent brief",
          prompt: {
            defaultChanged: false,
            kind: "template",
            overridden: false,
            placeholders: [{ name: "W", what: "the agent's name" }],
            required: [],
            setTs: null,
            words: [],
          },
          section: "Roles",
          value: "You are {{ W }}.",
        })}
      />
    </>
  ),
};

/** The same in the dark. */
export const EveryControlDark: Story = { ...EveryControl, globals: { theme: "dark" } };

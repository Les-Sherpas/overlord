import { client } from "@overlord/api/client/client.gen";
import type { SettingRow } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { expect, waitFor, within } from "storybook/test";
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
  title: "Features/Settings/Scout list",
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

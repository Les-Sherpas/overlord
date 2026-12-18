import type { SettingRow } from "@overlord/api/client/types.gen";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { settingRow } from "../../../../.storybook/settings";
import { AddSecretControl, SecretControl } from "./SecretControl";

const PROJECT = "/perso/workspace";

/** Noon UTC on 2026-11-23, in seconds. */
const NOV_23 = 1795435200;

type Sealed = NonNullable<SettingRow["sealed"]>;

function secretRow(over: Partial<Sealed>): SettingRow {
  return settingRow({
    control: { k: "secret" },
    id: "secret.perso.GITHUB_TOKEN",
    label: "GITHUB_TOKEN",
    sealed: {
      hint: null,
      lastReadTs: null,
      refs: true,
      rotatedBy: null,
      rotatedTs: null,
      scope: "perso",
      scopeWide: [],
      setTs: null,
      stored: false,
      usedBy: [{ active: true, applies: "live", consumer: "scout", note: "", via: "env" }],
      ...over,
    },
    section: "Security",
  });
}

const meta = {
  args: { project: PROJECT, row: secretRow({}) },
  component: SecretControl,
  decorators: [(Story) => <div className="w-96">{Story()}</div>],
  title: "Organisms/Settings/SecretControl",
} satisfies Meta<typeof SecretControl>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Not set: its masked field and Save. */
export const NotSet: Story = {};

/** Stored: Replace and Delete, never the value. */
export const Stored: Story = {
  args: { row: secretRow({ hint: "ghp_…4f2a", lastReadTs: NOV_23, setTs: NOV_23, stored: true }) },
};

/** The Key row's verb: add a secret by name. */
export const AddSecret: Story = {
  render: (args) => (
    <AddSecretControl
      project={args.project}
      row={settingRow({
        control: { k: "action", label: "Add a secret…" },
        id: "secret.key",
        key: { add: [], path: "/k", recipient: "age1…", state: "ok" },
        label: "Key",
        section: "Security",
      })}
    />
  ),
};

import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { roleOf, SETTINGS_API } from "../fixtures";
import { RoleModel } from "./RoleModel";

const meta = {
  title: "Organisms/Settings/RoleModel",
  component: RoleModel,
  args: {
    leadModel: roleOf("lead").model,
    project: "/test/workspace",
    role: roleOf("worker"),
  },
  decorators: [
    (Story) => <div className="@container w-[min(52rem,calc(100vw-2rem))]">{Story()}</div>,
  ],
  parameters: { api: SETTINGS_API },
} satisfies Meta<typeof RoleModel>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A role following the main session's model and effort. */
export const SameAsMain: Story = {};

/** A role with its own model and effort. */
export const OwnModel: Story = { args: { role: roleOf("orchestrator") } };

/** The Main session with a direct OMP provider and its per-model effort ladder. */
export const MainSession: Story = {
  args: {
    role: {
      ...roleOf("lead"),
      model: {
        effort: "high",
        model: "openai-codex/gpt-6.1-terra",
        startsOn: "openai-codex/gpt-6.1-terra:high",
        startsOnEffort: "high",
        startsOnModel: "openai-codex/gpt-6.1-terra",
      },
    },
  },
  play: async ({ canvasElement }) => {
    await userEvent.click(await within(canvasElement).findByRole("combobox", { name: "Effort" }));
    await expect(await within(document.body).findByRole("option", { name: "xhigh" })).toBeTruthy();
  },
};

export const MainSessionOnAPhone: Story = {
  ...MainSession,
  globals: { viewport: { value: "mobile1" } },
};

/** On a phone: the pickers under their names. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };

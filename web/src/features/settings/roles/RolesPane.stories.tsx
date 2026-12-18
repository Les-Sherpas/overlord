import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, within } from "storybook/test";
import { rolesGroup, SETTINGS_API } from "../fixtures";
import { RolesPane } from "./RolesPane";

const meta = {
  title: "Organisms/Settings/RolesPane",
  component: RolesPane,
  args: { group: rolesGroup(), onSection: fn(), project: "/test/workspace", reveal: null },
  decorators: [(Story) => <div className="w-[min(64rem,95vw)]">{Story()}</div>],
  parameters: { api: SETTINGS_API, layout: "padded" },
} satisfies Meta<typeof RolesPane>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The roles and the shared parts in the list, the first role's stack open. */
export const Default: Story = {};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

/** The worker picked, its Model tab open. */
export const WorkerModel: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: /^Worker/u }));
    await userEvent.click(await canvas.findByRole("tab", { name: "Model" }));
    await expect(await canvas.findByRole("combobox", { name: "Model" })).toBeTruthy();
  },
};

/** On a phone. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };

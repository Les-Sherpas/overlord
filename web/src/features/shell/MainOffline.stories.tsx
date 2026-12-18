import type { Meta, StoryObj } from "@storybook/react-vite";
import { NOW } from "../../../.storybook/app";
import { MainOffline } from "./MainOffline";

const meta = {
  args: {
    home: false,
    main: "SquishyLeavitt",
    mainWord: "Lead",
    now: NOW,
    project: "/test/workspace",
  },
  component: MainOffline,
  decorators: [
    (Story) => (
      <div className="w-[min(60rem,100vw)]">
        <Story />
      </div>
    ),
  ],
  parameters: { layout: "padded" },
  title: "Organisms/Shell/MainOffline",
} satisfies Meta<typeof MainOffline>;

export default meta;
type Story = StoryObj<typeof meta>;

/** On any other page: the banner links to the main. */
export const ElsewhereInTheApp: Story = {};

/** On the main session's own chat: nothing to link to. */
export const OnTheMainPage: Story = { args: { home: true } };

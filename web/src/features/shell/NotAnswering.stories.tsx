import { StreamStateContext } from "@overlord/api/shell/useChangeStream";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { NotAnswering } from "./NotAnswering";

const meta = {
  component: NotAnswering,
  decorators: [
    (Story) => (
      <StreamStateContext.Provider value={{ lostSince: Date.now() - 5 * 60_000 }}>
        <div className="w-[min(60rem,100vw)]">
          <Story />
        </div>
      </StreamStateContext.Provider>
    ),
  ],
  parameters: { docs: { story: { inline: false } }, layout: "padded" },
  title: "Organisms/Shell/NotAnswering",
} satisfies Meta<typeof NotAnswering>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The change stream down for five minutes: overlordd stopped, or this device offline. */
export const ConnectionLost: Story = {};

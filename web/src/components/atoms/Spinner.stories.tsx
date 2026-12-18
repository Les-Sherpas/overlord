import type { Meta, StoryObj } from "@storybook/react-vite";
import { Button } from "@/components/atoms/Button";
import { Spinner } from "@/components/atoms/Spinner";

const meta = {
  title: "Atoms/Spinner",
  component: Spinner,
} satisfies Meta<typeof Spinner>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Work of unknown length; it announces itself as a status named "Loading". */
export const Default: Story = {};

/** A button whose request is running: disabled, with the spinner before its label. */
export const InButton: Story = {
  render: () => (
    <Button disabled={true}>
      <Spinner data-icon="inline-start" />
      Saving
    </Button>
  ),
};

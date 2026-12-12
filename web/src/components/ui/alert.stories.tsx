import type { Meta, StoryObj } from "@storybook/react-vite";
import { InfoIcon, OctagonXIcon, TriangleAlertIcon } from "lucide-react";
import { Alert, AlertAction, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";

const meta = {
  title: "UI/Alert",
  component: Alert,
  args: { className: "w-96" },
  argTypes: { variant: { control: "inline-radio", options: ["default", "warn", "destructive"] } },
} satisfies Meta<typeof Alert>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Information the reader should notice but need not act on. */
export const Default: Story = {
  render: (args) => (
    <Alert {...args}>
      <InfoIcon />
      <AlertTitle>Sync scheduled</AlertTitle>
      <AlertDescription>The next sync runs in 5 minutes.</AlertDescription>
    </Alert>
  ),
};

/** A risk the reader should weigh before going on. */
export const Warn: Story = {
  args: { variant: "warn" },
  render: (args) => (
    <Alert {...args}>
      <TriangleAlertIcon />
      <AlertTitle>Disk almost full</AlertTitle>
      <AlertDescription>92% of the volume is used.</AlertDescription>
    </Alert>
  ),
};

/** A failure that stopped something. */
export const Destructive: Story = {
  args: { variant: "destructive" },
  render: (args) => (
    <Alert {...args}>
      <OctagonXIcon />
      <AlertTitle>Sync failed</AlertTitle>
      <AlertDescription>The server answered 503.</AlertDescription>
    </Alert>
  ),
};

/** A failure the reader can fix from the alert itself. */
export const WithAction: Story = {
  args: { variant: "destructive" },
  render: (args) => (
    <Alert {...args}>
      <OctagonXIcon />
      <AlertTitle>Sync failed</AlertTitle>
      <AlertDescription>The server answered 503.</AlertDescription>
      <AlertAction>
        <Button size="xs" variant="outline">
          Retry
        </Button>
      </AlertAction>
    </Alert>
  ),
};

import type { Meta, StoryObj } from "@storybook/react-vite";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";

const meta = {
  title: "UI/Card",
  component: Card,
  argTypes: { size: { control: "inline-radio", options: ["default", "sm"] } },
  render: (args) => (
    <Card {...args} className="w-80">
      <CardHeader>
        <CardTitle>Usage</CardTitle>
        <CardDescription>Last 7 days</CardDescription>
        <CardAction>
          <Button size="xs" variant="outline">
            Export
          </Button>
        </CardAction>
      </CardHeader>
      <CardContent className="tabular-nums">1,204 requests</CardContent>
      <CardFooter>Updated 2 minutes ago</CardFooter>
    </Card>
  ),
} satisfies Meta<typeof Card>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A self-contained block: title, its one action, content, and a footer for provenance. */
export const Default: Story = {};

/** The compact size, for cards packed in a grid. */
export const Small: Story = { args: { size: "sm" } };

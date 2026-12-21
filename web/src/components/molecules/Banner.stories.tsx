import type { Meta, StoryObj } from "@storybook/react-vite";
import { CloudOffIcon, OctagonXIcon } from "lucide-react";
import { expect, fn } from "storybook/test";
import { buttonVariants } from "@/components/atoms/Button";
import { Banner } from "./Banner";

const meta = {
  title: "Molecules/Banner",
  component: Banner,
  args: {
    dismissLabel: "Dismiss the warning",
    onDismiss: fn(),
    icon: CloudOffIcon,
    lead: "Overlord isn't answering (since 09:00).",
    detail: " The page shows the last data it got. The connection to it failed.",
    tone: "warn",
  },
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof Banner>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Something is degraded but the page still works: the warn tone. */
export const Warn: Story = {
  play: async ({ args, canvas, userEvent }) => {
    await expect(canvas.getByRole("alert")).toHaveTextContent("Overlord isn't answering");
    await userEvent.click(canvas.getByRole("button", { name: "Dismiss the warning" }));
    await expect(args.onDismiss).toHaveBeenCalledOnce();
  },
};

/** Something blocks work: the fault tone, with the one action that helps. */
export const FaultWithAction: Story = {
  args: {
    tone: "fault",
    icon: OctagonXIcon,
    lead: "Lead is offline",
    detail: ": its session isn't running, so nothing gets dispatched, answered or merged.",
    action: (
      <a className={buttonVariants({ size: "dense", variant: "outline" })} href="/">
        Open the main session
      </a>
    ),
  },
};

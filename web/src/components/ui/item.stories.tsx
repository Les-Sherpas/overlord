import type { Meta, StoryObj } from "@storybook/react-vite";
import { KeyRoundIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Item,
  ItemActions,
  ItemContent,
  ItemDescription,
  ItemGroup,
  ItemMedia,
  ItemSeparator,
  ItemTitle,
} from "@/components/ui/item";

const meta = {
  title: "UI/Item",
  component: Item,
  argTypes: {
    size: { control: "inline-radio", options: ["default", "sm", "xs"] },
    variant: { control: "inline-radio", options: ["default", "outline", "muted"] },
  },
  render: (args) => (
    <Item {...args} className="w-96">
      <ItemMedia variant="icon">
        <KeyRoundIcon />
      </ItemMedia>
      <ItemContent>
        <ItemTitle>MacBook passkey</ItemTitle>
        <ItemDescription>Added 3 days ago</ItemDescription>
      </ItemContent>
      <ItemActions>
        <Button size="sm" variant="outline">
          Remove
        </Button>
      </ItemActions>
    </Item>
  ),
} satisfies Meta<typeof Item>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One row of a list: media, title, a fact, and the row's action. */
export const Default: Story = {};

/** A row that stands alone on the page, outlined. */
export const Outline: Story = { args: { variant: "outline" } };

/** A row set apart from its neighbours by a muted fill. */
export const Muted: Story = { args: { variant: "muted" } };

/** Several rows announced as a list. */
export const Group: Story = {
  render: () => (
    <ItemGroup className="w-96">
      {["MacBook", "iPhone", "YubiKey"].map((name) => (
        <Item key={name} role="listitem" variant="outline">
          <ItemContent>
            <ItemTitle>{name} passkey</ItemTitle>
          </ItemContent>
        </Item>
      ))}
    </ItemGroup>
  ),
};

/** Two rows split by a rule, outside a list. */
export const Separated: Story = {
  render: () => (
    <div className="w-96">
      <Item>
        <ItemContent>
          <ItemTitle>Profile</ItemTitle>
        </ItemContent>
      </Item>
      <ItemSeparator />
      <Item>
        <ItemContent>
          <ItemTitle>Passkeys</ItemTitle>
        </ItemContent>
      </Item>
    </div>
  ),
};

import type { Meta, StoryObj } from "@storybook/react-vite";
import { Kbd } from "@/components/atoms/Kbd";
import { PopoverHeading, PopoverSurface } from "./PopoverSurface";

const meta = {
  args: {
    children: (
      <>
        <PopoverHeading
          keys={
            <>
              <Kbd variant="hint">Alt</Kbd>
              <Kbd variant="hint">P</Kbd>
            </>
          }
        >
          Model and thinking
        </PopoverHeading>
        {["Sonnet 4.5", "Opus 4.1", "Auto"].map((name, index) => (
          <div
            className={
              index === 0
                ? "flex h-8 items-center rounded-md bg-accent px-2 text-sm text-accent-foreground"
                : "flex h-8 items-center rounded-md px-2 text-sm"
            }
            key={name}
            role="menuitem"
            tabIndex={-1}
          >
            {name}
          </div>
        ))}
      </>
    ),
    className: "w-72",
    label: "Model and thinking",
  },
  component: PopoverSurface,
  title: "Molecules/Chat/PopoverSurface",
} satisfies Meta<typeof PopoverSurface>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The command bar's popup: its heading with the keys that open it, rows of 32px, the highlighted one on the accent. */
export const Menu: Story = {};

/** The dark theme. */
export const MenuDark: Story = { globals: { theme: "dark" } };

import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, waitFor, within } from "storybook/test";
import {
  Combobox,
  ComboboxChip,
  ComboboxChips,
  ComboboxChipsInput,
  ComboboxCollection,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxGroup,
  ComboboxInput,
  ComboboxItem,
  ComboboxLabel,
  ComboboxList,
  ComboboxValue,
  useComboboxAnchor,
} from "@/components/organisms/Combobox";

const FRUITS = ["Apple", "Banana", "Cherry", "Grape", "Mango"];

type Produce = { label: string; items: string[] };

const PRODUCE: Produce[] = [
  { items: ["Apple", "Banana", "Mango"], label: "Fruit" },
  { items: ["Carrot", "Leek", "Pea"], label: "Vegetables" },
];

const meta = {
  title: "Organisms/Combobox",
  component: Combobox,
  args: { items: FRUITS },
} satisfies Meta<typeof Combobox>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One value out of a list too long to scan: typing filters it. */
export const Default: Story = {
  render: (args) => (
    <Combobox {...args}>
      <ComboboxInput aria-label="Fruit" className="w-64" placeholder="Search fruit" />
      <ComboboxContent>
        <ComboboxEmpty>No fruit matches.</ComboboxEmpty>
        <ComboboxList aria-label="Fruit">
          {(item: string) => (
            <ComboboxItem key={item} value={item}>
              {item}
            </ComboboxItem>
          )}
        </ComboboxList>
      </ComboboxContent>
    </Combobox>
  ),
  play: async ({ canvas, canvasElement, userEvent }) => {
    await userEvent.type(canvas.getByRole("combobox", { name: "Fruit" }), "an");
    const body = within(canvasElement.ownerDocument.body);
    await waitFor(() => expect(body.getByRole("option", { name: "Banana" })).toBeVisible());
    await expect(body.getByRole("option", { name: "Mango" })).toBeVisible();
    await expect(body.queryByRole("option", { name: "Apple" })).toBeNull();
    // The open popup marks the page outside it `aria-hidden` (base-ui modality); ending closed runs axe on the
    // resting state, where the `input-group-addon` trigger button is visible again.
    await userEvent.keyboard("{Escape}");
  },
};

/** A long list in labelled groups, each group filtered on its own. */
export const Grouped: Story = {
  render: () => (
    <Combobox items={PRODUCE}>
      <ComboboxInput aria-label="Produce" className="w-64" placeholder="Search produce" />
      <ComboboxContent>
        <ComboboxEmpty>Nothing matches.</ComboboxEmpty>
        <ComboboxList aria-label="Produce">
          {(group: Produce) => (
            <ComboboxGroup items={group.items} key={group.label}>
              <ComboboxLabel>{group.label}</ComboboxLabel>
              <ComboboxCollection>
                {(item: string) => (
                  <ComboboxItem key={item} value={item}>
                    {item}
                  </ComboboxItem>
                )}
              </ComboboxCollection>
            </ComboboxGroup>
          )}
        </ComboboxList>
      </ComboboxContent>
    </Combobox>
  ),
};

function MultipleDemo() {
  const anchor = useComboboxAnchor();
  return (
    <Combobox defaultValue={["Apple"]} items={FRUITS} multiple={true}>
      <ComboboxChips className="w-72" ref={anchor}>
        <ComboboxValue>
          {(values: string[]) => (
            <>
              {values.map((value) => (
                <ComboboxChip key={value} removeLabel={`Remove ${value}`}>
                  {value}
                </ComboboxChip>
              ))}
              <ComboboxChipsInput aria-label="Fruits" placeholder="Add a fruit" />
            </>
          )}
        </ComboboxValue>
      </ComboboxChips>
      <ComboboxContent anchor={anchor}>
        <ComboboxEmpty>No fruit matches.</ComboboxEmpty>
        <ComboboxList aria-label="Fruits">
          {(item: string) => (
            <ComboboxItem key={item} value={item}>
              {item}
            </ComboboxItem>
          )}
        </ComboboxList>
      </ComboboxContent>
    </Combobox>
  );
}

/** Several values, each a removable chip; its remove button names the value. */
export const Multiple: Story = {
  render: () => <MultipleDemo />,
  play: async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Remove Apple" }));
    await expect(canvas.queryByRole("button", { name: "Remove Apple" })).toBeNull();
  },
};

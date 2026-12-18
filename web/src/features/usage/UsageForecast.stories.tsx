import { type ForecastAccount, projectForecast } from "@overlord/core/usage/forecast";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, within } from "storybook/test";
import { UsageForecast } from "./UsageForecast";

/** A Thursday morning: the weekday names in the tooltips stay the same whenever the stories are built. */
const NOW = 1_795_687_200_000;
const HOUR = 3_600_000;

function account(
  label: string,
  weight: number | null,
  resetsInHours: number | null,
): ForecastAccount {
  return { label, weight, resetsAt: resetsInHours === null ? null : NOW + resetsInHours * HOUR };
}

const meta = {
  component: UsageForecast,
  decorators: [
    (Story) => (
      <div className="w-[28rem] rounded-md border bg-popover p-3 text-popover-foreground">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Usage/UsageForecast",
} satisfies Meta<typeof UsageForecast>;
export default meta;
type Story = StoryObj<typeof meta>;

/** Three accounts refilling at different hours: the curve falls at the pace and steps up at each bar. */
export const SeveralRefills: Story = {
  args: {
    forecast: projectForecast({
      accounts: [account("Work", 5, 28), account("Perso", 1, 71), account("Side", 1, 120)],
      now: NOW,
      pace: 1.4,
      usedPct: 55,
    }),
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    expect(canvas.getAllByTestId("usage-forecast-refill")).toHaveLength(3);
    expect(canvas.getByRole("slider").getAttribute("aria-label")).toMatch(
      /^Week forecast: Pool 45% left, refills /u,
    );
  },
};

/** No account refills inside the week: the curve only falls. */
export const NoRefill: Story = {
  args: {
    forecast: projectForecast({
      accounts: [account("Work", 5, 200)],
      now: NOW,
      pace: 0.6,
      usedPct: 30,
    }),
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    expect(canvas.queryAllByTestId("usage-forecast-refill")).toHaveLength(0);
    expect(canvas.getByRole("slider").getAttribute("aria-label")).toMatch(/, no lockout$/u);
  },
};

/** The pool reaches zero before the refill: a hatched stretch, then the step up. */
export const Lockout: Story = {
  args: {
    forecast: projectForecast({
      accounts: [account("Work", 5, 90), account("Perso", 1, null)],
      now: NOW,
      pace: 2.5,
      usedPct: 80,
    }),
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    expect(canvas.getAllByTestId("usage-forecast-lockout").length).toBeGreaterThan(0);
    expect(canvas.getByTestId("usage-forecast-readout").textContent).toMatch(/lockout in /u);
  },
};

/** Two paces: the range between the six-hour pace and the whole history's is shaded. */
export const PaceRange: Story = {
  args: {
    forecast: projectForecast({
      accounts: [account("Work", 5, 28), account("Perso", 1, 71)],
      altPace: 0.5,
      now: NOW,
      pace: 1.9,
      usedPct: 45,
    }),
  },
  play: async ({ canvasElement }) => {
    expect(within(canvasElement).getByTestId("usage-forecast-band")).toBeTruthy();
  },
};

/** Ten accounts, some refilling within the hour of each other: their chips merge. */
export const ManyAccounts: Story = {
  args: {
    forecast: projectForecast({
      accounts: Array.from({ length: 10 }, (_, i) => account(`Account ${i + 1}`, 1, 20 + i * 9)),
      now: NOW,
      pace: 1.2,
      usedPct: 70,
    }),
  },
  play: async ({ canvasElement }) => {
    expect(within(canvasElement).getAllByTestId("usage-forecast-refill").length).toBeLessThan(10);
  },
};

/** No pace measured and no refill coming: Mimic draws nothing, and so does this. */
export const Flat: Story = {
  args: { forecast: projectForecast({ accounts: [], now: NOW, pace: null, usedPct: 40 }) },
};

/** No pace known yet, a refill coming: the curve only steps up. */
export const NoPace: Story = {
  args: {
    forecast: projectForecast({
      accounts: [account("Work", 5, 48)],
      now: NOW,
      pace: null,
      usedPct: 60,
    }),
  },
};

/** Mimic reports no usage: the graphic says so. */
export const Unavailable: Story = {
  args: { forecast: null },
  play: async ({ canvasElement }) => {
    expect(within(canvasElement).getByTestId("usage-forecast-empty")).toBeTruthy();
  },
};

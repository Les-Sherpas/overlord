import { withThemeByClassName } from "@storybook/addon-themes";
import type { Decorator, Preview, ReactRenderer } from "@storybook/react-vite";
import { LazyMotion, MotionConfig } from "motion/react";
import { ThemeProvider } from "next-themes";
import { TooltipProvider } from "@/components/atoms/Tooltip";
import { loadMotionFeatures } from "@/lib/motion";
import { withApp } from "./app";
import "@/index.css";
import { setPlatform } from "@overlord/api/platform";
import { setHtmlParser } from "@overlord/core/asks/htmlParser";
import { startColourTheme } from "@/features/theme/colourTheme";
import { browserHtmlParser } from "@/htmlParser";
import { startVisualViewport } from "@/lib/visualViewport";
import { webPlatform } from "@/platform";

setPlatform(webPlatform);
setHtmlParser(browserHtmlParser);
// The colour theme this browser chose, as `src/main.tsx` draws it.
startColourTheme();
// The visual viewport the shell is fixed to, as `src/main.tsx` follows it.
startVisualViewport();

/** `src/main.tsx`'s providers; next-themes is forced to the toolbar's theme so `useTheme` readers agree with it. */
const withAppProviders: Decorator = (Story, { globals }) => (
  <ThemeProvider
    attribute="class"
    disableTransitionOnChange={true}
    forcedTheme={globals.theme === "dark" ? "dark" : "light"}
  >
    <LazyMotion features={loadMotionFeatures} strict={true}>
      <MotionConfig reducedMotion="user">
        <TooltipProvider delay={300}>
          <Story />
        </TooltipProvider>
      </MotionConfig>
    </LazyMotion>
  </ThemeProvider>
);

const preview: Preview = {
  decorators: [
    withApp,
    withAppProviders,
    withThemeByClassName<ReactRenderer>({
      defaultTheme: "light",
      themes: { dark: "dark", light: "" },
    }),
  ],
  parameters: {
    a11y: { test: "error" },
    controls: { matchers: { color: /(background|color)$/iu, date: /Date$/u } },
    layout: "centered",
  },
  tags: ["autodocs"],
};

export default preview;

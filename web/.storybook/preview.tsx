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

// `src/main.tsx`'s platform, except that no event stream reaches out: each one opens and stays silent, as an idle
// overlordd's does. A stream that failed (no server answers `/events` here) would make a chat rejoin every 3 s and
// reread its transcript fixture, which ignores the cursor and answers the whole conversation again: the thread would
// grow by its whole conversation every 3 s and scroll whatever a story selected out of view (`scripts/chat-room.ts`).
setPlatform({
  ...webPlatform,
  openEventStream: (_url, _names, handlers) => {
    queueMicrotask(handlers.onOpen);
    return { close: () => undefined };
  },
});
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

import { withThemeByClassName } from "@storybook/addon-themes";
import type { Decorator, Preview, ReactRenderer } from "@storybook/react-vite";
import { LazyMotion, MotionConfig } from "motion/react";
import { ThemeProvider } from "next-themes";
import { TooltipProvider } from "@/components/ui/tooltip";
import { loadMotionFeatures } from "@/lib/motion";
import { frenchVocab, withApp } from "./app";
import "@/index.css";
import { setPlatform } from "@overlord/api/platform";
import snapshotFixture from "@overlord/api/testing/fixtures/snapshot.json";
import { setHtmlParser } from "@overlord/core/asks/htmlParser";
import { isLanguage, setLanguage } from "@overlord/core/i18n/language";
import { startColourTheme } from "@/features/theme/colourTheme";
import { browserHtmlParser } from "@/htmlParser";
import { startVisualViewport } from "@/lib/visualViewport";
import { webPlatform } from "@/platform";

/**
 * A story drawn with `globals=language:fr` (the toolbar's, or a screenshot's URL) starts in French before any story
 * module reads the shared snapshot fixture, which then carries overlordd's French words, as a French panel's does.
 */
const startLanguage = new URLSearchParams(window.location.search)
  .get("globals")
  ?.match(/language:(\w+)/u)?.[1];
if (isLanguage(startLanguage)) {
  setLanguage(startLanguage);
  if (startLanguage === "fr") {
    Object.assign(snapshotFixture, { language: "fr", vocab: frenchVocab() });
  }
}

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

/** The toolbar's language, set before the story's world draws, which is drawn again whole on a change, as the app is. */
const withLanguage: Decorator = (Story, { globals }) => {
  const language = isLanguage(globals.language) ? globals.language : "en";
  setLanguage(language);
  return (
    <div className="contents" key={language} lang={language}>
      <Story />
    </div>
  );
};

const preview: Preview = {
  decorators: [
    withApp,
    withAppProviders,
    withThemeByClassName<ReactRenderer>({
      defaultTheme: "light",
      themes: { dark: "dark", light: "" },
    }),
    withLanguage,
  ],
  globalTypes: {
    language: {
      description: "The panel's language (panel.language)",
      toolbar: { dynamicTitle: true, icon: "globe", items: ["en", "fr"] },
    },
  },
  initialGlobals: { language: "en" },
  parameters: {
    a11y: { test: "error" },
    controls: { matchers: { color: /(background|color)$/iu, date: /Date$/u } },
    layout: "centered",
  },
  tags: ["autodocs"],
};

export default preview;

import type { TokenGroup } from "./declaration";

export const lightElevations: TokenGroup = {
  values: {
    "elevation-1": "0 0 #0000",
    // i18n-ignore: CSS value
    "elevation-2": "0 8px 20px -8px rgb(22 26 33 / 0.28), 0 0 0 1px rgb(22 26 33 / 0.04)",
    // i18n-ignore: CSS value
    "elevation-3": "0 20px 40px -12px rgb(22 26 33 / 0.36), 0 0 0 1px rgb(22 26 33 / 0.06)",
  },
};

export const darkElevations: TokenGroup = {
  values: {
    "elevation-1": "0 0 #0000",
    // i18n-ignore: CSS value
    "elevation-2": "0 10px 24px -10px rgb(0 0 0 / 0.7), 0 0 0 1px rgb(255 255 255 / 0.04)",
    // i18n-ignore: CSS value
    "elevation-3": "0 24px 48px -14px rgb(0 0 0 / 0.8), 0 0 0 1px rgb(255 255 255 / 0.05)",
  },
};

/** The theme's shadow sizes: size name -> the elevation custom property it reads. */
export const shadowScale: Readonly<Record<string, string>> = {
  xs: "elevation-1",
  sm: "elevation-1",
  md: "elevation-2",
  lg: "elevation-3",
};

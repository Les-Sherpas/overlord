import "react";

// Inline custom properties (`--sidebar-width`, `--gap`) are valid CSS that
// React's `CSSProperties` does not list; declaring them here lets the vendored
// components pass a style object without a type assertion.
declare module "react" {
  interface CSSProperties {
    [key: `--${string}`]: string | number | undefined;
  }
}

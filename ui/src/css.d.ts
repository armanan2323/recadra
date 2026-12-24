import "react";

declare module "react" {
  interface CSSProperties {
    /** Custom properties used in the style sheets. */
    [name: `--${string}`]: string | number | undefined;
  }
}

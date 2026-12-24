import { useLayoutEffect, useSyncExternalStore } from "react";
import * as commands from "../bindings/commands";
import { useApp } from "./app";

const light = window.matchMedia("(prefers-color-scheme: light)");

const watch = (changed: () => void) => {
  light.addEventListener("change", changed);
  return () => light.removeEventListener("change", changed);
};

/** The theme that is really shown. */
export function useTheme(): "dark" | "light" {
  const chosen = useApp((a) => a.settings.theme);
  const system = useSyncExternalStore(watch, () => light.matches);
  if (chosen === "system") return system ? "light" : "dark";
  return chosen;
}

/** Applies the theme to the page and to the parts of the window that Windows draws. */
export function useApplyTheme(): void {
  const theme = useTheme();
  // Before the other effects, because some of them read the new colors from the page.
  useLayoutEffect(() => {
    const root = document.documentElement;
    root.dataset["theme"] = theme;
    const style = getComputedStyle(root);
    const color = (name: string) => style.getPropertyValue(name).trim();
    void commands
      .setWindowColors(color("--stage"), color("--ground"), color("--text"))
      .catch(() => undefined);
  }, [theme]);
}

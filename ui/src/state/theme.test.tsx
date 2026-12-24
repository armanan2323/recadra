import { act, render } from "@testing-library/react";
import { useEffect } from "react";
import { describe, expect, it } from "vitest";
import { sampleSnapshot } from "../test/sample";
import { load } from "./app";
import { useApplyTheme, useTheme } from "./theme";

describe("the theme", () => {
  it("is applied to the page before components read their colors from it", () => {
    const seen: (string | undefined)[] = [];
    function Reader() {
      const theme = useTheme();
      useEffect(() => {
        seen.push(document.documentElement.dataset["theme"]);
      }, [theme]);
      return null;
    }
    function Page() {
      useApplyTheme();
      return <Reader />;
    }
    const change = (theme: "dark" | "light") => {
      const { settings, ...rest } = sampleSnapshot();
      load({ ...rest, settings: { ...settings, theme } });
    };
    change("dark");
    render(<Page />);
    act(() => change("light"));
    act(() => change("dark"));
    expect(seen).toEqual(["dark", "light", "dark"]);
  });
});

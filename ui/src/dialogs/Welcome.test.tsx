import { act, render, screen } from "@testing-library/react";
import { describe, it } from "vitest";
import { load } from "../state/app";
import { sampleSnapshot } from "../test/sample";
import { WelcomeDialog } from "./Welcome";

const snapshot = (setup_finished: boolean) => {
  const sample = sampleSnapshot();
  return { ...sample, settings: { ...sample.settings, setup_finished } };
};

describe("the setup assistant", () => {
  it("stays the same until it has closed", async () => {
    load(snapshot(false));
    render(<WelcomeDialog onClose={() => undefined} />);
    await screen.findByRole("dialog", { name: "Welcome to Rift Studio" });
    // This change arrives before the answer to the command, which closes the window.
    act(() => load(snapshot(true)));
    screen.getByRole("dialog", { name: "Welcome to Rift Studio" });
    screen.getByRole("button", { name: "Start with an empty scene" });
  });

  it("has another name when it is opened again", async () => {
    load(snapshot(true));
    render(<WelcomeDialog onClose={() => undefined} />);
    await screen.findByRole("dialog", { name: "Setup assistant" });
  });
});

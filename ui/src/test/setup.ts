import { cleanup } from "@testing-library/react";
import { afterEach, beforeEach, vi } from "vitest";
import { backend } from "./backend";

// Commands go to a stand-in for the application instead of a real one.
vi.mock("@tauri-apps/api/core", async () => await import("./backend"));

// What jsdom lacks. Nothing is measured there, so these only have to exist.
class NoResizeObserver implements ResizeObserver {
  observe(): void {}
  unobserve(): void {}
  disconnect(): void {}
}
vi.stubGlobal("ResizeObserver", NoResizeObserver);
vi.stubGlobal("matchMedia", (media: string) => ({
  matches: false,
  media,
  addEventListener: () => undefined,
  removeEventListener: () => undefined,
}));
HTMLCanvasElement.prototype.getContext = () => null;
Element.prototype.setPointerCapture = () => undefined;
Element.prototype.releasePointerCapture = () => undefined;

beforeEach(() => backend.reset());
afterEach(cleanup);

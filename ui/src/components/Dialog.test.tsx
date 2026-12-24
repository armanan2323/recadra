import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { Dialog } from "./Dialog";
import { Tabs } from "./Tabs";

const TABS = [
  { id: "speed", label: "Speed" },
  { id: "log", label: "Log" },
];

function Page({ locked = false, onClose = () => undefined }: { locked?: boolean; onClose?: () => void }) {
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState("log");
  const close = () => {
    setOpen(false);
    onClose();
  };
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Open
      </button>
      {open && (
        <Dialog title="Diagnostics" onClose={close} locked={locked}>
          <Tabs label="Views" tabs={TABS} active={tab} onChange={setTab} />
        </Dialog>
      )}
    </>
  );
}

describe("a dialog", () => {
  it("puts the focus on the selected tab and gives it back at the end", async () => {
    render(<Page />);
    const button = screen.getByRole("button", { name: "Open" });
    await userEvent.click(button);
    expect(screen.getByRole("dialog", { name: "Diagnostics" })).toBeTruthy();
    expect(document.activeElement).toBe(screen.getByRole("tab", { name: "Log" }));
    await userEvent.keyboard("{ArrowRight}");
    expect(document.activeElement).toBe(screen.getByRole("tab", { name: "Speed" }));
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(button);
  });

  it("closes with Escape although nothing in it has the focus", async () => {
    render(<Page />);
    await userEvent.click(screen.getByRole("button", { name: "Open" }));
    // The browser does this when it disables the button that was pressed.
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    expect(document.activeElement).toBe(document.body);
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("closes alone when it lies above another one", async () => {
    const closed: string[] = [];
    const both = (top: boolean) => (
      <>
        <div inert={top}>
          <Dialog title="Below" onClose={() => closed.push("below")}>
            Text
          </Dialog>
        </div>
        {top && (
          <div>
            <Dialog title="Above" onClose={() => closed.push("above")}>
              Text
            </Dialog>
          </div>
        )}
      </>
    );
    const { rerender } = render(both(true));
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    await userEvent.keyboard("{Escape}");
    expect(closed).toEqual(["above"]);
    rerender(both(false));
    await userEvent.keyboard("{Escape}");
    expect(closed).toEqual(["above", "below"]);
  });

  it("stays open while it is locked", async () => {
    const onClose = vi.fn();
    render(<Page locked onClose={onClose} />);
    await userEvent.click(screen.getByRole("button", { name: "Open" }));
    await userEvent.keyboard("{Escape}");
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.queryByRole("button", { name: "Close" })).toBeNull();
  });
});

import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { ColorInput, Field, NumberInput, SliderField, TextInput, joinColor, parseNumber, splitColor } from "./fields";

describe("parseNumber", () => {
  it("understands different ways to write numbers", () => {
    expect(parseNumber("1920", true)).toBe(1920);
    expect(parseNumber(" 6 000 ", true)).toBe(6000);
    expect(parseNumber("6,000", true)).toBe(6000);
    expect(parseNumber("59,94", false)).toBe(59.94);
    expect(parseNumber("−3.5", false)).toBe(-3.5);
    expect(parseNumber(".5", false)).toBe(0.5);
  });
  it("rejects everything else", () => {
    for (const text of ["", "-", "12px", "1e5", "1.2.3", "abc"]) {
      expect(parseNumber(text, false)).toBeNull();
    }
  });
});

function Numbers({ onChange }: { onChange: (value: number) => void }) {
  const [value, setValue] = useState(10);
  return (
    <NumberInput
      label="Amount"
      value={value}
      onChange={(v) => {
        setValue(v);
        onChange(v);
      }}
      min={0}
      max={100}
    />
  );
}

describe("Field", () => {
  it("gives its label to one of several controls only", () => {
    const { container } = render(
      <Field label="Background" hint="Behind the text">
        <ColorInput label="Background color" value="#102030" onChange={() => undefined} withAlpha />
      </Field>,
    );
    const ids = [...container.querySelectorAll("[id]")].map((e) => e.id);
    expect(new Set(ids).size).toBe(ids.length);
    const target = container.querySelector("label")?.htmlFor;
    expect(container.querySelector("input[type=color]")?.id).toBe(target);
    expect(screen.getByRole("textbox", { name: "Background color: opacity" })).toBeTruthy();
  });
});

describe("NumberInput", () => {
  it("keeps a number when the field is left and limits it", async () => {
    const onChange = vi.fn();
    render(<Numbers onChange={onChange} />);
    const input = screen.getByRole<HTMLInputElement>("textbox", { name: "Amount" });
    await userEvent.clear(input);
    await userEvent.type(input, "250");
    expect(input.getAttribute("aria-invalid")).toBe("true");
    expect(onChange).not.toHaveBeenCalled();
    await userEvent.tab();
    expect(onChange).toHaveBeenCalledExactlyOnceWith(100);
    expect(input.value).toBe("100");
  });

  it("takes back an unfinished change with Escape", async () => {
    const onChange = vi.fn();
    const outer = vi.fn();
    render(
      <div onKeyDown={outer}>
        <Numbers onChange={onChange} />
      </div>,
    );
    const input = screen.getByRole<HTMLInputElement>("textbox", { name: "Amount" });
    await userEvent.type(input, "7{Escape}");
    expect(input.value).toBe("10");
    expect(outer).not.toHaveBeenCalledWith(expect.objectContaining({ key: "Escape" }));
    await userEvent.keyboard("{Escape}");
    expect(outer).toHaveBeenCalledWith(expect.objectContaining({ key: "Escape" }));
    expect(onChange).not.toHaveBeenCalled();
  });

  it("changes with the arrow keys", async () => {
    const onChange = vi.fn();
    render(<Numbers onChange={onChange} />);
    screen.getByRole("textbox", { name: "Amount" }).focus();
    await userEvent.keyboard("{ArrowUp}{ArrowUp}{PageDown}{PageDown}");
    expect(onChange.mock.calls.map(([v]) => v as number)).toEqual([11, 12, 2, 0]);
  });

  it("does nothing with text that is not a number", async () => {
    const onChange = vi.fn();
    render(<Numbers onChange={onChange} />);
    const input = screen.getByRole<HTMLInputElement>("textbox", { name: "Amount" });
    await userEvent.clear(input);
    await userEvent.type(input, "abc");
    await userEvent.tab();
    expect(onChange).not.toHaveBeenCalled();
    expect(input.value).toBe("10");
  });
});

describe("SliderField", () => {
  it("shows a factor and keeps the original unit", () => {
    const onChange = vi.fn();
    render(
      <SliderField label="Strength" value={0.25} onChange={onChange} min={0} max={1} step={0.01} factor={100} unit="%" />,
    );
    expect(screen.getByRole<HTMLInputElement>("textbox").value).toBe("25");
    const slider = screen.getByRole("slider");
    expect(slider.getAttribute("aria-valuetext")).toBe("25\u00a0%");
    fireEvent.change(slider, { target: { value: "0.5" } });
    expect(onChange).toHaveBeenCalledWith(0.5);
  });
});

describe("ColorInput", () => {
  it("splits and joins colors with opacity", () => {
    expect(splitColor("#AABBCC80")).toEqual({ rgb: "#aabbcc", alpha: 128 / 255 });
    expect(joinColor("#aabbcc", 128 / 255)).toBe("#aabbcc80");
    expect(joinColor("#aabbcc", 1)).toBe("#aabbcc");
  });
  it("accepts typed colors only when they are complete", async () => {
    const onChange = vi.fn();
    render(<ColorInput label="Color" value="#ff0000" onChange={onChange} />);
    const text = screen.getByRole("textbox");
    await userEvent.clear(text);
    await userEvent.type(text, "00ff0");
    expect(onChange).not.toHaveBeenCalled();
    await userEvent.type(text, "0");
    expect(onChange).toHaveBeenCalledExactlyOnceWith("#00ff00");
  });
});

describe("Field", () => {
  it("connects label, control and message", () => {
    render(
      <Field label="Server" error="The address is incomplete.">
        <TextInput value="" onChange={() => undefined} />
      </Field>,
    );
    const input = screen.getByRole("textbox", { name: "Server" });
    expect(input.getAttribute("aria-invalid")).toBe("true");
    const note = document.getElementById(input.getAttribute("aria-describedby") ?? "");
    expect(note?.textContent).toBe("The address is incomplete.");
  });
});

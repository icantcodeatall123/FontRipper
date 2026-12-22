import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { expect, it } from "vitest";

import { ShapeSlider } from "../components/ShapeSlider";

function Controlled() {
  const [value, setValue] = useState(400);
  return <ShapeSlider label="Weight" min={100} start={400} max={900} step={1} value={value} onChange={setValue} />;
}

const slider = () => screen.getByRole<HTMLInputElement>("slider", { name: "Weight" });
const number = () => screen.getByRole<HTMLInputElement>("textbox", { name: "Weight value" });

it("resets to the start value, not the font's default", async () => {
  render(<Controlled />);
  expect(screen.queryByRole("button", { name: "Reset Weight" })).toBeNull();
  fireEvent.change(slider(), { target: { value: "700" } });
  expect(number().value).toBe("700");
  await userEvent.click(screen.getByRole("button", { name: "Reset Weight" }));
  expect(slider().value).toBe("400");
});

it.each([
  ["650", "650"],
  ["5000", "900"],
  ["-3", "100"],
  ["abc", "400"],
  ["", "400"],
])("typing %j gives %s", async (typed, expected) => {
  render(<Controlled />);
  await userEvent.clear(number());
  if (typed) await userEvent.type(number(), typed);
  await userEvent.tab();
  expect(number().value).toBe(expected);
});

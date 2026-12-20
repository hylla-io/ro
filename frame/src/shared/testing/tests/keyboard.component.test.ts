import { expect, test } from "vitest";
import { userEvent } from "vitest/browser";
import { IS_MAC } from "$shared/platform";
import { pressShiftTab, pressTab } from "../keyboard";

const WEBKIT =
  navigator.userAgent.includes("AppleWebKit") && !navigator.userAgent.includes("Chrome");

function controls() {
  document.body.innerHTML =
    '<input aria-label="Name"><button>Save</button><input type="checkbox" aria-label="Keep">' +
    '<a href="#help">Help</a><textarea aria-label="Note"></textarea>';
  return ["Name", "Save", "Keep", "Help", "Note"];
}

function focused(): string | null {
  const element = document.activeElement;
  return element?.getAttribute("aria-label") ?? element?.textContent ?? null;
}

test("pressTab reaches every control in order, and pressShiftTab walks back", async () => {
  const order = controls();
  const forward: (string | null)[] = [];
  for (const _ of order) {
    await pressTab();
    forward.push(focused());
  }
  expect(forward).toEqual(order);
  const back: (string | null)[] = [];
  for (const _ of order.slice(1)) {
    await pressShiftTab();
    back.push(focused());
  }
  expect(back).toEqual(order.slice(0, -1).reverse());
});

// The suite pins the Mac's Keyboard navigation off for its WebKit, as the CI
// runner has it (vitest.config.ts). Were the pin lost, a test that walks
// buttons with plain Tab would pass on a Mac with the setting on and fail on CI.
test("plain Tab in WebKit on a Mac passes over buttons, checkboxes and links", async () => {
  const order = controls();
  const reached: (string | null)[] = [];
  for (let step = 0; step < 2; step++) {
    await userEvent.keyboard("{Tab}");
    reached.push(focused());
  }
  expect(reached).toEqual(IS_MAC && WEBKIT ? ["Name", "Note"] : order.slice(0, 2));
});

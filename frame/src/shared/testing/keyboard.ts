import { userEvent } from "vitest/browser";
import { IS_MAC } from "$shared/platform";

// WebKit on a Mac puts buttons, checkboxes and links in the Tab order only when
// the Mac's "Keyboard navigation" setting is on. It is off as a Mac comes, on
// the CI runner, and in the component suite, which pins it off
// (scripts/webkit-keyboard-navigation-off.sh). With it off a person reaches
// every control with Option-Tab, as in Safari, and so do these. Text fields are
// reached by either key. Plain {Tab} stays right only where Tab is a command a
// component handles itself.
const TAB = IS_MAC ? "{Alt>}{Tab}{/Alt}" : "{Tab}";
const SHIFT_TAB = IS_MAC ? "{Alt>}{Shift>}{Tab}{/Shift}{/Alt}" : "{Shift>}{Tab}{/Shift}";

/** Moves focus to the next control, as a keyboard user does. */
export async function pressTab(): Promise<void> {
  await userEvent.keyboard(TAB);
}

/** Moves focus to the previous control, as a keyboard user does. */
export async function pressShiftTab(): Promise<void> {
  await userEvent.keyboard(SHIFT_TAB);
}

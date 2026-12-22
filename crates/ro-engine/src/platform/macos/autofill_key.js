// The focused sign-in field shows WebKit's own AutoFill key, as in Safari.
// Nothing runs until a field takes focus. `signIn` comes from
// autofill_sign_in.js.
const target = (event) => event.composedPath()[0];
addEventListener(
  "focusin",
  (event) => {
    const input = target(event);
    if (globalThis.__zephiumFillingOff) return;
    if (input instanceof HTMLInputElement && signIn(input)) {
      input.autofillButtonType = "credentials";
    }
  },
  true,
);
addEventListener(
  "focusout",
  (event) => {
    const input = target(event);
    if (input instanceof HTMLInputElement) input.autofillButtonType = "none";
  },
  true,
);

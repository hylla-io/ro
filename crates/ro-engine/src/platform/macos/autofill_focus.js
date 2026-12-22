// Tells ro where the focused sign-in field of the top document sits, so ro
// can draw its own "Fill from Passwords" chip beside it. It runs only in the
// AutoFill world: page script can neither read it nor post to its handler.
// A message is "hide", or "show" and the field's box in CSS pixels. It never
// carries a value, a name, an id or an address. `signIn` comes from
// autofill_sign_in.js. Nothing runs until a field takes focus.
//
// A page can focus a field by itself, and that focus is a trusted event too.
// So the chip shows only when focus follows the person's own press on the
// field (or its label) or a Tab key, and only for a field they can see and
// reach: big enough, not transparent or hidden, and not under something else.
// Focus that comes back without a new press, after a fill or an app switch,
// shows nothing.
const handler = globalThis.webkit?.messageHandlers?.roAutofillChip;
if (window === top && handler) {
  // A press or a Tab counts as the move to a field for this long, in ms.
  const INTENT_MS = 1000;
  // A field smaller than this, in CSS pixels, gets no chip.
  const MIN_WIDTH = 24;
  const MIN_HEIGHT = 12;
  let field;
  let intent;
  let sent = "hide";
  let watching = false;
  const post = (body) => {
    if (body === sent) return;
    sent = body;
    handler.postMessage(body);
  };
  const hide = () => {
    field = undefined;
    globalThis.__roChipField = undefined;
    post("hide");
  };
  const focusedNow = () => {
    let active = document.activeElement;
    while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement;
    return active;
  };
  // The field's box when a person can see and reach it, else undefined. A
  // field wholly out of sight still gives its box; ro then shows no chip.
  const reachable = (input) => {
    const box = input.getBoundingClientRect();
    if (box.width < MIN_WIDTH || box.height < MIN_HEIGHT) return undefined;
    if (!input.checkVisibility?.({ opacityProperty: true, visibilityProperty: true })) {
      return undefined;
    }
    const left = Math.max(box.left, 0);
    const right = Math.min(box.right, innerWidth);
    const top = Math.max(box.top, 0);
    const bottom = Math.min(box.bottom, innerHeight);
    if (left < right && top < bottom) {
      // A press at the middle of what shows must reach this very field.
      const root = input.getRootNode();
      const finder = typeof root.elementFromPoint === "function" ? root : document;
      if (finder.elementFromPoint((left + right) / 2, (top + bottom) / 2) !== input) {
        return undefined;
      }
    }
    return box;
  };
  const update = () => {
    const input = field?.deref();
    if (!input) return;
    if (globalThis.__zephiumFillingOff || !input.isConnected || focusedNow() !== input) {
      hide();
      return;
    }
    const box = reachable(input);
    if (!box) {
      post("hide");
      return;
    }
    const at = [box.left, box.top, box.width, box.height].map(Math.round);
    post(["show", ...at].join(" "));
  };
  // While a chip may show, follow the field as the page scrolls or moves it.
  const watch = () => {
    update();
    if (field) {
      requestAnimationFrame(watch);
    } else {
      watching = false;
    }
  };
  const start = (input) => {
    if (!reachable(input)) {
      hide();
      return;
    }
    field = new WeakRef(input);
    globalThis.__roChipField = field;
    update();
    if (!watching) {
      watching = true;
      requestAnimationFrame(watch);
    }
  };
  const eligible = (input) =>
    input instanceof HTMLInputElement && !globalThis.__zephiumFillingOff && signIn(input);
  const chose = (input) => {
    const now = intent;
    intent = undefined;
    if (!now || performance.now() - now.at > INTENT_MS) return false;
    if (now.tab) return true;
    const pressed = now.pressed?.deref();
    return pressed === input || (pressed instanceof Element && pressed.closest("label")?.control === input);
  };
  addEventListener(
    "pointerdown",
    (event) => {
      if (!event.isTrusted) return;
      const pressed = event.composedPath()[0];
      if (!(pressed instanceof Element)) return;
      intent = { pressed: new WeakRef(pressed), at: performance.now() };
      // A press on a sign-in field that already has focus, say one the page
      // focused at load, is the person's choice too.
      if (pressed === focusedNow() && !field && eligible(pressed)) {
        intent = undefined;
        start(pressed);
      }
    },
    true,
  );
  addEventListener(
    "keydown",
    (event) => {
      hide();
      if (event.isTrusted && event.key === "Tab") {
        intent = { tab: true, at: performance.now() };
      }
    },
    true,
  );
  addEventListener(
    "focusin",
    (event) => {
      const input = event.composedPath()[0];
      if (event.isTrusted && chose(input) && eligible(input)) {
        start(input);
      } else {
        hide();
      }
    },
    true,
  );
  for (const type of ["focusout", "blur", "pagehide", "visibilitychange"]) {
    addEventListener(type, hide, true);
  }
}

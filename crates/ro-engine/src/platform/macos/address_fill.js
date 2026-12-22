// The address fill's page side. It runs in the AutoFill world, in the top
// document only: page script can neither read it nor post to its handler.
//
// Three parts:
// 1. A focus reporter, as the passwords chip has: after the person's own
//    press on a field (or its label) or a Tab, it tells ro where a field
//    that could hold a name, address, email or phone sits: "show" and its
//    box in CSS pixels, or "hide". It never says what the field is or holds.
// 2. describe(), which ro calls: a token and the form's fields as
//    descriptions (tag, type, name, id, autocomplete, label, placeholder,
//    whether a person can see and change it, its form, its frame's origin),
//    and the focused field's box. Never a value: no line here reads what a
//    field holds.
// 3. fill(token, plan), which ro calls only after the person picked an
//    address: it writes the planned text into the planned fields of that
//    description, each one still there, visible and editable, while the
//    same field has focus, and sends each the input and change events a
//    person's typing would.
//
// Until the person picks, it adds no global, attribute, class, style,
// element or event to the page, and sends ro nothing but a field's box.
const handler = globalThis.webkit?.messageHandlers?.roAddressFill;
if (window === top && handler) {
  const MAX_FIELDS = 400;
  const MAX_TEXT = 256;
  const MAX_NODES = 20000;
  // A press or a Tab counts as the move to a field for this long, in ms.
  const INTENT_MS = 1000;
  const MIN_WIDTH = 24;
  const MIN_HEIGHT = 12;
  // Input types an address may go into.
  const TYPES = new Set(["", "text", "email", "tel", "number"]);
  let serial = 0;
  // { token, field, fields } after describe(), until fill() or a new one.
  let described;
  let watched;
  let intent;
  let sent = "hide";
  let watching = false;
  const text = (value) =>
    typeof value === "string" ? value.replace(/\s+/g, " ").trim().slice(0, MAX_TEXT) : "";
  const attribute = (element, name) => text(element.getAttribute(name));
  const isControl = (element) =>
    element instanceof HTMLInputElement ||
    element instanceof HTMLSelectElement ||
    element instanceof HTMLTextAreaElement;
  const addressLike = (element) =>
    element instanceof HTMLSelectElement ||
    element instanceof HTMLTextAreaElement ||
    (element instanceof HTMLInputElement && TYPES.has(element.type));
  const focusedNow = () => {
    let active = document.activeElement;
    while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement;
    return active;
  };
  const controls = () => {
    const found = [];
    let seen = 0;
    const walk = (root) => {
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        if (++seen > MAX_NODES || found.length >= MAX_FIELDS) return;
        if (isControl(node)) found.push(node);
        if (node.shadowRoot) walk(node.shadowRoot);
      }
    };
    walk(document);
    return found;
  };
  const labelOf = (element) => {
    const label = element.labels?.[0];
    if (label) return text(label.textContent);
    const named = attribute(element, "aria-label");
    if (named) return named;
    const by = element.getAttribute("aria-labelledby");
    if (!by) return "";
    const root = element.getRootNode();
    return text(
      by
        .split(/\s+/)
        .map((id) => root.getElementById?.(id)?.textContent ?? "")
        .join(" "),
    );
  };
  // A person can see it and reach it. Honeypots hide in every one of these.
  const visible = (element) => {
    if (!element.checkVisibility?.({ opacityProperty: true, visibilityProperty: true })) {
      return false;
    }
    const box = element.getBoundingClientRect();
    if (box.width < 4 || box.height < 4) return false;
    if (box.right + scrollX <= 0 || box.bottom + scrollY <= 0) return false;
    if (element.tabIndex < 0 || element.closest('[aria-hidden="true"], [inert]')) return false;
    return true;
  };
  const editable = (element) => !element.disabled && !element.readOnly;
  const describeAll = (list) => {
    const forms = [];
    return list.map((element) => {
      let form = null;
      if (element.form) {
        form = forms.indexOf(element.form);
        if (form < 0) form = forms.push(element.form) - 1;
      }
      return {
        tag: element.localName,
        type: element instanceof HTMLInputElement ? element.type : "",
        name: attribute(element, "name"),
        id: attribute(element, "id"),
        autocomplete: attribute(element, "autocomplete"),
        label: labelOf(element),
        placeholder: attribute(element, "placeholder"),
        visible: visible(element),
        editable: editable(element),
        inSearch: element.closest('search, [role="search" i]') !== null,
        form,
        frameOrigin: location.origin,
      };
    });
  };
  const describe = () => {
    described = undefined;
    const field = focusedNow();
    if (!isControl(field)) return "";
    const list = controls();
    const focused = list.indexOf(field);
    if (focused < 0) return "";
    const token = ++serial;
    described = {
      token,
      field: new WeakRef(field),
      fields: list.map((element) => new WeakRef(element)),
    };
    const box = field.getBoundingClientRect();
    const form = {
      origin: location.origin,
      focused,
      fields: describeAll(list),
      box: [box.left, box.top, box.width, box.height].map(Math.round),
    };
    return token + " " + JSON.stringify(form);
  };
  const same = (option, wanted) =>
    wanted.includes(option.value.trim().toLowerCase()) ||
    wanted.includes(option.label.trim().toLowerCase());
  // Writes one planned text; false when the field cannot take it.
  const write = (target, entry) => {
    if (target instanceof HTMLSelectElement) {
      const wanted = [entry.text, ...(entry.choices ?? [])].map((choice) =>
        String(choice).trim().toLowerCase(),
      );
      const at = Array.prototype.findIndex.call(target.options, (option) => same(option, wanted));
      if (at < 0) return false;
      target.selectedIndex = at;
      return true;
    }
    if (target instanceof HTMLInputElement) {
      if (!TYPES.has(target.type)) return false;
      if (target.type === "number" && !/^\d+$/.test(entry.text)) return false;
    }
    if (target.maxLength > 0 && entry.text.length > target.maxLength) return false;
    target.value = entry.text;
    return true;
  };
  const fill = (token, plan) => {
    const now = described;
    described = undefined;
    if (!now || now.token !== token || !Array.isArray(plan)) return 0;
    const field = now.field.deref();
    if (!field?.isConnected || focusedNow() !== field || !visible(field)) return 0;
    let count = 0;
    for (const entry of plan) {
      if (typeof entry?.text !== "string") continue;
      const target = now.fields[entry.field]?.deref();
      if (!isControl(target) || !target.isConnected) continue;
      if (!visible(target) || !editable(target)) continue;
      if (!write(target, entry)) continue;
      // Marks the field filled the way Safari's AutoFill does; only the
      // AutoFill world has this.
      if ("autofilled" in target) target.autofilled = true;
      target.dispatchEvent(
        new InputEvent("input", {
          bubbles: true,
          composed: true,
          inputType: "insertReplacementText",
        }),
      );
      target.dispatchEvent(new Event("change", { bubbles: true }));
      count += 1;
    }
    return count;
  };

  // The focus reporter.
  const post = (body) => {
    if (body === sent) return;
    sent = body;
    handler.postMessage(body);
  };
  const hide = () => {
    watched = undefined;
    post("hide");
  };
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
      const root = input.getRootNode();
      const finder = typeof root.elementFromPoint === "function" ? root : document;
      if (finder.elementFromPoint((left + right) / 2, (top + bottom) / 2) !== input) {
        return undefined;
      }
    }
    return box;
  };
  const update = () => {
    const input = watched?.deref();
    if (!input) return;
    if (!input.isConnected || focusedNow() !== input) {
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
  const follow = () => {
    update();
    if (watched) {
      requestAnimationFrame(follow);
    } else {
      watching = false;
    }
  };
  const start = (input) => {
    if (!reachable(input)) {
      hide();
      return;
    }
    watched = new WeakRef(input);
    update();
    if (!watching) {
      watching = true;
      requestAnimationFrame(follow);
    }
  };
  const chose = (input) => {
    const now = intent;
    intent = undefined;
    if (!now || performance.now() - now.at > INTENT_MS) return false;
    if (now.tab) return true;
    const pressed = now.pressed?.deref();
    return (
      pressed === input ||
      (pressed instanceof Element && pressed.closest("label")?.control === input)
    );
  };
  addEventListener(
    "pointerdown",
    (event) => {
      if (!event.isTrusted) return;
      const pressed = event.composedPath()[0];
      if (!(pressed instanceof Element)) return;
      intent = { pressed: new WeakRef(pressed), at: performance.now() };
      if (pressed === focusedNow() && !watched && addressLike(pressed)) {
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
      if (event.isTrusted && chose(input) && addressLike(input)) {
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
  globalThis.__roAddressFill = Object.freeze({ describe, fill });
}

// The next-field helper's page side. It runs in the AutoFill world, in the
// top document only: page script can neither read it nor post to its handler.
//
// Just after ro opened the Passwords panel on the focused field, ro calls
// describe(). It returns a token and the form's fields as descriptions: tag,
// type, name, id, autocomplete, label, placeholder, whether a person can see
// and change the field, its form, its frame's origin. Never a value: no line
// here reads what a field holds. Then it watches that one field. When text
// arrives there that the person did not type, paste or drop, the panel has
// filled it, and once the page has the keyboard back it tells ro
// "filled <token>". ro may then call jump(token, index): focus moves to that
// field only if the person has not pressed a key, clicked or moved focus
// since, and the field is still there and usable.
//
// It adds no global, attribute, class, style, element or event to the page.
// The one thing a page can see is the focus move, as after a Tab. Nothing
// runs until ro calls describe().
const handler = globalThis.webkit?.messageHandlers?.roAutofillNext;
if (window === top && handler) {
  const MAX_FIELDS = 400;
  const MAX_TEXT = 256;
  // At most this many elements are looked at to find the fields.
  const MAX_NODES = 20000;
  // Input types a fill may cause: the panel inserts the text it was given.
  const FILLS = new Set(["", "insertText", "insertReplacementText"]);
  let serial = 0;
  // { token, field, fields, filled } while one field is watched.
  let armed;
  const text = (value) =>
    typeof value === "string" ? value.replace(/\s+/g, " ").trim().slice(0, MAX_TEXT) : "";
  const attribute = (element, name) => text(element.getAttribute(name));
  const isControl = (element) =>
    element instanceof HTMLInputElement ||
    element instanceof HTMLSelectElement ||
    element instanceof HTMLTextAreaElement;
  const focusedNow = () => {
    let active = document.activeElement;
    while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement;
    return active;
  };
  // Every control of the top document and its open shadow roots, in order.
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
  const disarm = () => {
    armed = undefined;
  };
  const describe = () => {
    disarm();
    const field = focusedNow();
    if (globalThis.__roFillingOff || !isControl(field)) return "";
    const list = controls();
    const focused = list.indexOf(field);
    if (focused < 0) return "";
    const token = ++serial;
    armed = {
      token,
      field: new WeakRef(field),
      fields: list.map((element) => new WeakRef(element)),
      filled: false,
    };
    const form = { origin: location.origin, focused, fields: describeAll(list) };
    return `${token} ${JSON.stringify(form)}`;
  };
  // Said again each time the page gets the keyboard back while the watch
  // lasts: ro acts only once its window has the keyboard.
  const tell = () => {
    if (!armed?.filled || !document.hasFocus()) return;
    handler.postMessage(`filled ${armed.token}`);
  };
  const jump = (token, index) => {
    const now = armed;
    disarm();
    if (!now || now.token !== token || !now.filled) return "no";
    const field = now.field.deref();
    if (!field?.isConnected || focusedNow() !== field) return "no";
    const target = now.fields[index]?.deref();
    if (!isControl(target) || target === field || !target.isConnected) return "no";
    if (!visible(target) || !editable(target)) return "no";
    target.focus();
    return focusedNow() === target ? "yes" : "no";
  };
  // Anything the person does stops the watch: a key (Escape too), a press,
  // a paste, a drop, typing through an input method, or focus elsewhere.
  for (const type of ["keydown", "pointerdown", "paste", "drop", "cut", "compositionstart"]) {
    addEventListener(type, (event) => event.isTrusted && disarm(), true);
  }
  addEventListener("pagehide", disarm, true);
  addEventListener(
    "focusin",
    (event) => {
      if (!armed) return;
      if (event.composedPath()[0] !== armed.field.deref()) disarm();
      else tell();
    },
    true,
  );
  addEventListener("focus", tell, true);
  addEventListener(
    "input",
    (event) => {
      if (!armed || armed.filled || !event.isTrusted) return;
      if (event.composedPath()[0] !== armed.field.deref()) return;
      if (!FILLS.has(event.inputType ?? "")) {
        disarm();
        return;
      }
      armed.filled = true;
      tell();
    },
    true,
  );
  globalThis.__roAutofillNext = Object.freeze({ describe, jump });
}

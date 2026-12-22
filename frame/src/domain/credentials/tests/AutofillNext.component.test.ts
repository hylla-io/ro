import { afterEach, expect, inject, test } from "vitest";
import { userEvent } from "vitest/browser";

declare module "vitest" {
  export interface ProvidedContext {
    autofillNextSource: string;
  }
}

// The next-field helper's page side (crates/ro-engine/src/platform/macos/
// autofill_next.js) on a real page in WebKit. In ro it runs in the AutoFill
// content world, which a browser test cannot make: here it runs in the
// page's own realm, with its globals kept in a stand-in world object. So
// this shows what the page could see even without that wall: no global, no
// attribute, no element, no event, and no read of any value, until the one
// focus move ro asks for.

type Api = { describe(): string; jump(token: number, index: number): string };
type Described = {
  origin: string;
  focused: number;
  fields: {
    tag: string;
    type: string;
    name: string;
    label: string;
    visible: boolean;
    editable: boolean;
    inSearch: boolean;
    form: number | null;
    frameOrigin: string;
  }[];
};
type PageWindow = Window &
  typeof globalThis & { __seen: string[]; __reads: number; __mutations: number };

let frame: HTMLIFrameElement | undefined;
afterEach(() => {
  frame?.remove();
  frame = undefined;
});

const LOGIN = `
  <form role="search"><input name="q" placeholder="Search"></form>
  <form>
    <label>Email <input type="email" name="email" value="person@example.com"></label>
    <input type="text" name="website" value="trap" style="position:absolute;left:-9999px" tabindex="-1">
    <label>Password <input type="password" name="password" value="hunter2"></label>
    <button>Sign in</button>
  </form>
  <input id="elsewhere" name="note">`;

// What the page itself watches: its own globals, every event it can hear,
// every change to its document, and every read of a field's value.
const WATCH = `<script>
  window.__seen = [];
  window.__reads = 0;
  window.__mutations = 0;
  for (const type of ["keydown", "keyup", "beforeinput", "input", "change", "focus", "blur",
    "focusin", "focusout", "pointerdown", "click", "submit", "message", "select"]) {
    addEventListener(type, (event) => {
      const target = event.target;
      window.__seen.push(type + ":" + (target.name || target.id || target.nodeName || "window"));
    }, true);
  }
  const own = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
  Object.defineProperty(HTMLInputElement.prototype, "value", {
    configurable: true,
    get() { window.__reads += 1; return own.get.call(this); },
    set(value) { own.set.call(this, value); },
  });
  new MutationObserver((records) => { window.__mutations += records.length; })
    .observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
</script>`;

async function fixture(body = LOGIN) {
  frame = document.createElement("iframe");
  frame.style.width = "800px";
  frame.style.height = "600px";
  const loaded = new Promise((resolve) => frame!.addEventListener("load", resolve, { once: true }));
  frame.srcdoc = `<!doctype html><html><body>${body}${WATCH}</body></html>`;
  document.body.append(frame);
  await loaded;
  const win = frame.contentWindow as PageWindow;
  const doc = win.document;
  const globals = Object.getOwnPropertyNames(win).sort();
  const posted: string[] = [];
  const world: Record<string, unknown> = {
    webkit: {
      messageHandlers: { roAutofillNext: { postMessage: (body: string) => posted.push(body) } },
    },
  };
  // `top` is the page itself: in ro the script runs in the top document.
  new win.Function("globalThis", "top", inject("autofillNextSource"))(world, win);
  const api = world.__roAutofillNext as Api;
  const field = (name: string) => doc.querySelector<HTMLInputElement>(`[name="${name}"]`)!;
  const settle = () => new Promise((resolve) => win.requestAnimationFrame(() => resolve(null)));
  const quiet = async () => {
    await settle();
    win.__seen.length = 0;
    win.__mutations = 0;
  };
  // What the Passwords panel does: it inserts text into the focused field,
  // with no key press before it.
  const panelFills = (text: string) => doc.execCommand("insertText", false, text);
  return { win, doc, api, posted, globals, field, settle, quiet, panelFills };
}

function parse(report: string): { token: number; form: Described } {
  const space = report.indexOf(" ");
  return { token: Number(report.slice(0, space)), form: JSON.parse(report.slice(space + 1)) };
}

test("the description names each field and holds no value", async () => {
  const { win, api, field, globals, quiet, settle } = await fixture();
  field("email").focus();
  await quiet();
  const report = api.describe();
  await settle();
  expect(report).not.toContain("person@example.com");
  expect(report).not.toContain("hunter2");
  expect(report).not.toContain("trap");
  const { token, form } = parse(report);
  expect(token).toBe(1);
  expect(form.origin).toBe(win.location.origin);
  expect(form.fields.map((f) => [f.name, f.type, f.form, f.inSearch, f.visible])).toEqual([
    ["q", "text", 0, true, true],
    ["email", "email", 1, false, true],
    ["website", "text", 1, false, false],
    ["password", "password", 1, false, true],
    ["note", "text", null, false, true],
  ]);
  expect(form.fields[1]?.label).toBe("Email");
  expect(form.focused).toBe(1);
  expect(form.fields.every((f) => f.frameOrigin === win.location.origin && f.editable)).toBe(true);
  // The page saw nothing: no event, no change, no read, no new global.
  expect(win.__seen).toEqual([]);
  expect(win.__mutations).toBe(0);
  expect(win.__reads).toBe(0);
  expect(Object.getOwnPropertyNames(win).sort()).toEqual(globals);
});

test("after the panel fills the field, focus moves once to the field ro names", async () => {
  const { win, doc, api, posted, field, globals, quiet, settle, panelFills } = await fixture();
  field("email").focus();
  await quiet();
  const { token } = parse(api.describe());
  expect(panelFills("person@example.com")).toBe(true);
  expect(posted).toEqual([`filled ${token}`]);
  // The fill itself is what the page sees of a fill; the helper adds nothing.
  expect(win.__seen).toEqual(["beforeinput:email", "input:email"]);
  win.__seen.length = 0;
  expect(api.jump(token, 3)).toBe("yes");
  expect(doc.activeElement).toBe(field("password"));
  expect([...win.__seen].sort()).toEqual(
    ["blur:email", "focus:password", "focusin:password", "focusout:email"].sort(),
  );
  // Once only.
  expect(api.jump(token, 3)).toBe("no");
  expect(posted).toHaveLength(1);
  await settle();
  expect(win.__reads).toBe(0);
  expect(win.__mutations).toBe(0);
  expect(Object.getOwnPropertyNames(win).sort()).toEqual(globals);
  expect(doc.querySelector("form:not([role])")).not.toBeNull();
});

test("a key, Escape included, or focus elsewhere ends the watch: no message, no move", async () => {
  for (const act of ["typed", "escape", "focus"] as const) {
    const { doc, api, posted, field, quiet, panelFills } = await fixture();
    field("email").focus();
    await quiet();
    const { token } = parse(api.describe());
    if (act === "typed") await userEvent.keyboard("p");
    if (act === "escape") await userEvent.keyboard("{Escape}");
    if (act === "focus") {
      field("note").focus();
      field("email").focus();
    }
    panelFills("person@example.com");
    expect(posted, act).toEqual([]);
    expect(api.jump(token, 3), act).toBe("no");
    expect(doc.activeElement, act).toBe(field("email"));
    frame?.remove();
  }
});

test("a field that went away, hid or turned read-only is never focused", async () => {
  for (const change of ["hidden", "readonly", "removed", "wrong token"] as const) {
    const { doc, api, field, quiet, panelFills } = await fixture();
    field("email").focus();
    await quiet();
    const { token } = parse(api.describe());
    panelFills("person@example.com");
    const password = field("password");
    if (change === "hidden") password.style.display = "none";
    if (change === "readonly") password.readOnly = true;
    if (change === "removed") password.remove();
    expect(api.jump(change === "wrong token" ? token + 1 : token, 3), change).toBe("no");
    expect(doc.activeElement, change).toBe(field("email"));
    frame?.remove();
  }
});

test("nothing is described when no field has focus", async () => {
  const { api, posted, panelFills } = await fixture();
  expect(api.describe()).toBe("");
  panelFills("x");
  expect(posted).toEqual([]);
});

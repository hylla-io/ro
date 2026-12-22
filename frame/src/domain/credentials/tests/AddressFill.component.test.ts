import { afterEach, expect, inject, test } from "vitest";
import { userEvent } from "vitest/browser";

declare module "vitest" {
  export interface ProvidedContext {
    addressFillSource: string;
  }
}

// The address fill's page side (crates/ro-engine/src/platform/macos/
// address_fill.js) on a real page in WebKit. In ro it runs in the AutoFill
// content world, which a browser test cannot make: here it runs in the
// page's own realm, with its globals kept in a stand-in world object. So
// this shows what a page could see even without that wall: before the
// person picks an address, no global, attribute, element, event or read of
// any value; after the pick, only the text and an input and a change event
// on each visible field ro planned, and never on a hidden one.

type Api = { describe(): string; fill(token: number, plan: unknown): number };
type Described = {
  origin: string;
  focused: number;
  box: number[];
  fields: { name: string; visible: boolean; editable: boolean; form: number | null }[];
};
type PageWindow = Window &
  typeof globalThis & { __seen: string[]; __reads: number; __mutations: number };

let frame: HTMLIFrameElement | undefined;
afterEach(() => {
  frame?.remove();
  frame = undefined;
});

const CHECKOUT = `
  <form role="search"><input name="q" placeholder="Search"></form>
  <form>
    <label>First name <input name="given" autocomplete="given-name"></label>
    <label>Last name <input name="family" autocomplete="family-name"></label>
    <label>Address <input name="line1" autocomplete="address-line1"></label>
    <input name="address" autocomplete="street-address" style="position:absolute;left:-9999px" tabindex="-1">
    <input name="email2" type="email" autocomplete="email" style="opacity:0">
    <input name="hiddenphone" type="hidden" autocomplete="tel">
    <label>City <input name="city" autocomplete="address-level2"></label>
    <label>State <select name="state" autocomplete="address-level1">
      <option value="">Choose</option><option value="CA">California</option><option value="OR">Oregon</option>
    </select></label>
    <label>ZIP <input name="zip" autocomplete="postal-code" maxlength="5"></label>
    <label>Country <select name="country" autocomplete="country">
      <option value="SE">Sweden</option><option value="USA">United States</option>
    </select></label>
    <label>Phone <input name="phone" type="tel" autocomplete="tel"></label>
    <label>Locked <input name="locked" autocomplete="organization" readonly></label>
    <button>Pay</button>
  </form>
  <iframe name="ads" srcdoc="<input name=inner autocomplete=postal-code>"></iframe>`;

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
  for (const proto of [HTMLInputElement.prototype, HTMLSelectElement.prototype]) {
    const own = Object.getOwnPropertyDescriptor(proto, "value");
    Object.defineProperty(proto, "value", {
      configurable: true,
      get() { window.__reads += 1; return own.get.call(this); },
      set(value) { own.set.call(this, value); },
    });
  }
  new MutationObserver((records) => { window.__mutations += records.length; })
    .observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
</${"script"}>`;

// Reads a field's value without the page's own getter, so the test's reads
// are not counted as the script's.
const valueOf = (element: HTMLInputElement | HTMLSelectElement) =>
  element instanceof element.ownerDocument.defaultView!.HTMLSelectElement
    ? Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")!.get!.call(element)
    : Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.get!.call(element);

async function fixture(body = CHECKOUT) {
  frame = document.createElement("iframe");
  frame.style.width = "900px";
  frame.style.height = "900px";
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
      messageHandlers: { roAddressFill: { postMessage: (body: string) => posted.push(body) } },
    },
  };
  // `top` is the page itself: in ro the script runs in the top document.
  new win.Function("globalThis", "top", inject("addressFillSource"))(world, win);
  const api = world.__roAddressFill as Api;
  const field = <T extends HTMLElement = HTMLInputElement>(name: string) =>
    doc.querySelector<T>(`[name="${name}"]`)!;
  const settle = () => new Promise((resolve) => win.requestAnimationFrame(() => resolve(null)));
  const quiet = async () => {
    await settle();
    win.__seen.length = 0;
    win.__mutations = 0;
  };
  return { win, doc, api, posted, globals, field, settle, quiet };
}

function parse(report: string): { token: number; form: Described } {
  const space = report.indexOf(" ");
  return { token: Number(report.slice(0, space)), form: JSON.parse(report.slice(space + 1)) };
}

const at = (form: Described, name: string) => form.fields.findIndex((f) => f.name === name);

test("before a pick the page sees nothing: no event, change, read or global", async () => {
  const { win, api, field, globals, quiet, settle } = await fixture();
  field("city").focus();
  await quiet();
  const report = api.describe();
  await settle();
  const { token, form } = parse(report);
  expect(token).toBe(1);
  expect(form.origin).toBe(win.location.origin);
  expect(form.focused).toBe(at(form, "city"));
  expect(form.box).toHaveLength(4);
  // Each field is named; hidden ones are said to be hidden; the other
  // frame's field is not in the top document's description at all.
  const visible = Object.fromEntries(form.fields.map((f) => [f.name, f.visible]));
  expect(visible).toMatchObject({
    given: true,
    address: false,
    email2: false,
    hiddenphone: false,
    city: true,
  });
  expect(form.fields.some((f) => f.name === "inner")).toBe(false);
  expect(win.__seen).toEqual([]);
  expect(win.__mutations).toBe(0);
  expect(win.__reads).toBe(0);
  expect(Object.getOwnPropertyNames(win).sort()).toEqual(globals);
});

test("a pick fills only the planned visible fields, each with input then change", async () => {
  const { win, doc, api, field, globals, quiet, settle } = await fixture();
  field("city").focus();
  await quiet();
  const { token, form } = parse(api.describe());
  // What ro_core::addresses::plan would give, plus the hidden and locked
  // fields, which it never names: the page side refuses them too.
  const plan = [
    { field: at(form, "given"), text: "Ada" },
    { field: at(form, "family"), text: "Lovelace" },
    { field: at(form, "line1"), text: "12 Analytical Way" },
    { field: at(form, "address"), text: "12 Analytical Way" },
    { field: at(form, "email2"), text: "ada@example.com" },
    { field: at(form, "hiddenphone"), text: "+1 503 555 0100" },
    { field: at(form, "city"), text: "Portland" },
    { field: at(form, "state"), text: "Oregon", choices: ["OR"] },
    { field: at(form, "zip"), text: "97201" },
    { field: at(form, "country"), text: "US", choices: ["USA", "United States"] },
    { field: at(form, "phone"), text: "+1 503 555 0100" },
    { field: at(form, "locked"), text: "Analytical Engines" },
  ];
  expect(api.fill(token, plan)).toBe(8);
  const filled = ["given", "family", "line1", "city", "state", "zip", "country", "phone"];
  expect(win.__seen).toEqual(filled.flatMap((name) => [`input:${name}`, `change:${name}`]));
  expect(valueOf(field("given"))).toBe("Ada");
  expect(valueOf(field("line1"))).toBe("12 Analytical Way");
  expect(valueOf(field<HTMLSelectElement>("state"))).toBe("OR");
  expect(valueOf(field<HTMLSelectElement>("country"))).toBe("USA");
  expect(valueOf(field("phone"))).toBe("+1 503 555 0100");
  for (const trap of ["address", "email2", "hiddenphone", "locked"]) {
    expect(valueOf(field(trap)), trap).toBe("");
  }
  const inner = (doc.querySelector("iframe") as HTMLIFrameElement).contentDocument!;
  expect(valueOf(inner.querySelector("input")!)).toBe("");
  // Focus stays where the person left it, and the script read nothing.
  expect(doc.activeElement).toBe(field("city"));
  await settle();
  expect(win.__reads).toBe(0);
  expect(Object.getOwnPropertyNames(win).sort()).toEqual(globals);
  // Once only: the same token fills nothing again.
  win.__seen.length = 0;
  expect(api.fill(token, plan)).toBe(0);
  expect(win.__seen).toEqual([]);
});

test("a stale token, a focus that moved, or a field that hid fills nothing", async () => {
  for (const change of ["token", "focus", "hidden", "removed"] as const) {
    const { win, api, field, quiet } = await fixture();
    field("city").focus();
    await quiet();
    const { token, form } = parse(api.describe());
    if (change === "focus") field("given").focus();
    if (change === "hidden") field("city").style.visibility = "hidden";
    if (change === "removed") field("given").remove();
    win.__seen.length = 0;
    const plan = [{ field: at(form, "given"), text: "Ada" }];
    if (change === "hidden") plan.push({ field: at(form, "city"), text: "Portland" });
    const count = api.fill(change === "token" ? token + 1 : token, plan);
    // A focused field that hid fills nothing, not even the fields beside it.
    expect(count, change).toBe(0);
    expect(win.__seen, change).toEqual([]);
    frame?.remove();
  }
});

test("a text too long for its field, or not a number for a number field, is left out", async () => {
  const { win, api, field, quiet } = await fixture(`<form>
    <label>ZIP <input name="zip" autocomplete="postal-code" maxlength="5"></label>
    <label>House <input name="house" type="number"></label>
    <label>City <input name="city" autocomplete="address-level2"></label>
  </form>`);
  field("city").focus();
  await quiet();
  const { token } = parse(api.describe());
  const plan = [
    { field: 0, text: "SW1A 1AA" },
    { field: 1, text: "12b" },
    { field: 2, text: "London" },
  ];
  expect(api.fill(token, plan)).toBe(1);
  expect(win.__seen).toEqual(["input:city", "change:city"]);
  expect(valueOf(field("zip"))).toBe("");
});

// A browser test can press only in the test's own document, so this one
// runs the page side there: its listeners stay until the file ends.
test("the reporter speaks after the person's own press, and only gives a box", async () => {
  const box = document.createElement("div");
  box.innerHTML = `<form>
    <label>First name <input name="given" autocomplete="given-name"></label>
    <label>City <input name="city" autocomplete="address-level2"></label>
  </form>`;
  document.body.append(box);
  const posted: string[] = [];
  const world: Record<string, unknown> = {
    webkit: {
      messageHandlers: { roAddressFill: { postMessage: (body: string) => posted.push(body) } },
    },
  };
  new Function("globalThis", "top", inject("addressFillSource"))(world, window);
  const api = world.__roAddressFill as Api;
  const field = (name: string) => box.querySelector<HTMLInputElement>(`[name="${name}"]`)!;
  const settle = () => new Promise((resolve) => requestAnimationFrame(() => resolve(null)));
  try {
    // A page focusing a field by itself shows nothing.
    field("given").focus();
    await settle();
    expect(posted).toEqual([]);
    field("given").blur();
    await userEvent.click(field("city"));
    await settle();
    expect(posted.at(-1)).toMatch(/^show -?\d+ -?\d+ \d+ \d+$/);
    for (const body of posted) {
      expect(body).toMatch(/^(hide|show -?\d+ -?\d+ \d+ \d+)$/);
    }
    // A key hides it.
    await userEvent.keyboard("P");
    expect(posted.at(-1)).toBe("hide");
    // Nothing is described when no field has focus.
    field("city").blur();
    expect(api.describe()).toBe("");
  } finally {
    box.remove();
  }
});

// The AutoFill chip's focus reporter on a small fake page, outside any
// browser. It runs the very script ro adds to the top document:
// autofill_sign_in.js and autofill_focus.js, joined as autofill.rs joins them.
// What it cannot show: real WebKit focus order, layout and hit testing.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import test from 'node:test';

const dir = new URL('../crates/zephium-engine/src/platform/macos/', import.meta.url);
const read = (name) => readFileSync(new URL(name, dir), 'utf8');
const source = `(() => {\nconst signIn = ${read('autofill_sign_in.js')};\n${read('autofill_focus.js')}})();\n`;

function page({ inFrame = false } = {}) {
  const posted = [];
  const listeners = new Map();
  const frames = [];
  let clock = 1000;
  class Element {
    constructor(localName) {
      this.localName = localName;
      this.isConnected = true;
      this.parent = null;
    }
    getRootNode() { return document; }
    closest(name) {
      for (let node = this; node; node = node.parent) if (node.localName === name) return node;
      return null;
    }
  }
  class HTMLInputElement extends Element {
    constructor(type, box = { left: 100, top: 50, width: 200, height: 30 }) {
      super('input');
      this.type = type;
      this.autocomplete = '';
      this.name = '';
      this.id = '';
      this.form = null;
      this.box = box;
      this.visible = true;
    }
    getBoundingClientRect() {
      const { left, top, width, height } = this.box;
      return { left, top, width, height, right: left + width, bottom: top + height };
    }
    checkVisibility() { return this.visible; }
  }
  const password = new HTMLInputElement('password');
  const document = {
    activeElement: null,
    covered: null,
    elementFromPoint(x, y) {
      if (this.covered) return this.covered;
      const all = [password, ...extra];
      return all.find((input) => {
        const box = input.getBoundingClientRect();
        return x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
      }) ?? null;
    },
    querySelector: (selector) => (selector === 'input[type="password"]' ? password : null),
  };
  const extra = [];
  const sandbox = {
    Element,
    HTMLInputElement,
    WeakRef,
    document,
    innerWidth: 1200,
    innerHeight: 800,
    performance: { now: () => clock },
    requestAnimationFrame: (callback) => frames.push(callback),
    addEventListener: (type, listener) => {
      if (!listeners.has(type)) listeners.set(type, []);
      listeners.get(type).push(listener);
    },
    webkit: { messageHandlers: { roAutofillChip: { postMessage: (body) => posted.push(body) } } },
  };
  sandbox.window = sandbox;
  sandbox.top = inFrame ? {} : sandbox;
  runInNewContext(source, sandbox);
  const fire = (type, target, { isTrusted = true, key } = {}) => {
    for (const listener of listeners.get(type) ?? []) {
      listener({ type, isTrusted, key, composedPath: () => [target] });
    }
  };
  const focus = (target, options) => {
    const before = document.activeElement;
    if (before) {
      fire('focusout', before, options);
      fire('blur', before, options);
    }
    document.activeElement = target;
    fire('focusin', target, options);
  };
  const press = (target, into = target) => {
    fire('pointerdown', target);
    if (document.activeElement !== into) focus(into);
  };
  const frame = () => {
    const now = frames.splice(0);
    for (const callback of now) callback();
  };
  const add = (input) => {
    extra.push(input);
    return input;
  };
  return {
    sandbox, document, password, posted, listeners, fire, focus, press, frame, add,
    Element, HTMLInputElement,
    wait: (ms) => { clock += ms; },
    shows: () => posted.filter((body) => body.startsWith('show')),
  };
}

test('a press on a password field shows the chip at the field', () => {
  const p = page();
  p.press(p.password);
  assert.deepEqual(p.posted, ['show 100 50 200 30']);
  assert.equal(p.sandbox.__roChipField.deref(), p.password);
  // Nothing moved: no new message, frame after frame.
  p.frame();
  p.frame();
  assert.deepEqual(p.posted, ['show 100 50 200 30']);
});

test('a page focusing a field by itself shows nothing', () => {
  const p = page();
  // At load, a trusted focus with no press or Tab before it.
  p.focus(p.password);
  p.frame();
  assert.deepEqual(p.shows(), []);
  // A press on the page's own button that moves focus to a field.
  const button = new p.Element('button');
  p.fire('pointerdown', button);
  p.focus(p.password);
  assert.deepEqual(p.shows(), []);
});

test('an untrusted event shows nothing', () => {
  // A made-up press, then a focus the page caused.
  const p = page();
  p.fire('pointerdown', p.password, { isTrusted: false });
  p.focus(p.password);
  assert.deepEqual(p.shows(), []);
  // A real press, then a made-up focus.
  const q = page();
  q.fire('pointerdown', q.password);
  q.document.activeElement = q.password;
  q.fire('focusin', q.password, { isTrusted: false });
  assert.deepEqual(q.shows(), []);
});

test('a field a person cannot see or reach gets no chip', () => {
  for (const hide of [
    (input) => { input.visible = false; },
    (input) => { input.box = { left: 0, top: 0, width: 1, height: 1 }; },
    (input) => { input.box = { left: 100, top: 50, width: 200, height: 8 }; },
    (input, p) => { p.document.covered = new p.Element('div'); },
  ]) {
    const p = page();
    hide(p.password, p);
    p.press(p.password);
    p.frame();
    assert.deepEqual(p.shows(), [], String(hide));
  }
  // A field hidden at the press stays without a chip when it shows later.
  const p = page();
  p.password.visible = false;
  p.press(p.password);
  p.password.visible = true;
  p.frame();
  assert.deepEqual(p.shows(), []);
});

test('focus coming back without a new press shows nothing', () => {
  const p = page();
  p.press(p.password);
  assert.equal(p.shows().length, 1);
  // The Passwords panel or another app takes the keyboard...
  p.fire('blur', p.sandbox);
  assert.equal(p.posted.at(-1), 'hide');
  // ...and gives it back to the same field, as after a fill.
  p.fire('focusin', p.password);
  p.frame();
  assert.equal(p.shows().length, 1);
  assert.equal(p.posted.at(-1), 'hide');
});

test('a Tab shows the chip only when focus follows soon', () => {
  const p = page();
  const user = p.add(new p.HTMLInputElement('email', { left: 100, top: 0, width: 200, height: 30 }));
  p.fire('keydown', user, { key: 'Tab' });
  p.focus(p.password);
  assert.equal(p.shows().length, 1);
  const q = page();
  q.fire('keydown', q.password, { key: 'Tab' });
  q.wait(1500);
  q.focus(q.password);
  assert.deepEqual(q.shows(), []);
  // An untrusted Tab counts for nothing.
  const r = page();
  r.fire('keydown', r.password, { key: 'Tab', isTrusted: false });
  r.focus(r.password);
  assert.deepEqual(r.shows(), []);
});

test('a press on the field\'s label counts as a press on the field', () => {
  const p = page();
  const label = new p.Element('label');
  label.control = p.password;
  const text = new p.Element('span');
  text.parent = label;
  p.fire('pointerdown', text);
  p.focus(p.password);
  assert.equal(p.shows().length, 1);
});

test('a press on a field the page focused at load shows the chip', () => {
  const p = page();
  p.focus(p.password);
  assert.deepEqual(p.shows(), []);
  p.fire('pointerdown', p.password);
  assert.deepEqual(p.shows(), ['show 100 50 200 30']);
});

test('a key press hides the chip and it stays away', () => {
  const p = page();
  p.press(p.password);
  p.fire('keydown', p.password, { key: 'a' });
  p.frame();
  p.frame();
  assert.equal(p.posted.at(-1), 'hide');
  assert.equal(p.shows().length, 1);
});

test('the chip follows its field as the page scrolls, and stays still otherwise', () => {
  const p = page();
  // Focusing a field low on the page scrolls it into view.
  p.password.box = { left: 100, top: 900, width: 200, height: 30 };
  p.press(p.password);
  p.password.box = { left: 100, top: 400.4, width: 200, height: 30 };
  p.frame();
  assert.deepEqual(p.shows(), ['show 100 900 200 30', 'show 100 400 200 30']);
  // A carousel elsewhere scrolls on: the field does not move, nothing is sent.
  for (let i = 0; i < 10; i++) p.frame();
  assert.equal(p.posted.length, 2);
  // A floating label or an error line pushes the field down.
  p.password.box = { left: 100, top: 430, width: 200, height: 30 };
  p.frame();
  assert.equal(p.posted.at(-1), 'show 100 430 200 30');
  // Covered for a moment, then clear again.
  p.document.covered = new p.Element('div');
  p.frame();
  assert.equal(p.posted.at(-1), 'hide');
  p.document.covered = null;
  p.frame();
  assert.equal(p.posted.at(-1), 'show 100 430 200 30');
});

test('the chip goes when the field loses focus, and the watch stops', () => {
  const p = page();
  p.press(p.password);
  p.document.activeElement = null;
  p.frame();
  assert.equal(p.posted.at(-1), 'hide');
  assert.equal(p.sandbox.__roChipField, undefined);
  p.frame();
  p.password.box = { left: 0, top: 0, width: 200, height: 30 };
  p.frame();
  assert.equal(p.posted.at(-1), 'hide');
});

test('no chip for a new password, with filling off, or outside sign-in', () => {
  const p = page();
  p.password.autocomplete = 'new-password';
  p.press(p.password);
  assert.deepEqual(p.shows(), []);
  const q = page();
  q.sandbox.__zephiumFillingOff = true;
  q.press(q.password);
  assert.deepEqual(q.shows(), []);
  const r = page();
  const search = r.add(new r.HTMLInputElement('search'));
  r.document.querySelector = () => null;
  r.press(search);
  assert.deepEqual(r.shows(), []);
  // Filling turned off while the chip shows hides it on the next frame.
  const s = page();
  s.press(s.password);
  s.sandbox.__zephiumFillingOff = true;
  s.frame();
  assert.equal(s.posted.at(-1), 'hide');
});

test('nothing listens inside a frame', () => {
  const p = page({ inFrame: true });
  assert.equal(p.listeners.size, 0);
});

test('a message carries only a word and four whole numbers', () => {
  const p = page();
  p.password.box = { left: 10.25, top: -3.6, width: 199.5, height: 29.9 };
  p.press(p.password);
  for (const body of p.posted) assert.match(body, /^(hide|show -?\d+ -?\d+ \d+ \d+)$/);
});

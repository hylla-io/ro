/* ro.hylla.io: remembers the visitor's light or dark choice, on this device only.
   No dependencies and no network: one localStorage key, "ro-theme", holding
   "light" or "dark". Two modes only. With nothing stored the page follows the
   system. A press switches to the other mode; if that is what the system
   already prefers, the key is removed and the page follows the system again.
   Loaded in <head> without defer, so data-theme is set before first paint. */
(function () {
  'use strict';
  var KEY = 'ro-theme';
  var root = document.documentElement;
  var query = window.matchMedia ? window.matchMedia('(prefers-color-scheme: dark)') : null;

  function system() {
    return query && query.matches ? 'dark' : 'light';
  }

  function stored() {
    try {
      var v = window.localStorage.getItem(KEY);
      return v === 'light' || v === 'dark' ? v : null;
    } catch (e) {
      return null;
    }
  }

  function store(choice) {
    try {
      if (choice === null) window.localStorage.removeItem(KEY);
      else window.localStorage.setItem(KEY, choice);
    } catch (e) { /* storage refused: the choice lasts for this page only */ }
  }

  /* The browser's bar colour: each theme-color meta keeps its own value for
     the system; a stored choice puts that mode's value on both. */
  function tint(choice) {
    var metas = document.querySelectorAll('meta[name="theme-color"]');
    var forced = '';
    metas.forEach(function (m) {
      if (!m.hasAttribute('data-auto')) m.setAttribute('data-auto', m.getAttribute('content'));
      if (choice && (m.getAttribute('media') || '').indexOf(choice) !== -1) forced = m.getAttribute('data-auto');
    });
    metas.forEach(function (m) {
      m.setAttribute('content', !choice || !forced ? m.getAttribute('data-auto') : forced);
    });
  }

  var NAME = { light: 'Light', dark: 'Dark' };
  var OTHER = { light: 'dark', dark: 'light' };

  /* A stored choice equal to the system is the same as none: drop it. */
  function settle() {
    var s = stored();
    if (s !== null && s === system()) {
      store(null);
      s = null;
    }
    return s;
  }

  function apply() {
    var choice = settle();
    var mode = choice || system();
    if (choice) root.setAttribute('data-theme', choice);
    else root.removeAttribute('data-theme');
    tint(choice);
    var label = 'Colour theme: ' + NAME[mode] + '. Switch to ' + NAME[OTHER[mode]];
    document.querySelectorAll('[data-theme-toggle]').forEach(function (b) {
      b.setAttribute('aria-label', label);
      b.setAttribute('title', label);
    });
  }

  apply();
  root.classList.add('has-theme-js');

  function wire() {
    apply();
    document.querySelectorAll('[data-theme-toggle]').forEach(function (b) {
      b.addEventListener('click', function () {
        var next = OTHER[stored() || system()];
        store(next === system() ? null : next);
        apply();
      });
    });
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', wire);
  else wire();

  /* The system changed: follow it. */
  if (query) {
    if (query.addEventListener) query.addEventListener('change', apply);
    else if (query.addListener) query.addListener(apply);
  }

  /* Another tab changed it: follow. */
  window.addEventListener('storage', function (e) {
    if (e.key === KEY || e.key === null) apply();
  });
})();

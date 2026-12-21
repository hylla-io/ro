/* ro.hylla.io: remembers the visitor's light or dark choice, on this device only.
   No dependencies and no network: one localStorage key, "ro-theme", holding
   "light" or "dark". Auto (follow the system) is the default and stores nothing.
   Loaded in <head> without defer, so data-theme is set before first paint. */
(function () {
  'use strict';
  var KEY = 'ro-theme';
  var root = document.documentElement;

  function stored() {
    try {
      var v = window.localStorage.getItem(KEY);
      return v === 'light' || v === 'dark' ? v : 'auto';
    } catch (e) {
      return 'auto';
    }
  }

  function store(choice) {
    try {
      if (choice === 'auto') window.localStorage.removeItem(KEY);
      else window.localStorage.setItem(KEY, choice);
    } catch (e) { /* storage refused: the choice lasts for this page only */ }
  }

  /* The browser's bar colour: each theme-color meta keeps its own value for
     Auto; a forced choice puts that mode's value on both. */
  function tint(choice) {
    var metas = document.querySelectorAll('meta[name="theme-color"]');
    var forced = '';
    metas.forEach(function (m) {
      if (!m.hasAttribute('data-auto')) m.setAttribute('data-auto', m.getAttribute('content'));
      if ((m.getAttribute('media') || '').indexOf(choice) !== -1) forced = m.getAttribute('data-auto');
    });
    metas.forEach(function (m) {
      m.setAttribute('content', choice === 'auto' || !forced ? m.getAttribute('data-auto') : forced);
    });
  }

  var NEXT = { auto: 'light', light: 'dark', dark: 'auto' };
  var NAME = { auto: 'Auto', light: 'Light', dark: 'Dark' };

  function apply(choice) {
    if (choice === 'auto') root.removeAttribute('data-theme');
    else root.setAttribute('data-theme', choice);
    tint(choice);
    var label = 'Colour theme: ' + NAME[choice] + '. Switch to ' + NAME[NEXT[choice]];
    document.querySelectorAll('[data-theme-toggle]').forEach(function (b) {
      b.setAttribute('aria-label', label);
      b.setAttribute('title', label);
    });
  }

  apply(stored());
  root.classList.add('has-theme-js');

  function wire() {
    apply(stored());
    document.querySelectorAll('[data-theme-toggle]').forEach(function (b) {
      b.addEventListener('click', function () {
        var choice = NEXT[stored()];
        store(choice);
        apply(choice);
      });
    });
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', wire);
  else wire();

  /* Another tab changed it: follow. */
  window.addEventListener('storage', function (e) {
    if (e.key === KEY || e.key === null) apply(stored());
  });
})();

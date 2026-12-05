// The home page's download boxes: name the visitor's system on the button,
// open its tab, and copy the install line.
(function () {
  var p = (navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || navigator.userAgent;
  var os = /mac|iphone|ipad/i.test(p) ? 'macos' : /win/i.test(p) ? 'windows' : /linux|x11|cros/i.test(p) ? 'linux' : null;
  var names = { linux: 'Linux', macos: 'macOS', windows: 'Windows' };

  document.querySelectorAll('[data-tp-os]').forEach(function (box) {
    var button = box.querySelector('[data-tp-download]');
    var tabs = box.querySelectorAll('[data-tab]');
    var panes = box.querySelectorAll('[data-pane]');
    function show(name) {
      tabs.forEach(function (t) { t.setAttribute('aria-selected', String(t.dataset.tab === name)); });
      panes.forEach(function (c) { c.hidden = c.dataset.pane !== name; });
    }
    tabs.forEach(function (t) { t.addEventListener('click', function () { show(t.dataset.tab); }); });
    if (os) {
      show(os);
      // macOS and Windows get the installer itself; Linux gets the
      // download page, with the one-line install under the button.
      button.textContent = (os === 'linux' ? 'Install on ' : 'Download for ') + names[os];
      button.href = button.dataset[os];
    }
    var copy = box.querySelector('.tp-copy');
    copy.addEventListener('click', function () {
      var shown = box.querySelector('[data-pane]:not([hidden])');
      navigator.clipboard.writeText(shown.textContent.trim()).then(function () {
        copy.textContent = 'Copied';
        setTimeout(function () { copy.textContent = 'Copy'; }, 1500);
      });
    });
  });
})();

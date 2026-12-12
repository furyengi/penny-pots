// Starts the screens. In the app it first asks for a downloaded screen update
// (see app/src-tauri/src/updates.rs) and runs that instead of the built-in
// app.js and style.css. In the browser preview it just loads app.js.
//
// Contract with app.js (keep it in every update): set
// `window.__pennyReady = true` once the first screen has drawn.
"use strict";
(function () {
  const T = window.__TAURI__;
  const invoke = (cmd, args) => T.core.invoke(cmd, args || {});

  const U = (window.PennyUpdates = {
    available: !!T, // updates only work in the installed app
    version: 0, // version of the screens running; 0 = built in
    builtin: 0,
    pending: 0, // a downloaded update waiting for the next start
    async check() {
      const r = await invoke("ui_check");
      if (r.updated) U.pending = r.version;
      return r;
    },
  });

  function loadScript(src) {
    const s = document.createElement("script");
    s.src = src;
    document.body.appendChild(s);
  }

  function toast(msg) {
    const t = document.getElementById("toast");
    if (!t) return;
    t.textContent = msg;
    t.className = "toast";
    setTimeout(() => t.classList.add("hidden"), 3200);
  }

  function blobUrl(text, type) {
    return URL.createObjectURL(new Blob([text], { type }));
  }

  // Swap in the downloaded screens: page structure, styles, then the script.
  function runUpdate(b) {
    const doc = new DOMParser().parseFromString(b.files["index.html"], "text/html");
    doc.querySelectorAll("script").forEach((s) => s.remove());
    document.body.innerHTML = doc.body.innerHTML;
    const link = document.querySelector('link[rel="stylesheet"]');
    link.href = blobUrl(b.files["style.css"], "text/css");
    loadScript(blobUrl(b.files["app.js"], "text/javascript"));
  }

  // On trial, the update must draw its first screen within 8 seconds, or the
  // app goes back to the built-in screens.
  function watch(version, trial) {
    if (!trial) return;
    const started = Date.now();
    const timer = setInterval(() => {
      if (window.__pennyReady) {
        clearInterval(timer);
        invoke("ui_report", { version, ok: true });
      } else if (Date.now() - started > 8000) {
        clearInterval(timer);
        invoke("ui_report", { version, ok: false }).finally(() => location.reload());
      }
    }, 250);
  }

  // Look for newer screens a few seconds after start, quietly.
  function checkLater() {
    setTimeout(async () => {
      try {
        const r = await U.check();
        if (r.updated) toast("An update is ready. It loads the next time you open the app.");
      } catch (_) {
        /* offline or nothing published: try again next start */
      }
    }, 4000);
  }

  if (!T) return loadScript("app.js");

  invoke("ui_bundle")
    .then((r) => {
      U.builtin = r.builtin || 0;
      if (r.update) {
        U.version = r.update.version;
        runUpdate(r.update);
        watch(r.update.version, r.trial);
      } else {
        loadScript("app.js");
        if (r.rolled_back) setTimeout(() => toast("The last update didn't start, so the app went back to its built-in screens."), 1500);
      }
      checkLater();
    })
    .catch(() => loadScript("app.js"));
})();

// CW Inject by W1VE - window logic.
// Tabs are handled by the small inline script in index.html, so they keep
// working even if the Tauri bridge is not ready yet.

(function () {
  "use strict";

  var T = window.__TAURI__ || {};
  var core = T.core || {};
  var internals = window.__TAURI_INTERNALS__ || {};

  var invoke = core.invoke
    ? core.invoke.bind(core)
    : internals.invoke
    ? internals.invoke.bind(internals)
    : null;

  function listen(event, handler) {
    if (T.event && T.event.listen) return T.event.listen(event, handler);
    if (internals.invoke && internals.transformCallback) {
      var id = internals.transformCallback(function (e) {
        handler({ payload: e.payload });
      });
      return internals.invoke("plugin:event|listen", {
        event: event,
        target: { kind: "Any" },
        handler: id,
      });
    }
    return Promise.resolve(function () {});
  }

  var $ = function (id) {
    return document.getElementById(id);
  };
  var ports = { radio: $("radio"), cat: $("cat"), key: $("key") };
  var baud = $("baud");
  var running = false;

  function report(text) {
    if (!invoke) return;
    invoke("js_report", { text: "ui: " + text }).catch(function () {});
  }

  // -------------------------------------------------------------------- log

  var LOG_LINES = 2000;

  function addLine(text) {
    var box = $("log");
    if (!box) return;
    var atBottom = box.scrollTop + box.clientHeight >= box.scrollHeight - 20;
    box.appendChild(document.createTextNode(text.replace(/\s+$/, "") + "\n"));
    while (box.childNodes.length > LOG_LINES) box.removeChild(box.firstChild);
    if (atBottom) box.scrollTop = box.scrollHeight;
  }

  $("clear").addEventListener("click", function () {
    $("log").textContent = "";
  });

  // ------------------------------------------------------------------ ports

  function fill(select, list, keep) {
    select.textContent = "";
    for (var i = 0; i < list.length; i++) {
      var option = document.createElement("option");
      option.value = list[i];
      option.textContent = list[i];
      select.appendChild(option);
    }
    if (keep && list.indexOf(keep) >= 0) select.value = keep;
  }

  function refresh() {
    var current = {
      radio: ports.radio.value,
      cat: ports.cat.value,
      key: ports.key.value,
    };
    return invoke("list_ports").then(function (list) {
      return invoke("saved_ports").then(function (saved) {
        fill(ports.radio, list, current.radio || saved[0]);
        fill(ports.cat, list, current.cat || saved[1]);
        fill(ports.key, list, current.key || saved[2]);
        invoke("saved_baud")
          .then(function (rate) {
            if (baud && rate) baud.value = String(rate);
          })
          .catch(function () {});

        // Do not let two selectors hold the same port when another is free.
        var used = [ports.radio.value];
        ["cat", "key"].forEach(function (name) {
          var select = ports[name];
          if (used.indexOf(select.value) >= 0) {
            var free = list.filter(function (p) {
              return used.indexOf(p) < 0;
            })[0];
            if (free) select.value = free;
          }
          used.push(select.value);
        });
      });
    });
  }

  $("refresh").addEventListener("click", function () {
    if (!invoke) return showError("No link to the app core.");
    refresh().catch(showError);
  });

  // ------------------------------------------------------------------ start

  function setRunning(on, detail) {
    running = on;
    $("start").disabled = on;
    $("stop").disabled = !on;
    $("refresh").disabled = on;
    ports.radio.disabled = on;
    ports.cat.disabled = on;
    ports.key.disabled = on;
    if (baud) baud.disabled = on;
    var status = $("status");
    status.classList.toggle("running", on);
    if (!on) status.classList.remove("error");
    if (detail) {
      status.textContent = detail;
    } else if (on) {
      status.textContent =
        "Running: radio " +
        ports.radio.value +
        " at " +
        (baud ? baud.value : "9600") +
        " baud \u2194 " +
        ports.cat.value +
        "  key " +
        ports.key.value;
    } else {
      status.textContent = "Idle";
    }
  }

  function showError(e) {
    var text = typeof e === "string" ? e : (e && e.message) || String(e);
    $("status").textContent = text;
    $("status").classList.add("error");
    addLine("[" + new Date().toLocaleTimeString() + "] " + text);
  }

  $("start").addEventListener("click", function () {
    if (!invoke) return showError("No link to the app core.");
    invoke("start", {
      radio: ports.radio.value,
      cat: ports.cat.value,
      key: ports.key.value,
      radioBaud: Number(baud ? baud.value : 9600),
    })
      .then(function () {
        setRunning(true);
      })
      .catch(function (e) {
        setRunning(false);
        showError(e);
      });
  });

  $("stop").addEventListener("click", function () {
    if (!invoke) return showError("No link to the app core.");
    invoke("stop")
      .catch(showError)
      .then(function () {
        setRunning(false);
      });
  });

  // ------------------------------------------------------------------- log poll
  // The log lines come from the core with a short poll. Events need a permission
  // file that this build does not carry, so a poll is the safe way.

  var seen = 0;

  function pollLog() {
    if (invoke) {
      invoke("log_since", { from: seen })
        .then(function (page) {
          if (page && page.lines && page.lines.length) {
            for (var i = 0; i < page.lines.length; i++) addLine(page.lines[i]);
            seen = page.start + page.lines.length;
          } else if (page && typeof page.start === "number" && page.start > seen) {
            seen = page.start;
          }
          if (page && page.start > 0 && seen < page.start) seen = page.start;
        })
        .catch(function () {});
    }
    setTimeout(pollLog, 400);
  }

  pollLog();

  window.addEventListener("error", function (e) {
    report("error: " + e.message);
  });

  // Avoid a stale "running" view after the window was hidden and shown again.
  window.addEventListener("focus", function () {
    if (!invoke) return;
    invoke("is_running")
      .then(function (on) {
        if (on !== running) setRunning(on);
      })
      .catch(function () {});
  });

  // ------------------------------------------- key light, About, File menu
  // The logo at the top left copies the tray icon: red while the key is down.

  var logo = $("brandlogo");
  var keyed = false;

  function pollKey() {
    if (!invoke || !running) {
      if (keyed) {
        keyed = false;
        if (logo) logo.classList.remove("keyed");
      }
      setTimeout(pollKey, 120);
      return;
    }
    invoke("key_state")
      .then(function (down) {
        if (down !== keyed) {
          keyed = down;
          if (logo) logo.classList.toggle("keyed", down);
        }
      })
      .catch(function () {})
      .then(function () {
        setTimeout(pollKey, 20);
      });
  }

  function showAbout() {
    var box = $("about");
    if (!box) return;
    if (invoke) {
      invoke("app_version")
        .then(function (v) {
          if (v) $("aboutversion").textContent = v;
        })
        .catch(function () {});
    }
    box.hidden = false;
  }

  function hideAbout() {
    var box = $("about");
    if (box) box.hidden = true;
  }

  $("aboutclose").addEventListener("click", hideAbout);
  $("about").addEventListener("click", function (e) {
    if (e.target === $("about")) hideAbout();
  });
  document.addEventListener("keydown", function (e) {
    if (e.key === "Escape") hideAbout();
  });
  Array.prototype.forEach.call(
    document.querySelectorAll("#about .link"),
    function (a) {
      a.addEventListener("click", function (e) {
        e.preventDefault();
        if (invoke) {
          invoke("open_url", { url: a.getAttribute("href") }).catch(function () {});
        }
      });
    }
  );

  // File > About asks the window to show the dialog. The window has no event
  // permission, so it asks the core again on a short poll.
  function pollMenu() {
    if (invoke) {
      invoke("take_menu_action")
        .then(function (action) {
          if (action === "about") showAbout();
        })
        .catch(function () {});
    }
    setTimeout(pollMenu, 250);
  }

  pollKey();
  pollMenu();

  (function boot() {
    if (!invoke) {
      setRunning(false, "No link to the app core");
      return;
    }
    report(
      "boot global=" +
        (T.core ? "yes" : "no") +
        " internals=" +
        (internals.invoke ? "yes" : "no")
    );
    refresh().catch(showError);
    invoke("is_running")
      .then(function (on) {
        setRunning(on);
      })
      .catch(function () {});
  })();
})();

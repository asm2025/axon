(function () {
  "use strict";

  var preference = "system";
  try {
    var stored = /(?:^|; )axon\.theme=(light|dark)(?:;|$)/.exec(document.cookie);
    if (stored !== null) {
      preference = stored[1];
    }
  } catch (error) {
    preference = "system";
  }

  var resolved = preference;
  if (preference === "system") {
    resolved = "dark";
    try {
      if (
        typeof window.matchMedia === "function" &&
        window.matchMedia("(prefers-color-scheme: light)").matches
      ) {
        resolved = "light";
      }
    } catch (error) {
      resolved = "dark";
    }
  }

  document.documentElement.setAttribute("data-theme", resolved);
})();

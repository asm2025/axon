(function () {
  "use strict";

  var preference = "system";
  try {
    var stored = window.localStorage.getItem("axon.theme");
    if (stored === "light" || stored === "dark") {
      preference = stored;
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

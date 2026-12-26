// Zitadel Login v4 sets its theme back to "system" each time one of its pages mounts, so a choice made on
// one page is lost on the next. Keep the choice in the `axon.theme` cookie, which the web client uses too:
// every port of a host shares its cookies. This runs before the login reads its own copy.
(() => {
  const LOGIN_KEY = "cp-theme";
  let theme =
    /(?:^|; )axon\.theme=(system|light|dark)(?:;|$)/.exec(document.cookie)?.[1] ??
    "system";

  const setItem = Storage.prototype.setItem;
  try {
    setItem.call(localStorage, LOGIN_KEY, theme);
  } catch {
    // Storage is blocked: the login then keeps the theme for one page only.
    return;
  }

  // Runs before the login's own click handler, so its write below already matches.
  document.addEventListener(
    "click",
    (event) => {
      const label = event.target.closest?.("button")?.ariaLabel ?? "";
      const choice = /^Switch to (system|light|dark) mode$/.exec(label)?.[1];
      if (!choice) return;
      theme = choice;
      document.cookie = `axon.theme=${theme}; Path=/; Max-Age=34560000; SameSite=Lax`;
    },
    true,
  );

  Storage.prototype.setItem = function (key, value) {
    if (this !== localStorage || key !== LOGIN_KEY || value === theme) {
      setItem.call(this, key, value);
      return;
    }
    // A reset, not a choice. The login follows storage events from other tabs, so send it one.
    setItem.call(this, key, theme);
    dispatchEvent(new StorageEvent("storage", { key, newValue: theme }));
  };
})();

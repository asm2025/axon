// Zitadel Login v4 renders a label with an input followed by validation text.
// Keep the button outside that label and leave React's input node in place.
(() => {
  function attach(input) {
    const label = input.closest("label");
    const host = label?.parentElement;
    if (!host || input.dataset.axonEye) return;
    input.dataset.axonEye = "true";
    input.style.paddingInlineEnd = "44px";
    if (getComputedStyle(host).position === "static")
      host.style.position = "relative";

    const button = document.createElement("button");
    button.type = "button";
    button.style.cssText =
      "position:absolute;display:grid;place-items:center;width:40px;height:36px;background:transparent;border:none;color:inherit;cursor:pointer;transform:translateY(-50%);z-index:2";
    function position() {
      const box = input.getBoundingClientRect();
      const parent = host.getBoundingClientRect();
      button.style.top =
        box.top - parent.top - host.clientTop + box.height / 2 + "px";
      button.style.insetInlineEnd =
        getComputedStyle(input).direction === "rtl"
          ? box.left - parent.left + 2 + "px"
          : parent.right - box.right + 2 + "px";
    }
    function draw() {
      const masked = input.type === "password";
      button.ariaLabel = masked ? "Show password" : "Hide password";
      button.innerHTML =
        '<svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M2 12Q12 -4 22 12Q12 28 2 12Z"/><circle cx="12" cy="12" r="3"/>' +
        (masked ? "" : '<path d="M3 3L21 21"/>') +
        "</svg>";
    }
    button.onclick = () => {
      input.type = input.type === "password" ? "text" : "password";
      draw();
    };
    draw();
    label.after(button);
    const resize = new ResizeObserver(position);
    resize.observe(input);
    resize.observe(label);
    const cleanup = new MutationObserver(() => {
      if (host.contains(input)) return;
      resize.disconnect();
      cleanup.disconnect();
      button.remove();
      delete input.dataset.axonEye;
    });
    cleanup.observe(host, { childList: true, subtree: true });
  }

  function scan() {
    document
      .querySelectorAll('input[type="password"]:not([data-axon-eye])')
      .forEach(attach);
  }
  new MutationObserver(scan).observe(document.body, {
    childList: true,
    subtree: true,
  });
  scan();
})();

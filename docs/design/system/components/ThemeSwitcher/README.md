The three-state theme control: System, Light, Dark. System is the default and follows `prefers-color-scheme`.

**The consumer provides:** the stored preference and a handler that sets `data-theme` on the root (`light` or `dark`; for System, resolve from the media query and listen for changes). Persist it in the `axon.theme` cookie on web and in shared preferences on Flutter.

Use the labeled form in the More sheet on phones and the icon-only form (each button with `aria-label` and `title`) at the top right of the workspace and of the sign-in and status screens. It is a segmented control (`ax-seg`) with `aria-pressed` on the active segment.

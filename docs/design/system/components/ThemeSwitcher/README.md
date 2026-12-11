The three-state theme control: System, Light, Dark. System is the default and follows `prefers-color-scheme`.

**The consumer provides:** the stored preference and a handler that sets `data-theme` on the root (`light` or `dark`; for System, resolve from the media query and listen for changes). Persist per user in `localStorage` on web and in shared preferences on Flutter.

Use the labelled form in Settings and the icon-only form (each button with `aria-label` and `title`) in the sidebar footer. It is a segmented control (`ax-seg`) with `aria-pressed` on the active segment.

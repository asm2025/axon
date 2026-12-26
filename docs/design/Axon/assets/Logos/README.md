The Axon mark and lockup. Inline the adaptive files so they follow the theme; use the fixed-ink files wherever the SVG is loaded through `<img>` (an `<img>` cannot inherit `currentColor`).

- `axon-mark.svg` — adaptive mark, 32×32. Ink: `currentColor` (set `color: var(--ink-logo)`); node: `var(--signal, #f04f1c)`. Favicon, CLI, sidebar rail.
- `axon-lockup.svg` — adaptive mark + outlined `axon` wordmark (Bricolage Grotesque Bold). Same inks. Expanded sidebar, sign-in, docs.
- `axon-mark-on-dark.svg`, `axon-lockup-on-dark.svg` — fixed ink `#f4eff1` (dark `ink`) for dark grounds.
- `axon-mark-on-light.svg`, `axon-lockup-on-light.svg` — fixed ink `#1d1a1c` (light `ink`) for light grounds.
- `axon-app-icon.svg` — 1024×1024 app icon: mark in `#f4eff1` with a `#f04f1c` node on a `#121012` tile, radius 224. Export platform sizes from this file.

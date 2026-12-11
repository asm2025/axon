The axon mark and lockup at the sizes the clients use: 16px (favicon, CLI), 36px (sidebar rail), 64px, the 36px-high lockup, and the app icon.

**The consumer provides:** a size and a container whose `color` sets the ink. Inline the SVG from `assets/Logos/axon-mark.svg` or `axon-lockup.svg`, set `color: var(--ink-logo)` on it, and leave the node on `var(--signal)`.

**Use** the mark alone below 120px of available width and in the collapsed rail; use the lockup in the expanded sidebar header (36px high) and on sign-in.

**Don't** recolor the node to `accent`, place the mark on `signal` or `accent` fills, stretch it, or rebuild the wordmark from live text. In `<img>` contexts use the `-on-dark` / `-on-light` files.

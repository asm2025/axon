The persistent left sidebar of the web and desktop app: lockup, environment chip, primary navigation, admin section and the signed-in user.

**The consumer provides:** the current route (`aria-current="page"` on its link), counts for the badge column (agent sessions, providers, keys, pending members), the deployment's `AXON_ENV`, and the user from `GET /me` (name, `role`, auth mode).

- Default width `sidebar-width` (248px) on `ground`, separated from the workspace by a `line` hairline.
- Active item: `accent-soft` fill, `ink` label at 550, 2px `accent` bar, icon in `accent`. Everything else `ink-muted`.
- The Admin section renders only for `role = admin`. Pending users see only a "Waiting for approval" state instead of navigation.
- The environment chip sits under the lockup, aligned with its left edge.
- The user card is one button (`surface`, `line` border, `line-strong` on hover and when open). It opens the account menu above it: Profile, then Sign out after a divider. Its avatar is a 36px `accent` square with `radius-sm` corners and the user's initials in `on-accent`. In the rail the card shows the avatar alone.
- The theme switcher is not in the sidebar: it sits at the top right of the workspace, and in the More sheet on phones.
- From 960px up a ghost icon button beside the lockup pins or unpins the sidebar. Pinned, it is docked, and its right edge is a resize handle (200px to 480px, arrow keys too, double-click resets) that shows a 2px `accent` line on hover, on focus and while dragging. Unpinned, it is hidden and opens over the page with `shadow-float`, resizable by the same handle, from a menu button at the top left or from the left screen edge.
- Below 960px collapse to `rail-width` (64px): 36px mark, icons only, tooltips. On phones use a bottom navigation bar (Chat, Providers, Vault, Usage, More).

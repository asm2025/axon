The persistent left sidebar of the web and desktop app: lockup, environment chip, primary navigation, admin section, theme switcher and the signed-in user.

**The consumer provides:** the current route (`aria-current="page"` on its link), counts for the badge column (agent sessions, providers, keys, pending members), the deployment's `AXON_ENV`, and the user from `GET /me` (name, `role`, auth mode).

- Width `sidebar-width` (248px) on `ground`, separated from the workspace by a `line` hairline.
- Active item: `accent-soft` fill, `ink` label at 550, 2px `accent` bar, icon in `accent`. Everything else `ink-muted`.
- The Admin section renders only for `role = admin`. Pending users see only a "Waiting for approval" state instead of navigation.
- Below 960px collapse to `rail-width` (64px): 36px mark, icons only, tooltips. On phones use a bottom navigation bar (Chat, Providers, Vault, Usage, More).

The Flutter client on phones (Android, iOS): the same tokens, a top bar instead of the sidebar, and bottom navigation. Desktop builds (Windows, macOS, Linux) use the web shell layout with the sidebar.

**The consumer provides:** a `ThemeData` per theme built from these tokens (`ground` → `scaffoldBackgroundColor`, `surface` → `colorScheme.surface`, `accent` → `colorScheme.primary`, `on-accent` → `onPrimary`, `line` → `dividerColor`, `danger` → `error`), the three font families bundled as assets, and `ThemeMode.system` as the default.

- Bottom navigation: Chat, Providers, Vault, Usage, More (Audit, Members, Settings). Active tab: `ink` label, `accent` icon. Touch targets 44px minimum.
- Panels become full-width lists with `line` dividers; there are no boxed cards on mobile.
- Chat keeps the route line and provider chip; the composer sits above the tab bar.
- Use `radius-lg` (16px) for bottom sheets and dialogs.

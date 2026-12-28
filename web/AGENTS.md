# axon web client

The React web client. Root rules, stack and operator scripts: [AGENTS.md](../AGENTS.md). Domain terms: [CONTEXT.md](../CONTEXT.md).

## Toolchain

- Node is pinned in `.nvmrc`; pnpm is pinned in `packageManager` of `package.json`.
- Every package is pinned exactly in `package.json`: React, strict TypeScript (kept on the latest 5.x, because `openapi-typescript`'s peer range is `^5.x` and 7.x crashes it, and `typescript-eslint` requires `<6.1.0`), Vite, Tailwind CSS, shadcn/ui (Radix), TanStack Query, React Router, `openapi-fetch`, `oidc-client-ts`, Lucide icons (16 px, 20 px on phones), and i18next (`en-US` in `src/i18n/locales/en-US.json`).

## Commands

From the repository root: `./js.sh install`, `./js.sh check`, `./js.sh audit`, `./js.sh build`, `./js.sh clean`.

In `web/`:

```bash
pnpm exec vitest run <path>    # scoped tests
pnpm run typecheck
pnpm run lint
pnpm run format:check
pnpm run test
pnpm run build
pnpm run dev                   # https://axongw.local:44415 with the dev certificate
pnpm run test:e2e              # opt-in Playwright smoke flow
```

## Generated and synced files

Never edit these by hand: `src/api/schema.d.ts` (`cargo xtask openapi`), `src/styles/tokens.css`, `src/assets/fonts/*.woff2` and `public/axon-*.svg` (`cargo xtask tokens`).

## Rules

- Before any UI work, read the [design system](../docs/design/system/README.md) and its component READMEs. Reuse the tokens mapped in `src/styles/app.css` and the shared components in `src/components/ui/`.
- Warm neutrals, 1 px hairlines, no shadows except `shadow-float`, at most one accent primary button per screen, no emoji, US English sentence case, WCAG AA in light and dark themes, at least 44 px touch targets on `pointer: coarse`, and layouts down to 360 px.
- Strict CSP: no inline `<script>`, theme via `public/theme-init.js`, no external origins, no hidden OIDC iframes.
- Secret hygiene: OIDC tokens stay in `InMemoryWebStorage`; PKCE state and the `api_key` key use `sessionStorage` only; one-time token and invite secrets stay in local component state only, never in TanStack Query or storage.
- Keep hooks and contexts in files that do not export components, so `react-refresh` stays clean without rule suppressions.

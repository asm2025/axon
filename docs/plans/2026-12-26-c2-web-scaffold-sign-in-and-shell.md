# C2: Web Scaffold, Sign-In and Shell Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the React web client scaffold in `web/` — toolchain, Tailwind v4 theme on generated tokens, storage-safe theming, i18n, runtime config, OIDC PKCE and `api_key` auth, single-flight 401 HTTP middleware, route guards, status screens, responsive application shell, and the real Node build stage in `docker/web.Dockerfile`.

**Architecture:** `web/` is a strict-TypeScript React 19 + Vite 8 + Tailwind CSS 4 SPA consuming the C1-generated `web/src/api/schema.d.ts` and `web/src/styles/tokens.css`. Boot loads `/config.json` then `GET /api/v1/auth/config`, constructs a typed `openapi-fetch` client with single-flight 401 renewal middleware, and runs an explicit auth state machine supporting OIDC PKCE (`InMemoryWebStorage` tokens, `sessionStorage` PKCE state, zero iframes, single top-level `prompt=none` reload restore with loop guard) and `api_key` mode (`sessionStorage`-only local key). React Router guards route users across sign-in, callback, pending, disabled, and the responsive shell (248 px sidebar, 64 px rail under 960 px, bottom bar + Radix sheet under 600 px). `docker/web.Dockerfile` replaces the placeholder stage with a `node:26.15.0-slim` pnpm build outputting `/dist/` for `nginx:alpine`.

**Tech Stack:** Node 26.15.0 (`web/.nvmrc`), pnpm 12.30.1 (`packageManager`), TypeScript 5.9.3 (exact, strict), React 19.3.1, Vite 8.4.6, Tailwind CSS 4.3.5 (`@tailwindcss/vite`), `radix-ui` 1.9.1, `lucide-react` 1.96.0, `sonner` 2.0.8, `react-router` 8.5.5, `@tanstack/react-query` 5.108.9, `openapi-fetch` 0.17.0, `oidc-client-ts` 3.5.0, `i18next` 27.2.16, `react-i18next` 18.0.4, Vitest 5.1.2, Testing Library (`@testing-library/react` 16.3.3, `@testing-library/jest-dom` 8.0.0, `@testing-library/user-event` 14.6.15), MSW 3.0.13, ESLint 10.17.0 (`typescript-eslint` 8.77.0), Prettier 3.10.3.

**Spec:** [Contract 04 C2](../contracts/04.%20Client%20shells.md#c2-web-scaffold-sign-in-and-shell), with [Web (`web/`)](../contracts/04.%20Client%20shells.md#web-web) and [Risks and checks at phase start](../contracts/04.%20Client%20shells.md#risks-and-checks-at-phase-start). Read also [03 Images (`web.Dockerfile`)](../contracts/03.%20Infrastructure%20and%20tooling.md#images), [02 `axon-api`](../contracts/02.%20Foundation.md#axon-api), and the design system in [docs/design/system/README.md](../design/system/README.md) plus its `Sidebar`, `MobileApp`, `ThemeSwitcher`, `Button`, `Input`, `StatusBadge`, and `Logo` component READMEs.

## Carried-over work

Every `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2026-12-26.

- **Pulled in:** none. No open `-deferred.md` entry has a C2 trigger.
- **Not C2:** `f2-deferred` (mobile half of `aws-lc-sys`) waits for 04 C5; `f8-deferred` and `i8-deferred` (master key rotation text) wait for contract 05; `i8-deferred` (rollback without restore) waits for the first release.
- **Waiting for the user, trigger met:** `i4-verification`, `f6-verification`, `f7-verification`, and `i8-verification`. Agents do not do these, and they do not block C2; C2 adds its own live human checks in `docs/plans/2026-12-26-c2-web-scaffold-sign-in-and-shell-verification.md`.

## Checked before planning

Checked on 2026-12-26 at `cde3451`, on Windows:

- Local tools: `node v26.15.0`, `pnpm 12.30.1`. `corepack` is **not** shipped in Node 26.15.0, so `docker/web.Dockerfile` installs pnpm explicitly with `npm install -g pnpm@12.30.1`.
- Git `core.autocrlf` is `true` on this Windows host, so `web/.prettierrc.json` uses `"endOfLine": "auto"` to keep `prettier --check .` consistent across Windows and Linux checkouts.
- `web/` currently holds C1 outputs: `web/.nvmrc` (`26.15.0`), `web/package.json` (`openapi-typescript` `7.13.0`, `typescript` `5.9.3`), `web/pnpm-lock.yaml`, `web/src/api/schema.d.ts`, `web/src/styles/tokens.css`, `web/src/assets/fonts/*.woff2` (3 variable fonts), and `web/public/axon-*.svg` (7 logo SVGs).
- `cargo xtask tokens` (`backend/xtask/src/tokens/assets.rs`) only manages `axon-*.svg` inside `web/public/`, explicitly preserving `web/public/config.json` and `web/public/theme-init.js`.
- `backend/xtask/src/zitadel.rs` registers `axon-web` as a public user-agent PKCE client (`OIDC_AUTH_METHOD_TYPE_NONE`, JWT access tokens, authorization code + refresh token grants) with redirect URIs `https://axongw.local:44415/auth/callback` and `https://axongw.local:44410/docs/oauth2-redirect.html`, and post-logout redirect URI `https://axongw.local:44415` (exact origin, no trailing slash).
- `backend/crates/api/src/routes/me.rs` uses the `Auth` extractor: a `pending` user receives `200 OK` with `user.status === "pending"` and their `teams`, whereas a `disabled` user receives `403 Forbidden` with `application/problem+json` `code: "account_disabled"` (never `200`).
- `backend/crates/api/src/layers/mod.rs` CORS allows `Authorization`, `Content-Type`, `x-api-key`, `x-request-id` and exposes `x-request-id` and `retry-after`.
- `backend/crates/api/src/error.rs` defines 21 stable `ErrorCode` values matching `web/src/api/schema.d.ts`.
- `docker/web/web.conf.template` enforces `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; img-src 'self' data:; connect-src @AXON_WEB_CONNECT_SRC@; frame-ancestors 'none'; base-uri 'self'; form-action 'self'`, `Cache-Control: no-cache` on HTML/config/404s, and `public, max-age=31536000, immutable` on `200/206/304` responses under `/assets/`.
- `docker/web.Dockerfile` currently copies `docker/web/placeholder/` into `/dist/` with stage name `build`; replacing it immediately exercises the real web build in `docker/ci/smoke.sh` and the existing `docker` CI job.
- `THIRD_PARTY_NOTICES.md` has placeholder `## Icons` and `## Web components` sections ready for C2 to fill with Lucide (ISC) and shadcn/ui (MIT).
- All npm package peer ranges for the chosen stack were queried from the npm registry and align cleanly with React 19.3.1, Vite 8.4.6, TypeScript 5.9.3, ESLint 10.17.0, and Vitest 5.1.2.
- pnpm 12.30.1 enforces a minimum release age of 24 hours. A package younger than that makes `pnpm install` write `web/pnpm-workspace.yaml` with `minimumReleaseAgeExclude` entries, and a `--frozen-lockfile` install without that file (as in `docker/web.Dockerfile`) then fails with `ERR_PNPM_MINIMUM_RELEASE_AGE_VIOLATION`. Every version pinned in Task 1 is older than that: in a scratch folder the set resolved without creating the file, and an uncached frozen policy check, `pnpm peers check` and `pnpm audit --audit-level high` all passed.
- The Tailwind import order, the `tsBuildInfoFile` setting, the hook/provider file split and the StrictMode boot guard below were each tried in the same scratch folder with `vite build`, `tsc -b --noEmit`, `eslint` and `vitest run`.

## Decisions

- **TypeScript stays pinned at `5.9.3`.** `openapi-typescript@7.13.0` and `typescript-eslint@8.77.0` require TypeScript `<6.1`; never upgrade `typescript` to 7.x.
- **No hidden iframes anywhere in `oidc-client-ts`.** Configure `UserManager` with `userStore: new WebStorageStateStore({ store: new InMemoryWebStorage() })`, `stateStore: new WebStorageStateStore({ store: safeSessionStorage })`, `automaticSilentRenew: false`, and `monitorSession: false` (already the default in `oidc-client-ts` 3.5.0, set explicitly because turning it on mounts a hidden IdP session iframe that violates CSP and Contract 04). Before calling `signinSilent()` to rotate tokens, verify `user.refresh_token` is present so `oidc-client-ts` never falls back to `IFrameNavigator`.
- **Top-level `prompt=none` reload state machine.** On boot in `oidc` mode (when no user is in `InMemoryWebStorage` and the route is not `/auth/callback`):
  - If `axon.oidc.signed_out` is set in `sessionStorage` (just returned from explicit sign-out), clear it and go straight to `unauthenticated` (no extra bounce to the IdP); any later reload tries `prompt=none` again.
  - If `axon.oidc.silent_attempt` is already set in `sessionStorage` (interrupted redirect or Back button), clear it and go straight to `unauthenticated` without looping.
  - Otherwise, write `axon.oidc.silent_attempt = "1"` to `sessionStorage` and call `signinRedirect({ prompt: "none", state: { returnTo, silentAttempt: true } })`, where `returnTo` preserves `pathname + search + hash` (so `/invite#<code>` survives).
  - On `/auth/callback`, clear `axon.oidc.silent_attempt` on both success and error. On silent error (`login_required`, `interaction_required`, `consent_required`, `account_selection_required`), set an in-memory flag so the current SPA session shows `/sign-in` without redirecting again, while any later browser reload starts with fresh memory and tries `prompt=none` once more.
  - `returnTo` and `silentAttempt` come back only through the OIDC state, because the redirect discards all memory: read them from `user.state` on success and from `error.state` (`ErrorResponse.state`) on failure, never from memory kept before the redirect.
- **StrictMode-safe boot.** React 19 `<StrictMode>` runs effects twice in development, and the boot rules above change `sessionStorage`, so a second run would undo the first: a fresh load would clear its own marker and show `/sign-in` during the redirect, and a return from sign-out or an interrupted redirect would redirect again. `AuthProvider` therefore keeps the boot promise in a ref (`bootRef.current ??= boot()`), so boot runs once per mounted provider. The effect returns no cleanup that cancels boot, because the second run does not restart it.
- **StrictMode-safe callback exchange.** For the same reason, `AuthProvider` caches the in-flight `signinRedirectCallback` promise per callback URL so a double mount awaits the same promise instead of redeeming the one-time OAuth code twice.
- **Single-flight 401 renewal with body replay and rotation deduplication.** The `openapi-fetch` middleware clones each request in `onRequest` before `fetch` consumes the body (so `POST`/`PATCH`/`DELETE` retries never throw `Body has already been used`), tracks retried requests in a `WeakSet` (at most one retry per request), compares the failed request's bearer token against the current in-memory token before starting a renewal (so a late 401 after rotation just retries with the new token instead of reusing an old refresh token), and shares one in-flight `renewSession()` promise across concurrent 401s.
- **A failed renewal signs out only when it is refused.** `renewSession()` has three outcomes. It resolves to the new token; it resolves to `null` when the session is over (no refresh token, or the IdP refuses it, for example with `invalid_grant`); it rejects with an `ApiProblemError` of code `network_error` when the IdP is unreachable or answers with a server error. Only `null` leads to `onUnauthorized()`. A rejection reaches the callers as that error and keeps the session, so the next request tries again; this is the rule `axon-client` follows (02, Session).
- **Ending the session is single-flight.** Several requests can report the same refused renewal, so `signOut()` and `onUnauthorized()` share one in-flight promise, and `onUnauthorized()` does nothing once no session is left.
- **Hooks and contexts live apart from their providers.** `eslint-plugin-react-refresh` rejects a file that exports a component together with a hook or function. So `theme/use-theme.ts` and `auth/auth-context.ts` hold the context, types and hook, `theme/theme.tsx` and `auth/auth-provider.tsx` export only the provider, and `components/ui/*.tsx` keep their `cva` variants unexported. The rule is never disabled.
- **No `web/pnpm-workspace.yaml`.** Every pinned version is past pnpm's release-age window, so the file is not needed and `docker/web.Dockerfile` copies only `package.json` and `pnpm-lock.yaml`.
- **Tailwind CSS v4 layered over generated `tokens.css`.** `web/src/styles/app.css` imports `tailwindcss` first, then `./tokens.css` inside `layer(components)` (keeping generated `tokens.css` untouched so `cargo xtask tokens --check` passes). The order matters: it gives the layers `theme, base, components, utilities`. With `tokens.css` first, `components` becomes the weakest layer, Tailwind's own `--font-sans: var(--font-sans)` (also `--font-mono`, `--radius-*`, `--shadow-float`) overrides the real tokens with a reference to itself, and Preflight's heading reset beats `.heading-1`. The file then maps every token via `@theme inline` so runtime `[data-theme="light"]` / `[data-theme="dark"]` switches update every utility cleanly and Vite hashes the 3 self-hosted `.woff2` files into `dist/assets/`.
- **Inline adaptive SVG brand components.** `AxonMark` and `AxonLockup` render the exact SVG geometry from `web/public/axon-mark.svg` and `web/public/axon-lockup.svg` as JSX with `currentColor` (`var(--ink-logo)`) and `var(--signal, #f04f1c)`, avoiding `dangerouslySetInnerHTML`, Vite `public/` import warnings, and `<img>` theming limits. `web/public/axon-mark.svg` serves as the `<link rel="icon">`.
- **`docker/web.Dockerfile` uses `node:26.15.0-slim` for the `build` stage and strips dev `config.json`.** Debian slim avoids Alpine musl native-binary issues for Tailwind Oxide / Vite Rolldown while adding zero bytes to the final `nginx:alpine` runtime image. After copying `dist` to `/dist`, the build stage deletes `/dist/config.json` so the image never ships the development `axongw.local` config; `30-axon-web.sh` always generates `/config.json` at container start.
- **C2 shell placeholders for C3 screens.** C2 mounts lightweight design-system views at `/`, `/profile`, `/tokens`, `/teams`, `/admin/users`, and `/admin/audit` (plus a catch-all 404 inside the shell) so every sidebar, rail, and mobile-sheet link works and can be verified in C2; C3 replaces them with the full data-driven screens and `/invite#<code>`.

## Global Constraints

- US English in everything (UI copy, identifiers, comments, commit messages). Sentence case for UI labels/titles/buttons; uppercase only in `eyebrow`. No emoji anywhere in UI or code.
- Conventional Commits. Work and commit directly on local `stage`; create no work branch. Never merge to `main`; do not push without the user's word.
- Generated files (`web/src/api/schema.d.ts`, `web/src/styles/tokens.css`, `web/public/axon-*.svg`) are never edited by hand and must stay clean under `cargo xtask openapi --check` and `cargo xtask tokens --check`.
- No inline `<script>` in `web/index.html` or built HTML; no external font/style/script origins (strict CSP compliance).
- Access and refresh tokens stay in memory only (`InMemoryWebStorage`); OIDC PKCE state and `api_key` local key stay in `sessionStorage` only; `localStorage` holds only `axon.theme`.
- Every storage read/write (`localStorage` and `sessionStorage`) survives storage being unavailable (`SecurityError` / disabled storage).
- Both themes meet WCAG AA for text and focus rings; desktop keeps 34 px / 28 px buttons while `@media (pointer: coarse)` enforces ≥ 44 px touch targets; `prefers-reduced-motion` is respected; layouts work cleanly down to 360 px wide.
- `pnpm install` / `pnpm add` run outside the sandbox on Windows; all other commands (`./js.sh check`, `vitest`, `tsc`, `eslint`, `prettier`, `vite build`, `cargo xtask`) run sandboxed first.
- Tasks run only the tests of the areas they touch (`pnpm exec vitest run <path>` in `web/`), plus the whole-project typecheck, lint, format check and build. The full `./js.sh check` runs in Task 1, where every test is Task 1's own, and once more in Task 5.
- Never stop, restart, or remove running `axon-*` containers or volumes.

## Review Focus

1. **Hidden iframes breaking CSP (`oidc-client-ts` defaults):** `signinSilent()` falls back to `IFrameNavigator` when no `refresh_token` is present, and `monitorSession: true` would add a session iframe; both fail under CSP and violate Contract 04. Pinned in Task 3 (`creates_user_manager_with_in_memory_tokens_session_state_and_no_iframes`, `refresh_skips_silent_renew_when_no_refresh_token_exists`).
2. **React 19 StrictMode double effects:** mounting `/auth/callback` twice in dev must not redeem the one-time authorization code twice, and a second boot run must not clear the marker the first one set or redirect after the first one decided not to. Pinned in Task 3 (`deduplicates_concurrent_callback_exchange_under_strict_mode`, `boot_runs_once_under_strict_mode`).
3. **`prompt=none` reload loops and post-logout bounce:** `login_required` or an interrupted redirect (marker left in `sessionStorage`) must stop at `/sign-in` without looping while a later reload tries once more; explicit sign-out must not immediately bounce back to the IdP on return. Pinned in Task 3 (`prompt_none_reload_does_not_loop_and_retries_on_next_reload`, `interrupted_prompt_none_clears_marker_without_looping`, `sign_out_revokes_refresh_token_and_prevents_immediate_bounce`).
4. **401 retry body consumption, duplicate token rotation and false sign-outs:** retrying a `POST` with a JSON body must clone before `fetch`, concurrent 401s must share one renewal, and a late 401 carrying the pre-rotation token must reuse the rotated token without calling `renewSession` twice. An unreachable IdP must not sign the user out, and concurrent refused renewals must sign out once. Pinned in Task 2 (`retries_post_with_json_body_after_single_401_renewal`, `concurrent_401s_share_one_renewal_call`, `late_401_with_stale_token_reuses_rotated_token_without_second_renewal`, `rejected_renewal_propagates_without_on_unauthorized`) and Task 3 (`unreachable_idp_during_renewal_keeps_the_session`, `concurrent_refused_renewals_sign_out_once`).
5. **Disabled account 403 vs transient 5xx on `GET /api/v1/me`:** `403 account_disabled` must transition to `/disabled`, whereas `503`/`500`/network failures must show a retryable error state without logging the user out or claiming the account is disabled. Pinned in Task 3 & Task 4 (`maps_403_account_disabled_from_me_to_disabled_state`, `keeps_error_state_with_retry_on_503_from_me`).
6. **Unavailable browser storage:** `localStorage` and `sessionStorage` throwing `SecurityError` must never crash `public/theme-init.js`, `ThemeProvider`, or auth storage helpers. Pinned in Task 1 (`theme_init_survives_throwing_local_storage`, `theme_provider_survives_unavailable_storage`) and Task 3 (`storage_helpers_survive_throwing_session_storage`).
7. **Open redirect via `returnTo` & invite hash preservation:** `returnTo` must preserve `/invite#<code>` across OIDC login while rejecting external or protocol-relative URLs (`https://evil.test`, `//evil.test`). Pinned in Task 3 (`sanitize_return_to_allows_relative_paths_with_hash_and_rejects_external_urls`, and `prompt_none_reload_does_not_loop_and_retries_on_next_reload`, which reads `returnTo` from the OIDC state in a fresh provider).
8. **CSP and baked dev config in Docker image:** built `dist/index.html` must have zero inline `<script>` tags, self-hosted WOFF2 fonts in `dist/assets/`, and `docker/web.Dockerfile` must strip dev `config.json` from `/dist/`. Pinned in Task 1 (build verification) and Task 5 (`docker/ci/smoke.sh`).
9. **CSS layer order:** `tokens.css` imported before `tailwindcss` silently breaks fonts, radii, the floating shadow and headings while the build still passes. Pinned in Task 1 (`app_css_imports_tailwind_before_tokens`, and the built CSS check of Step 6).

## File Structure

| File                                                                                                                                                                                              | Responsibility                                                                                                                                 |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| `web/package.json`, `web/pnpm-lock.yaml`, `web/tsconfig*.json`, `web/vite.config.ts`, `web/vitest.config.ts`, `web/eslint.config.js`, `web/.prettierrc.json`, `web/.prettierignore`               | Toolchain, strict TS, Vite dev HTTPS on 44415, Vitest/jsdom, ESLint 10, Prettier                                                               |
| `web/index.html`, `web/public/config.json`, `web/public/theme-init.js`                                                                                                                            | CSP-clean HTML shell, native dev runtime config, before-first-paint theme script                                                               |
| `web/src/styles/app.css`, `web/src/lib/utils.ts`                                                                                                                                                  | Tailwind v4 `@theme` mapped to `tokens.css`, focus/motion/coarse-pointer rules, `cn`                                                           |
| `web/src/theme/use-theme.ts`, `web/src/theme/theme.tsx`                                                                                                                                           | Theme context, types, `resolveTheme` and `useTheme`; `ThemeProvider` with storage-safe `axon.theme` persistence and live OS scheme sync        |
| `web/src/i18n/index.ts`, `web/src/i18n/locales/en-US.json`                                                                                                                                        | i18next config and `en-US` strings (all 21 API error codes, auth, shell, status screens)                                                       |
| `web/src/components/ui/{button,input,sheet,tooltip,toaster}.tsx`                                                                                                                                  | Restyled shadcn/ui primitives on `radix-ui` and `sonner`                                                                                       |
| `web/src/components/brand/axon-logo.tsx`, `web/src/components/status/{env-chip,status-badge}.tsx`, `web/src/components/theme/theme-switcher.tsx`, `web/src/components/feedback/problem-alert.tsx` | Design-system brand mark/lockup, environment and status badges, theme switcher, problem+json alert                                             |
| `web/src/config/runtime.ts`, `web/src/api/problem.ts`, `web/src/api/client.ts`                                                                                                                    | `/config.json` + `/api/v1/auth/config` loaders, problem+json parser, `openapi-fetch` client with single-flight 401 middleware                  |
| `web/src/auth/storage.ts`, `web/src/auth/oidc.ts`, `web/src/auth/auth-context.ts`, `web/src/auth/auth-provider.tsx`                                                                               | Safe `sessionStorage` helpers, `returnTo` sanitizer, `oidc-client-ts` adapter, auth context, types and `useAuth`, `AuthProvider` state machine |
| `web/src/routes/guards.tsx`, `web/src/router.tsx`                                                                                                                                                 | Auth/role/status route guards and React Router tree                                                                                            |
| `web/src/components/shell/{app-shell,sidebar,mobile-nav,nav-items}.tsx`                                                                                                                           | Desktop sidebar (248 px), tablet rail (64 px + tooltips), phone bottom nav + Radix sheet, live pending-users badge                             |
| `web/src/pages/{bootstrap-error,sign-in,auth-callback,pending,disabled,home,section-placeholder,not-found}-page.tsx`                                                                              | Bootstrap error, sign-in (OIDC + `api_key`), OIDC callback, pending, disabled, and C2 shell pages                                              |
| `web/src/App.tsx`, `web/src/main.tsx`                                                                                                                                                             | App composition root (`QueryClientProvider`, `ThemeProvider`, `AuthProvider`, `RouterProvider`, `Toaster`)                                     |
| `web/src/test/{setup.ts,render.tsx}`, `web/src/test/msw/{server.ts,handlers.ts}`                                                                                                                  | Vitest setup, test render helper, MSW v3 handlers and fixtures                                                                                 |
| `docker/web.Dockerfile`, `docker/ci/smoke.sh`, `tests/scripts/test_docker_files.sh`                                                                                                               | Node build stage for web image, remove `docker/web/placeholder/`, hashed-asset/CSP smoke check, Node/pnpm version parity test                  |
| `THIRD_PARTY_NOTICES.md`, `README.md`, `AGENTS.md`, `docs/contracts/03. Infrastructure and tooling.md`, `docs/plans/2026-12-26-c2-web-scaffold-sign-in-and-shell-verification.md`                 | Lucide/shadcn notices, dev workflow docs, root agent guide, contract 03 update, C2 live human verification checklist                           |

---

### Task 1: Web toolchain, Tailwind v4 tokens, theme persistence, i18n, and design-system UI primitives

**Files:**

- Modify: `web/package.json`, `web/pnpm-lock.yaml`
- Create: `web/tsconfig.json`, `web/tsconfig.app.json`, `web/tsconfig.node.json`, `web/vite.config.ts`, `web/vitest.config.ts`, `web/eslint.config.js`, `web/.prettierrc.json`, `web/.prettierignore`
- Create: `web/index.html`, `web/public/config.json`, `web/public/theme-init.js`
- Create: `web/src/styles/app.css`, `web/src/lib/utils.ts`
- Create: `web/src/theme/use-theme.ts`, `web/src/theme/theme.tsx`, `web/src/i18n/index.ts`, `web/src/i18n/locales/en-US.json`
- Create: `web/src/components/ui/{button,input,sheet,tooltip,toaster}.tsx`
- Create: `web/src/components/brand/axon-logo.tsx`, `web/src/components/status/{env-chip,status-badge}.tsx`, `web/src/components/theme/theme-switcher.tsx`, `web/src/components/feedback/problem-alert.tsx`
- Create: `web/src/main.tsx` (minimal entry mounting `ThemeProvider` until Task 4 wires full `App`)
- Create: `web/src/test/setup.ts`, `web/src/theme/theme-init.test.ts`, `web/src/theme/theme.test.tsx`, `web/src/styles/app-css.test.ts`, `web/src/components/components.test.tsx`

**Interfaces:**

- Consumes: `web/src/styles/tokens.css`, `web/src/assets/fonts/*.woff2`, `web/public/axon-*.svg`.
- Produces:
  - `web/src/lib/utils.ts`: `export function cn(...inputs: ClassValue[]): string`
  - `web/src/theme/use-theme.ts`:
    ```ts
    export type ThemePreference = "system" | "light" | "dark";
    export type ResolvedTheme = "light" | "dark";
    export const THEME_STORAGE_KEY = "axon.theme";
    export function resolveTheme(
      pref: ThemePreference,
      prefersLight: boolean,
    ): ResolvedTheme;
    export interface ThemeContextValue {
      preference: ThemePreference;
      resolved: ResolvedTheme;
      setPreference: (pref: ThemePreference) => void;
    }
    export const ThemeContext: Context<ThemeContextValue | null>;
    export function useTheme(): ThemeContextValue;
    ```
  - `web/src/theme/theme.tsx`: `export function ThemeProvider({ children }: { children: ReactNode }): JSX.Element`, its only export.
  - `web/src/i18n/index.ts`: initializes `i18next` synchronously with `en-US` resource bundle (`errors.<code>`, `auth.*`, `shell.*`, `pending.*`, `disabled.*`, `theme.*`, `common.*`).
  - `web/src/components/ui/button.tsx`: `Button` (`variant: "primary" | "secondary" | "ghost" | "danger"`, `size: "default" | "sm" | "icon"`, `asChild?: boolean`).
  - `web/src/components/ui/input.tsx`: `Input`, `Field` (`label`, `htmlFor`, `help`, `error`, `mono`, `invalid`).
  - `web/src/components/ui/sheet.tsx`: `Sheet`, `SheetTrigger`, `SheetContent`, `SheetHeader`, `SheetTitle`, `SheetClose`.
  - `web/src/components/ui/tooltip.tsx`: `TooltipProvider`, `Tooltip`, `TooltipTrigger`, `TooltipContent`.
  - `web/src/components/ui/toaster.tsx`: `Toaster`.
  - `web/src/components/brand/axon-logo.tsx`: `AxonMark`, `AxonLockup`.
  - `web/src/components/status/env-chip.tsx`: `EnvChip({ env: "development" | "qa" | "production" })`.
  - `web/src/components/status/status-badge.tsx`: `StatusBadge({ state: "serving" | "ok" | "warn" | "down" | "idle", label: string, meta?: string })`.
  - `web/src/components/theme/theme-switcher.tsx`: `ThemeSwitcher({ variant?: "compact" | "labeled" })`.
  - `web/src/components/feedback/problem-alert.tsx`: `ProblemAlert({ code: string, title?: string, detail?: string | null, requestId?: string | null })`.

- [ ] **Step 1: Install `web/` dependencies and add npm scripts**

In `web/` (outside the sandbox on Windows per pnpm rule), install:

- Runtime dependencies (`pnpm add`): `react@19.3.1`, `react-dom@19.3.1`, `react-router@8.5.5`, `@tanstack/react-query@5.108.9`, `openapi-fetch@0.17.0`, `oidc-client-ts@3.5.0`, `lucide-react@1.96.0`, `i18next@27.2.16`, `react-i18next@18.0.4`, `radix-ui@1.9.1`, `sonner@2.0.8`, `clsx@2.1.1`, `tailwind-merge@3.7.3`, `class-variance-authority@0.7.1`.
- Dev dependencies (`pnpm add -D`): `vite@8.4.6`, `@vitejs/plugin-react@6.4.0`, `tailwindcss@4.3.5`, `@tailwindcss/vite@4.3.5`, `vitest@5.1.2`, `jsdom@31.3.0`, `@testing-library/react@16.3.3`, `@testing-library/dom@10.4.2`, `@testing-library/jest-dom@8.0.0`, `@testing-library/user-event@14.6.15`, `msw@3.0.13`, `eslint@10.17.0`, `@eslint/js@10.0.1`, `typescript-eslint@8.77.0`, `eslint-plugin-react-hooks@7.1.1`, `eslint-plugin-react-refresh@0.5.8`, `eslint-config-prettier@10.2.0`, `globals@17.15.1`, `prettier@3.10.3`, `prettier-plugin-tailwindcss@0.8.1`, `@types/react@19.3.4`, `@types/react-dom@19.3.0`, `@types/node@26.6.12`.

Keep `"openapi-typescript": "7.13.0"` and `"typescript": "5.9.3"` exact. Add `"type": "module"` and scripts to `web/package.json`:

```json
"scripts": {
  "dev": "vite",
  "typecheck": "tsc -b --noEmit",
  "lint": "eslint .",
  "format": "prettier --write .",
  "format:check": "prettier --check .",
  "test": "vitest run",
  "build": "vite build"
}
```

Run `pnpm peers check` and `pnpm audit --audit-level high` in `web/`. Expected: zero peer issues and zero high/critical advisories.

Confirm that `web/pnpm-workspace.yaml` does not exist. If pnpm created it, a resolved package is younger than pnpm's 24-hour release-age window: pin the newest version older than that instead, delete the generated file, install again, and update the version in this plan. Never commit the generated exclusions.

- [ ] **Step 2: Write TypeScript, Vite, Vitest, ESLint, and Prettier config files**

Create:

- `web/tsconfig.json` (project references to `tsconfig.app.json` and `tsconfig.node.json`), `web/tsconfig.app.json` (`strict: true`, `noUncheckedIndexedAccess: true`, `noImplicitOverride: true`, `noFallthroughCasesInSwitch: true`, `verbatimModuleSyntax: true`, `jsx: "react-jsx"`, `types: ["vite/client", "node"]` (the tests read files with `node:fs`), `paths: { "@/*": ["./src/*"] }`), `web/tsconfig.node.json` (covers `vite.config.ts` and `vitest.config.ts`). Each of the two sets `tsBuildInfoFile` to `./node_modules/.tmp/tsconfig.app.tsbuildinfo` or `./node_modules/.tmp/tsconfig.node.tsbuildinfo`; otherwise `tsc -b --noEmit` writes both files into `web/`, where Git does not ignore them.
- `web/vite.config.ts`: uses `@vitejs/plugin-react` and `@tailwindcss/vite`, sets `resolve.alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) }`. Only when `command === "serve"`, reads `../docker/shared/nginx/certs/axongw.local.crt` and `axongw.local.key` (throwing a clear error naming `./cert.sh setup` if missing) and configures `server: { host: "axongw.local", port: 44415, strictPort: true, https: { cert, key } }`. Never touches certs during `build`.
- `web/vitest.config.ts`: merges alias and React plugin, sets `test: { environment: "jsdom", setupFiles: ["./src/test/setup.ts"], restoreMocks: true, clearMocks: true }`.
- `web/eslint.config.js`: flat config with `@eslint/js`, `typescript-eslint.configs.strict`, `eslint-plugin-react-hooks` (flat recommended), `eslint-plugin-react-refresh` (vite preset), `eslint-config-prettier`, ignoring `dist/`, `coverage/`, `src/api/schema.d.ts`, and `public/theme-init.js`.
- `web/.prettierrc.json`: `{ "semi": true, "singleQuote": false, "tabWidth": 2, "trailingComma": "all", "printWidth": 100, "endOfLine": "auto", "plugins": ["prettier-plugin-tailwindcss"] }`.
- `web/.prettierignore`: ignores `dist`, `coverage`, `pnpm-lock.yaml`, `src/api/schema.d.ts`, `src/styles/tokens.css`, `public/axon-*.svg`.
- `web/src/test/setup.ts`: imports `@testing-library/jest-dom/vitest`, calls `cleanup()` in `afterEach`, and provides a default `window.matchMedia` stub when jsdom lacks one.

- [ ] **Step 3: Write failing tests for `theme-init.js`, `ThemeProvider`, and design-system components**

Create:

- `web/src/theme/theme-init.test.ts`:
  - `theme_init_defaults_to_system_dark_and_light`: runs `web/public/theme-init.js` via `new Function` in jsdom; with no stored key and `prefers-color-scheme: light` false sets `data-theme="dark"`, with `prefers-color-scheme: light` true sets `data-theme="light"`.
  - `theme_init_applies_explicit_stored_preference_and_ignores_invalid`: `"light"` -> `light`, `"dark"` -> `dark`, `"bogus"` -> resolves via system media query.
  - `theme_init_survives_throwing_local_storage`: replaces `window.localStorage` getter with one throwing `DOMException("denied", "SecurityError")`; script does not throw and sets `data-theme` from media query.
- `web/src/theme/theme.test.tsx`:
  - `theme_provider_persists_preference_and_tracks_live_system_changes`: starts at `system`, toggles to `light` and writes `axon.theme = "light"` to `localStorage`, toggles back to `system`, fires a `change` event on the mocked `MediaQueryList` switching from dark to light, and verifies `document.documentElement.dataset.theme` updates live and `aria-pressed` updates on `ThemeSwitcher`.
  - `theme_provider_survives_unavailable_storage`: with `localStorage.getItem` and `setItem` throwing `SecurityError`, renders `ThemeSwitcher` and switches themes in memory without throwing.
- `web/src/styles/app-css.test.ts`:
  - `app_css_imports_tailwind_before_tokens`: reads `web/src/styles/app.css` with `node:fs` and asserts that `@import "tailwindcss"` comes before `@import "./tokens.css" layer(components)`.
- `web/src/components/components.test.tsx`:
  - `env_chip_marks_production_with_warning_glyph_only`: `production` renders `▲` and `production`; `development` and `qa` render their name with no `▲`.
  - `status_badge_renders_glyph_word_and_optional_meta`: checks `serving` (`◆`), `ok` (`●`), `warn` (`▲`), `down` (`✕`), `idle` (`○`) plus `meta`.
  - `problem_alert_translates_code_and_shows_mono_metadata`: given `code: "unauthenticated"`, `requestId: "req-42"`, renders the translated `en-US` message plus `unauthenticated` and `req-42` in `.label-mono`.

- [ ] **Step 4: Run tests to verify they fail**

Run in `web/`: `pnpm run test`.
Expected: FAIL (missing modules / files).

- [ ] **Step 5: Implement HTML shell, `theme-init.js`, `config.json`, `app.css`, theme, i18n, and UI primitives**

Create:

- `web/public/config.json`: `{"API_BASE_URL":"https://axongw.local:44410","ENV":"development"}\n`.
- `web/public/theme-init.js`: self-contained IIFE (ES5/strict, zero dependencies) that reads `localStorage.getItem("axon.theme")` inside `try/catch`, accepts only `"light"` or `"dark"` (else `"system"`), resolves `"system"` through `window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark"` (default `"dark"` if `matchMedia` throws/missing), and sets `document.documentElement.setAttribute("data-theme", resolved)`.
- `web/index.html`: `<html lang="en-US">`, `<meta charset="UTF-8">`, `<meta name="viewport" content="width=device-width, initial-scale=1.0">`, `<link rel="icon" type="image/svg+xml" href="/axon-mark.svg">`, `<title>axon</title>`, `<script src="/theme-init.js"></script>` in `<head>`, `<div id="root"></div>`, `<script type="module" src="/src/main.tsx"></script>`. Zero inline scripts.
- `web/src/styles/app.css`:
  - `@import "tailwindcss";` and then `@import "./tokens.css" layer(components);`, in this order.
  - `@theme inline` mapping every color, font, radius, spacing, layout, and `shadow-float` variable from `tokens.css`, plus `--font-weight-medium: 550` (the `body-strong` weight), because Tailwind's `font-medium` is 500.
  - Base layer rules: `color-scheme` per `[data-theme]`, `html, body, #root` background/text/font, `:focus-visible` (`2px solid var(--focus)`, `2px` offset), `tabular-nums` on `.metric`, `.metric-lg`, `time`, `.eyebrow` uppercase, `prefers-reduced-motion: reduce`, and `@media (pointer: coarse)` enforcing `min-height: 44px` on `.ax-touch` interactive controls (buttons, inputs, nav items, segmented controls).
- `web/src/lib/utils.ts`: `cn` combining `clsx` and `tailwind-merge`.
- `web/src/theme/use-theme.ts`: the context, types, `THEME_STORAGE_KEY`, `resolveTheme` and `useTheme` (which throws outside a provider).
- `web/src/theme/theme.tsx`: storage-safe `ThemeProvider`, syncing `data-theme` on `document.documentElement` and subscribing to `matchMedia("(prefers-color-scheme: light)")` when preference is `"system"`.
- `web/src/i18n/index.ts` and `web/src/i18n/locales/en-US.json`: complete `en-US` translations including every one of the 21 `ErrorCode` keys in `schema.d.ts`, plus `network_error`, `wrong_api_key`, `sign_in`, `pending`, `disabled`, `shell`, `theme`, `bootstrap`, and `common` keys (plain, calm, sentence case, addressing user as "you" and product as "axon").
- `web/src/components/ui/{button,input,sheet,tooltip,toaster}.tsx`, `brand/axon-logo.tsx`, `status/{env-chip,status-badge}.tsx`, `theme/theme-switcher.tsx`, `feedback/problem-alert.tsx`: built strictly to the design system (1px hairlines, `line-strong` on inputs, no shadows except `shadow-float` on Sheet/Tooltip/Toaster, `accent` primary button with `on-accent` text, Lucide 16 px icons / 20 px on mobile).
- `web/src/main.tsx`: minimal entry rendering `<ThemeProvider>` so `vite build` succeeds at Task 1's end.

- [ ] **Step 6: Run tests, full `js check`, and artifact checks**

Run:

```bash
./js.sh check
(cd backend && cargo xtask openapi --check && cargo xtask tokens --check)
```

Verify `web/dist/index.html` contains zero inline `<script>` tags (only `<script src="/theme-init.js">` and `<script type="module" ... src="/assets/...">`), and `web/dist/assets/` contains all 3 hashed `.woff2` files and the built CSS retains `[data-theme="light"]` and `.heading-1`. In the built CSS, the first `@layer theme` block comes before `@layer base`, which comes before `@layer components`, and `--font-weight-medium` is `550`. `git status --short web/` lists no `*.tsbuildinfo` and no `pnpm-workspace.yaml`.
Expected: all tests and checks PASS.

- [ ] **Step 7: Commit**

Commit: `feat(web): scaffold React toolchain, tokens theme, i18n and UI primitives` (staging `web/`).

---

### Task 2: Runtime configuration, typed API client, problem+json errors, and 401 single-flight middleware

**Files:**

- Create: `web/src/config/runtime.ts`, `web/src/api/problem.ts`, `web/src/api/client.ts`
- Create: `web/src/config/runtime.test.ts`, `web/src/api/problem.test.ts`, `web/src/api/client.test.ts`

**Interfaces:**

- Consumes: `web/src/api/schema.d.ts` (`paths`, `components["schemas"]["AuthConfig"]`, `components["schemas"]["Problem"]`, `components["schemas"]["ErrorCode"]`).
- Produces:
  - `web/src/config/runtime.ts`:
    ```ts
    export type AppEnv = "development" | "qa" | "production";
    export interface RuntimeConfig {
      apiBaseUrl: string;
      env: AppEnv;
    }
    export type AuthConfig = components["schemas"]["AuthConfig"];
    export interface BootstrapConfig {
      runtime: RuntimeConfig;
      auth: AuthConfig;
    }
    export async function loadRuntimeConfig(
      fetchFn?: typeof fetch,
    ): Promise<RuntimeConfig>;
    export async function loadAuthConfig(
      apiBaseUrl: string,
      fetchFn?: typeof fetch,
    ): Promise<AuthConfig>;
    export async function loadBootstrapConfig(
      fetchFn?: typeof fetch,
    ): Promise<BootstrapConfig>;
    ```
  - `web/src/api/problem.ts`:
    ```ts
    export type ApiErrorCode =
      | components["schemas"]["ErrorCode"]
      | "network_error"
      | "unknown";
    export class ApiProblemError extends Error {
      readonly status: number;
      readonly code: ApiErrorCode;
      readonly title: string;
      readonly requestId: string | null;
      readonly detail: string | null;
      readonly teams: string[] | null;
      readonly retryAfterSeconds: number | null;
    }
    export function toApiProblemError(
      body: unknown,
      response?: Response,
    ): ApiProblemError;
    export function toNetworkProblemError(): ApiProblemError; // status 0, code "network_error"
    export function isApiProblemError(value: unknown): value is ApiProblemError;
    ```
  - `web/src/api/client.ts`:
    ```ts
    export type AxonApiClient = ReturnType<typeof createClient<paths>>;
    export interface ApiClientOptions {
      baseUrl: string;
      getAccessToken: () => string | null;
      // The new token; null when the session is over; rejects when renewal could not be tried.
      renewSession: () => Promise<string | null>;
      onUnauthorized: () => void;
      fetch?: typeof fetch;
    }
    export function createApiClient(options: ApiClientOptions): AxonApiClient;
    ```

- [ ] **Step 1: Write failing unit tests for runtime config, problem parser, and HTTP middleware**

Create:

- `web/src/config/runtime.test.ts`:
  - `loads_valid_config_json_and_strips_trailing_slashes` (`"https://axongw.local:44410//"` -> `"https://axongw.local:44410"`, `cache: "no-store"` passed to `fetch`).
  - `rejects_invalid_env_and_non_http_api_base_url` (`staging`, `ftp://...`, missing fields).
  - `loads_oidc_and_api_key_auth_config_and_rejects_incomplete_oidc` (OIDC without `web_client_id` or `issuer` throws a descriptive error; `api_key` mode with `oidc: null` succeeds; 503 problem+json propagates `ApiProblemError` with `code` and `requestId`).
- `web/src/api/problem.test.ts`:
  - `parses_problem_json_with_request_id_detail_teams_and_retry_after`
  - `falls_back_to_x_request_id_header_when_body_omits_it`
  - `wraps_non_problem_responses_with_unknown_code_and_status`
  - `network_problem_error_has_status_zero_and_network_error_code`
- `web/src/api/client.test.ts`:
  - `attaches_bearer_token_when_present_and_omits_when_null`
  - `retries_post_with_json_body_after_single_401_renewal`: sends `POST /api/v1/teams` with `{"name":"core"}`; first response is `401`; `renewSession` returns `"token-2"`; retry sends `Authorization: Bearer token-2` AND exact JSON body `{"name":"core"}`, succeeds with `201`.
  - `concurrent_401s_share_one_renewal_call`: fires 3 requests in parallel with `"token-1"`; all 3 receive `401`; `renewSession` is called **once**; all 3 retry with `"token-2"` and succeed.
  - `late_401_with_stale_token_reuses_rotated_token_without_second_renewal`: request A and B start with `"token-1"`; A gets `401` and rotates token to `"token-2"` (so `getAccessToken()` now returns `"token-2"`); B then finishes with `401`; `renewSession` is NOT called a second time and B retries directly with `"token-2"`.
  - `calls_on_unauthorized_when_renewal_returns_null_or_retry_still_401`: verifies no infinite retry loop (at most 1 retry per request), `onUnauthorized` is called, and the `401` problem+json response is returned to the caller.
  - `rejected_renewal_propagates_without_on_unauthorized`: two concurrent requests get `401` and `renewSession` rejects with `toNetworkProblemError()`; both calls reject with that error, `renewSession` is called once, `onUnauthorized` is never called, and a later `401` calls `renewSession` again.
  - `does_not_renew_when_original_request_had_no_authorization_header`: public route returning `401` never triggers renewal or `onUnauthorized`.

- [ ] **Step 2: Run tests to verify they fail**

Run in `web/`: `pnpm exec vitest run src/config src/api`.
Expected: FAIL.

- [ ] **Step 3: Implement `runtime.ts`, `problem.ts`, and `client.ts`**

Implementation details:

- `runtime.ts`: validate `API_BASE_URL` with `new URL(...)` allowing only `http:` or `https:`, strip trailing `/` from the URL string, validate `ENV` in `["development", "qa", "production"]`. `loadAuthConfig` calls `${apiBaseUrl}/api/v1/auth/config` (`cache: "no-store"`), parses problem+json on non-2xx into `ApiProblemError`, validates `mode` (`"oidc"` or `"api_key"`), and in `"oidc"` mode requires non-empty `oidc.issuer` and `oidc.web_client_id`.
- `problem.ts`: extracts fields safely from RFC 9457 body, falls back to `response?.headers.get("x-request-id")`, parses numeric `Retry-After` header. `toNetworkProblemError()` builds the error for a request that got no usable answer.
- `client.ts`:
  - Uses `WeakMap<Request, { clone: Request; token: string }>` populated in `onRequest` before `fetch` executes, and `WeakSet<Request>` for already-retried requests.
  - Maintains `let renewalInFlight: Promise<string | null> | null = null`.
  - On `response.status === 401` for a tracked non-retried request:
    1. Check `const latest = getAccessToken()`. If `latest && latest !== entry.token`, reuse `latest` directly without calling `renewSession()`.
    2. Otherwise await `renewalInFlight ??= renewSession().finally(() => { renewalInFlight = null; })`.
    3. If it resolves to `null`, call `onUnauthorized()` and return `response`. If it rejects, let the error propagate to the caller and do not call `onUnauthorized()`.
    4. Clone `entry.clone`, set `Authorization: Bearer ${nextToken}`, add to `retried`, send via the configured `fetch` (`options.fetch ?? globalThis.fetch`). If the retry returns `401`, call `onUnauthorized()`. Return the retry response.

- [ ] **Step 4: Run tests and checks**

Run in `web/`:

```bash
pnpm run typecheck
pnpm run lint
pnpm run format:check
pnpm run build
pnpm exec vitest run src/config src/api
```

Expected: all PASS, and Vitest lists only the files under `src/config/` and `src/api/`.

- [ ] **Step 5: Commit**

Commit: `feat(web): add runtime config, problem parser and single-flight API client` (staging `web/src/config/`, `web/src/api/`).

---

### Task 3: Auth state machine (OIDC PKCE with `prompt=none` reload + `api_key` mode)

**Files:**

- Create: `web/src/auth/storage.ts`, `web/src/auth/oidc.ts`, `web/src/auth/auth-context.ts`, `web/src/auth/auth-provider.tsx`
- Create: `web/src/auth/oidc-auth.test.tsx`, `web/src/auth/api-key-auth.test.tsx`

**Interfaces:**

- Consumes: `BootstrapConfig`, `createApiClient`, `ApiProblemError`, `isApiProblemError`, `toNetworkProblemError`, `components["schemas"]["Me"]`, `oidc-client-ts`, `@tanstack/react-query` (`useQueryClient`).
- Produces:
  - `web/src/auth/storage.ts`:
    ```ts
    export const API_KEY_STORAGE_KEY = "axon.api_key";
    export const OIDC_SILENT_ATTEMPT_KEY = "axon.oidc.silent_attempt";
    export const OIDC_SIGNED_OUT_KEY = "axon.oidc.signed_out";
    export function safeSessionGet(key: string): string | null;
    export function safeSessionSet(key: string, value: string): void;
    export function safeSessionRemove(key: string): void;
    export function createSafeSessionStorage(): Storage;
    export function sanitizeReturnTo(raw: string | null | undefined): string;
    ```
  - `web/src/auth/oidc.ts`:
    ```ts
    export interface OidcRedirectState {
      returnTo: string;
      silentAttempt?: boolean;
    }
    export interface OidcUserLike {
      access_token: string;
      refresh_token?: string | null;
      id_token?: string | null;
      expired?: boolean;
      state?: unknown;
    }
    export interface OidcUserManagerLike {
      getUser(): Promise<OidcUserLike | null>;
      signinRedirect(args?: {
        prompt?: string;
        state?: OidcRedirectState;
      }): Promise<void>;
      signinRedirectCallback(url?: string): Promise<OidcUserLike>;
      signinSilent(): Promise<OidcUserLike | null>;
      revokeTokens(types?: ("access_token" | "refresh_token")[]): Promise<void>;
      removeUser(): Promise<void>;
      signoutRedirect(args?: { id_token_hint?: string }): Promise<void>;
    }
    export function createOidcUserManager(
      oidcConfig: NonNullable<AuthConfig["oidc"]>,
      origin?: string,
    ): UserManager;
    export function isSilentLoginError(error: unknown): boolean;
    export function isRefreshRefused(error: unknown): boolean;
    export function readRedirectState(value: unknown): OidcRedirectState; // sanitized; "/" when absent
    ```
  - `web/src/auth/auth-context.ts`:

    ```ts
    export type AuthState =
      | { status: "bootstrapping" }
      | { status: "redirecting" }
      | {
          status: "unauthenticated";
          error: ApiProblemError | string | null;
          returnTo: string;
        }
      | { status: "loading_profile" }
      | { status: "authenticated"; me: Me }
      | { status: "pending"; me: Me }
      | { status: "disabled"; problem: ApiProblemError | null }
      | { status: "error"; error: ApiProblemError };

    export interface AuthContextValue {
      bootstrap: BootstrapConfig;
      state: AuthState;
      apiClient: AxonApiClient;
      signInOidc: (returnTo?: string) => Promise<void>;
      signInApiKey: (key: string) => Promise<ApiProblemError | null>;
      completeOidcCallback: (url: string) => Promise<{
        ok: boolean;
        returnTo: string;
        silentFailure: boolean;
        error: string | null;
      }>;
      signOut: () => Promise<void>;
      refreshMe: () => Promise<void>;
    }

    export const AuthContext: Context<AuthContextValue | null>;
    export function useAuth(): AuthContextValue;
    ```

  - `web/src/auth/auth-provider.tsx` (its only export):
    ```ts
    export function AuthProvider(props: {
      bootstrap: BootstrapConfig;
      userManagerFactory?: (
        oidcConfig: NonNullable<AuthConfig["oidc"]>,
      ) => OidcUserManagerLike;
      fetch?: typeof fetch;
      initialPath?: string;
      children: ReactNode;
    }): JSX.Element;
    ```

- [ ] **Step 1: Write failing unit tests for storage helpers, OIDC mode, and `api_key` mode**

Create `web/src/auth/oidc-auth.test.tsx`:

- `storage_helpers_survive_throwing_session_storage`: `window.sessionStorage` throwing `SecurityError` never crashes `safeSessionGet`/`Set`/`Remove` or `createSafeSessionStorage()` (falls back to in-memory `Map`).
- `sanitize_return_to_allows_relative_paths_with_hash_and_rejects_external_urls`: accepts `"/invite#axi_123"`, `"/tokens?page=2"`, `"/"`; rejects `"https://evil.test"`, `"//evil.test/x"`, `"javascript:alert(1)"`, `"/auth/callback"`, `"/sign-in"`, returning `"/"`.
- `creates_user_manager_with_in_memory_tokens_session_state_and_no_iframes`: constructs a real `createOidcUserManager(...)` and inspects `manager.settings`: `userStore` wraps `InMemoryWebStorage`, `stateStore` wraps `sessionStorage`, `automaticSilentRenew === false`, `monitorSession === false`, `redirect_uri === "https://axongw.local:44415/auth/callback"`, `post_logout_redirect_uri === "https://axongw.local:44415"`, `response_type === "code"`, `scope === "openid profile email offline_access"`.
- `prompt_none_reload_does_not_loop_and_retries_on_next_reload` (each step mounts inside `<React.StrictMode>`):
  1. Mounts `AuthProvider` at `initialPath="/invite#axi_abc"` with fake manager returning `getUser() => null`: asserts `axon.oidc.silent_attempt === "1"` in `sessionStorage` and `signinRedirect` called with `{ prompt: "none", state: { returnTo: "/invite#axi_abc", silentAttempt: true } }`.
  2. Unmounts, then mounts a fresh `AuthProvider` with a new fake manager at `initialPath="/auth/callback"`, keeping only `sessionStorage`, as the top-level redirect does. Calls `completeOidcCallback("https://axongw.local:44415/auth/callback?error=login_required&state=s1")` where the fake manager throws an `ErrorResponse`-like `{ name: "ErrorResponse", error: "login_required", state: { returnTo: "/invite#axi_abc", silentAttempt: true } }`: asserts `axon.oidc.silent_attempt` is cleared from `sessionStorage`, `state.status === "unauthenticated"`, `state.returnTo === "/invite#axi_abc"`, and `signinRedirect` is NOT called again.
  3. Unmounts and remounts a fresh `AuthProvider` (simulating a later browser reload): asserts `signinRedirect({ prompt: "none", ... })` IS called once more.
- `interrupted_prompt_none_clears_marker_without_looping`: pre-seeds `sessionStorage.setItem("axon.oidc.silent_attempt", "1")`, mounts `AuthProvider`: clears the marker, lands on `unauthenticated`, and never calls `signinRedirect`.
- `boot_runs_once_under_strict_mode`, three cases inside `<React.StrictMode>`, each asserted after the effects and the `getUser()` promise settle:
  1. Fresh load: `signinRedirect` is called once, `axon.oidc.silent_attempt` is still `"1"`, and the status is `redirecting`.
  2. `axon.oidc.signed_out` pre-seeded: the marker is cleared, the status is `unauthenticated`, and `signinRedirect` is never called.
  3. `axon.oidc.silent_attempt` pre-seeded: the same result as case 2.
- `deduplicates_concurrent_callback_exchange_under_strict_mode`: wraps callback consumer in `<React.StrictMode>` and verifies `signinRedirectCallback` is called exactly once while both effects receive the resolved user.
- `refresh_skips_silent_renew_when_no_refresh_token_exists`: with a user lacking `refresh_token`, a 401 never calls `signinSilent()` and signs out cleanly; with a user holding `refresh_token`, a 401 calls `signinSilent()` once and retries with the rotated token.
- `unreachable_idp_during_renewal_keeps_the_session`: a `401` whose `signinSilent()` rejects with a `TypeError`, and again with `{ name: "ErrorResponse", error: "temporarily_unavailable" }`, rejects the request with code `network_error`; the status stays `authenticated` and neither `removeUser()` nor `signoutRedirect` runs. The next `401` renews successfully.
- `concurrent_refused_renewals_sign_out_once`: three concurrent requests get `401` and `signinSilent()` rejects with `{ name: "ErrorResponse", error: "invalid_grant" }`; `revokeTokens`, `removeUser()` and `signoutRedirect` each run once.
- `sign_out_revokes_refresh_token_and_prevents_immediate_bounce`: calls `signOut()`, asserts `revokeTokens(["refresh_token"])`, `removeUser()`, `axon.oidc.signed_out === "1"`, and `signoutRedirect({ id_token_hint })`; repeats with `revokeTokens` rejecting and verifies `removeUser()` and `signoutRedirect` still run; remounting with `axon.oidc.signed_out === "1"` clears it and lands on `unauthenticated` without calling `signinRedirect`.
- `maps_403_account_disabled_from_me_to_disabled_state`: `GET /api/v1/me` returning `403` `account_disabled` transitions to `status: "disabled"` carrying the `ApiProblemError`.
- `keeps_error_state_with_retry_on_503_from_me`: `GET /api/v1/me` returning `503` `service_unavailable` transitions to `status: "error"`, does NOT call `removeUser()`, and `refreshMe()` recovers to `authenticated` on the next `200`.

Create `web/src/auth/api-key-auth.test.tsx`:

- `stores_local_key_in_session_storage_only_never_local_storage`: `signInApiKey("axk_valid...")` succeeds on `GET /api/v1/me`, writes `axon.api_key` to `sessionStorage`, leaves `localStorage` completely empty, and reaches `authenticated`.
- `wrong_key_returns_401_and_does_not_persist`: `GET /api/v1/me` returns `401` `unauthenticated` with `request_id`; `signInApiKey` returns the `ApiProblemError`, writes nothing to `sessionStorage`, and keeps `status: "unauthenticated"`.
- `restores_valid_key_on_reload_and_clears_invalid_key`: pre-seeding `sessionStorage` with a valid key boots into `authenticated`; pre-seeding an invalid key clears `sessionStorage` and lands on `unauthenticated`.
- `sign_out_clears_session_storage_and_query_cache`: confirms `axon.api_key` is removed and React Query cache is cleared.

- [ ] **Step 2: Run tests to verify they fail**

Run in `web/`: `pnpm exec vitest run src/auth`.
Expected: FAIL.

- [ ] **Step 3: Implement `storage.ts`, `oidc.ts`, `auth-context.ts`, and `auth-provider.tsx`**

Key implementation rules:

- `storage.ts`: wrap every `window.sessionStorage` access in `try/catch`; `createSafeSessionStorage()` returns a `Storage`-compatible wrapper around `window.sessionStorage` that transparently falls back to an in-memory `Map` if `sessionStorage` throws. `sanitizeReturnTo` requires starting with `/`, not `//`, and rejects `/auth/callback` and `/sign-in` (so signing in never bounces back to sign-in).
- `oidc.ts`:
  - `createOidcUserManager` sets `authority: oidcConfig.issuer`, `client_id: oidcConfig.web_client_id`, `redirect_uri: ${origin}/auth/callback`, `post_logout_redirect_uri: ${origin}`, `response_type: "code"`, `scope: oidcConfig.scopes.join(" ")`, `userStore: new WebStorageStateStore({ store: new InMemoryWebStorage() })`, `stateStore: new WebStorageStateStore({ store: createSafeSessionStorage() })`, `automaticSilentRenew: false`, `monitorSession: false`, `revokeTokenTypes: ["refresh_token"]`.
  - `isSilentLoginError(error)` checks `error` property (or URL `?error=`) against `login_required`, `interaction_required`, `consent_required`, `account_selection_required`.
  - `isRefreshRefused(error)` is true for an `ErrorResponse` (`name === "ErrorResponse"`) whose `error` is neither `server_error` nor `temporarily_unavailable`. Anything else (a network failure, a timeout, a non-JSON answer) is not a refusal.
  - `readRedirectState(value)` validates the shape of `user.state` or `error.state` and passes `returnTo` through `sanitizeReturnTo`.
- `auth-context.ts`: the context, its types and `useAuth` (which throws outside a provider).
- `auth-provider.tsx`:
  - Runs boot through a ref that holds its promise (`bootRef.current ??= boot()`), with no cancelling cleanup, so StrictMode's second effect run neither repeats nor aborts it.
  - `completeOidcCallback` takes `returnTo` and `silentAttempt` from `readRedirectState(user.state)` or `readRedirectState(error.state)`.
  - `renewSession()` resolves to `null` without a `refresh_token` or when `isRefreshRefused(error)`, and otherwise rejects with `toNetworkProblemError()`, leaving the user and the token ref untouched.
  - Holds access token in a `useRef<string | null>` synchronized with the active session so `apiClient`'s `getAccessToken` always reads the latest token synchronously without stale closures.
  - Deduplicates `completeOidcCallback(url)` in a `Map<string, Promise<...>>` ref/module cache keyed by `url` so React 19 `<StrictMode>` double mounts share one code exchange.
  - `signOut()` and `onUnauthorized()` share one in-flight promise, and `onUnauthorized()` returns at once when no session is left. The shared routine reads `id_token` before it removes the user, clears token ref, clears `queryClient.clear()`, and for OIDC runs best-effort `revokeTokens(["refresh_token"])` -> `removeUser()` -> sets `OIDC_SIGNED_OUT_KEY` -> `signoutRedirect({ id_token_hint })` (catching missing `end_session_endpoint` and falling back to `unauthenticated`).
  - Never calls `signinSilent()` unless `user.refresh_token` is truthy.

- [ ] **Step 4: Run tests and checks**

Run in `web/`:

```bash
pnpm run typecheck
pnpm run lint
pnpm run format:check
pnpm run build
pnpm exec vitest run src/auth
```

Expected: all PASS, and Vitest lists only the files under `src/auth/`.

- [ ] **Step 5: Commit**

Commit: `feat(web): implement OIDC PKCE and api_key authentication state machine` (staging `web/src/auth/`).

---

### Task 4: Router, route guards, sign-in & status screens, and responsive application shell

**Files:**

- Create: `web/src/routes/guards.tsx`, `web/src/router.tsx`
- Create: `web/src/components/shell/{nav-items.ts,sidebar.tsx,mobile-nav.tsx,app-shell.tsx}`
- Create: `web/src/pages/{bootstrap-error,sign-in,auth-callback,pending,disabled,home,section-placeholder,not-found}-page.tsx`
- Create: `web/src/App.tsx`
- Modify: `web/src/main.tsx`
- Create: `web/src/test/msw/{server.ts,handlers.ts}`, `web/src/test/render.tsx`, `web/src/App.test.tsx`

**Interfaces:**

- Consumes: `AuthProvider`, `useAuth`, `loadBootstrapConfig`, `ThemeProvider`, `ThemeSwitcher`, `AxonLockup`, `AxonMark`, `EnvChip`, `StatusBadge`, `ProblemAlert`, `Button`, `Input`, `Field`, `Sheet`, `Tooltip`, `Toaster`, `useQuery`.
- Produces:
  - Route map in `web/src/router.tsx` (`createAppRoutes()` shared by `createBrowserRouter` in production and `createMemoryRouter` in tests):
    - `/sign-in` (`SignInPage`)
    - `/auth/callback` (`AuthCallbackPage`)
    - `/pending` (`RequirePending` -> `PendingPage`)
    - `/disabled` (`RequireDisabled` -> `DisabledPage`)
    - `/` (`RequireActive` -> `AppShell`):
      - index -> `HomePage`
      - `profile` -> `SectionPlaceholderPage` (with `ThemeSwitcher` + Sign out)
      - `tokens` -> `SectionPlaceholderPage`
      - `teams` -> `SectionPlaceholderPage`
      - `admin/users` (`RequireAdmin`) -> `SectionPlaceholderPage`
      - `admin/audit` (`RequireAdmin`) -> `SectionPlaceholderPage`
      - `*` -> `NotFoundPage`
  - `AppShell` navigation items (Contract 04):
    - Primary: `Home` (`/`), `Tokens` (`/tokens`), `Teams` (`/teams`)
    - Admin group (`me.user.role === "admin"` only): `Users` (`/admin/users`, with pending count badge from `GET /api/v1/admin/users?status=pending&page_size=1` `total`), `Audit` (`/admin/audit`)
    - Profile link (`/profile`) in sidebar user card and in mobile "More" sheet.

- [ ] **Step 1: Set up MSW v3 test server, fixtures, and failing component/route-guard tests**

Create `web/src/test/msw/handlers.ts` and `web/src/test/msw/server.ts` (`setupServer` from `msw/node`, `http` and `HttpResponse` from `msw`, wired in `App.test.tsx` with `beforeAll`/`afterEach`/`afterAll`, so the shared `setup.ts` and the earlier suites stay unchanged), with factory fixtures for `AuthConfig` (`oidc` and `api_key`), `Me` (active member, active admin, pending user with joined teams), `403 account_disabled` problem, `401 unauthenticated` problem, and `UserPage` for `GET /api/v1/admin/users?status=pending&page_size=1`.

Create `web/src/test/render.tsx` mounting `QueryClientProvider` (with `retry: false`), `ThemeProvider`, `AuthProvider` (with injectable fake `OidcUserManagerLike`), and `createMemoryRouter(createAppRoutes(), { initialEntries })`.

Create `web/src/App.test.tsx` covering every C2 screen and route guard:

- `signed_out_oidc_redirects_to_sign_in_and_starts_idp_flow`: visiting `/tokens` after `prompt=none` returns `login_required` lands on `/sign-in`, renders lockup, `EnvChip`, `ThemeSwitcher`, and one "Sign in" button; clicking it calls `signinRedirect({ state: { returnTo: "/tokens" } })`.
- `signed_out_api_key_shows_wrong_key_on_401_and_signs_in_with_valid_key`: in `api_key` mode renders key input (`type="password"`), submitting a bad key displays translated wrong-key text plus `unauthenticated` and `request_id` in `.label-mono`; submitting the valid key lands in the shell with key stored in `sessionStorage` only.
- `pending_user_sees_joined_teams_refreshes_and_enters_shell_when_approved`: visiting `/` redirects to `/pending`, lists the teams from `me.teams`, clicking "Check status" calls `GET /api/v1/me` again; once the MSW handler flips status to `active`, user enters the shell automatically. Sign out button triggers sign-out.
- `disabled_user_from_403_sees_disabled_screen_and_cannot_enter_shell`: `GET /api/v1/me` returning `403` `account_disabled` redirects to `/disabled`, displays explanation, `account_disabled`, `request_id`, and Sign out button; navigating to `/` stays on `/disabled`.
- `active_member_sees_shell_without_admin_nav_and_admin_routes_are_guarded`: renders Home, Tokens, Teams, user card (`member · oidc`), hides Admin group, and navigating to `/admin/users` or `/admin/audit` redirects to `/`.
- `active_admin_sees_admin_group_pending_count_and_production_env_chip`: fetches `GET /api/v1/admin/users?status=pending&page_size=1` returning `total: 3`, displays `3` badge next to `Users`, shows `Audit`, displays `▲` in `EnvChip` for `production`, and allows opening `/admin/users` and `/admin/audit`.
- `mobile_more_sheet_exposes_admin_profile_theme_and_sign_out`: opens the mobile "More" sheet trigger and asserts Admin links (for admin), Profile, labeled ThemeSwitcher, and Sign out are rendered inside the sheet.
- `bootstrap_error_screen_shows_problem_and_recovers_on_retry`: initial `/config.json` or `/api/v1/auth/config` fails (`503`), shows `BootstrapErrorPage` with Retry button; clicking Retry after MSW recovers renders `/sign-in`.

- [ ] **Step 2: Run tests to verify they fail**

Run in `web/`: `pnpm exec vitest run src/App.test.tsx`.
Expected: FAIL.

- [ ] **Step 3: Implement guards, status pages, shell, router, `App.tsx`, and `main.tsx`**

Key implementation details:

- **Layout breakpoints (Contract 04 & Design System):**
  - `>= 960px` (`min-[960px]:...`): 248 px (`w-[var(--sidebar-width)]`) expanded left sidebar (`AxonLockup`, `EnvChip`, Primary + Admin nav with labels and pending count, compact `ThemeSwitcher`, user card linking to `/profile`, Sign out action).
  - `600px–959px` (`min-[600px]:max-[959px]:...`): 64 px (`w-[var(--rail-width)]`) collapsed rail (`AxonMark` 36 px, icon-only links wrapped in Radix `Tooltip`, pending count dot/badge, compact footer controls).
  - `< 600px` (`max-[599px]:...`): 56 px top bar (`AxonMark` 24 px, active route title, `EnvChip`) + fixed bottom nav bar (`Home`, `Tokens`, `Teams`, `More`; 20 px Lucide icons, ≥ 44 px touch targets) + Radix `Sheet` (`rounded-t-[var(--radius-lg)]`, `bg-surface`, `border-line`, `shadow-float`) holding Admin group (admins only, with pending count), `Profile`, labeled `ThemeSwitcher`, and `Sign out`.
- **Active nav indicator:** `aria-current="page"`, `bg-accent-soft`, `text-ink`, `font-medium` (550, from the `--font-weight-medium` mapping of Task 1), 2 px `bg-accent` leading bar, icon in `text-accent`. Inactive items in `text-ink-muted` with hover `bg-raised text-ink`.
- **Pending count query:** `useQuery({ queryKey: ["admin", "users", "pending-count"], enabled: me.user.role === "admin", queryFn: ... })` calling `GET /api/v1/admin/users` with `query: { status: "pending", page_size: 1 }`; reads `data.total` and renders in `label-mono tabular-nums` when `> 0`.
- **Status screens (`SignInPage`, `PendingPage`, `DisabledPage`, `BootstrapErrorPage`):** centered calm layout on `bg-ground` with `bg-surface` panel separated by `1px solid var(--line)` (no shadow), `AxonLockup`, `EnvChip`, and `ThemeSwitcher` in header, responsive from 360 px wide.
- **`main.tsx`:** imports `./i18n`, `./styles/app.css`, mounts `<React.StrictMode><App /></React.StrictMode>` where `App` runs `loadBootstrapConfig()` before rendering `AuthProvider` and `RouterProvider` (rendering a minimal loading state on `bg-ground` while bootstrapping and `BootstrapErrorPage` on failure).

- [ ] **Step 4: Run tests and checks**

Run in `web/`:

```bash
pnpm run typecheck
pnpm run lint
pnpm run format:check
pnpm run build
pnpm exec vitest run src/App.test.tsx
```

Expected: all PASS, and Vitest lists only `src/App.test.tsx`. If this task had to change a file of Tasks 1 to 3, add that area's test path to the command.

- [ ] **Step 5: Commit**

Commit: `feat(web): add router guards, sign-in and status screens, and responsive shell` (staging `web/`).

---

### Task 5: `docker/web.Dockerfile` Node build, smoke/script checks, notices, docs, and verification file

**Files:**

- Modify: `docker/web.Dockerfile`, `docker/ci/smoke.sh`, `tests/scripts/test_docker_files.sh`
- Delete: `docker/web/placeholder/index.html`
- Modify: `THIRD_PARTY_NOTICES.md`, `README.md`, `AGENTS.md`, `docs/contracts/03. Infrastructure and tooling.md`
- Create: `docs/plans/2026-12-26-c2-web-scaffold-sign-in-and-shell-verification.md`

**Interfaces:**

- Consumes: `web/.nvmrc`, `web/package.json`, `web/pnpm-lock.yaml`, `web/`, `docker/web/web.conf.template`, `docker/web/30-axon-web.sh`.
- Produces:
  - `docker/web.Dockerfile` keeping stage name `build` and `/dist/` output path into `nginx:alpine`, installing `pnpm@12.30.1` in `node:26.15.0-slim`, running `pnpm install --frozen-lockfile` and `pnpm run build`, and removing `/dist/config.json` so `30-axon-web.sh` is the sole producer of `/config.json` at container startup.
  - `tests/scripts/test_docker_files.sh` `node_and_pnpm_versions_match` test pinning `web/.nvmrc` and `web/package.json` `packageManager` to `docker/web.Dockerfile`.

- [ ] **Step 1: Add the failing version-parity test to `tests/scripts/test_docker_files.sh`**

Add `node_and_pnpm_versions_match` to `tests/scripts/test_docker_files.sh`:

- Reads Node version from `web/.nvmrc` and asserts `docker/web.Dockerfile` has `^FROM node:${node_ver}-slim AS build$`.
- Reads pnpm version from `web/package.json` `"packageManager": "pnpm@<ver>"` and asserts `docker/web.Dockerfile` installs `pnpm@${pnpm_ver}` and copies `/dist/` into `/usr/share/nginx/html/`.

Run `bash tests/scripts/run.sh test_docker_files.sh`.
Expected: FAIL on `node_and_pnpm_versions_match`.

- [ ] **Step 2: Replace the build stage in `docker/web.Dockerfile` and remove `docker/web/placeholder/`**

Update `docker/web.Dockerfile`:

```dockerfile
# syntax=docker/dockerfile:1

FROM node:26.15.0-slim AS build
ENV CI=true
WORKDIR /src/web
RUN npm install -g pnpm@12.30.1
COPY web/package.json web/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY web/ ./
RUN pnpm run build && cp -r dist /dist && rm -f /dist/config.json

FROM nginx:alpine
COPY --from=build /dist/ /usr/share/nginx/html/
COPY docker/web/web.conf.template /etc/axon-web/web.conf.template
COPY --chmod=755 docker/web/30-axon-web.sh /docker-entrypoint.d/30-axon-web.sh
EXPOSE 8082
HEALTHCHECK --interval=5s --timeout=3s --start-period=5s --retries=5 CMD ["curl", "-fsS", "-o", "/dev/null", "http://127.0.0.1:8082/config.json"]
```

Delete `docker/web/placeholder/index.html`.

- [ ] **Step 3: Strengthen `docker/ci/smoke.sh` for the built SPA**

In `docker/ci/smoke.sh`, after `check_web_page "web /assets/missing.js" "/assets/missing.js" 404`, fetch `/` body and assert:

1. No inline `<script>` tag exists (every `<script` tag carries a `src=` attribute), matching `script-src 'self'`.
2. Extract the first `/assets/...` JS or CSS path from `/` and assert it returns `200` with `Cache-Control: public, max-age=31536000, immutable`.
3. Fetch `/theme-init.js` and assert `200` with `Cache-Control: no-cache`.

- [ ] **Step 4: Update `THIRD_PARTY_NOTICES.md`, `README.md`, `AGENTS.md`, Contract 03, and create the C2 `-verification.md`**

- `THIRD_PARTY_NOTICES.md`:
  - Fill `## Icons` with Lucide (`lucide-react`, ISC License, upstream `https://github.com/lucide-icons/lucide`, full ISC license text).
  - Fill `## Web components` with shadcn/ui (`web/src/components/ui/`, MIT License, upstream `https://github.com/shadcn-ui/ui`).
- `README.md`:
  - Add `web/` to `### Repository layout` and add `./js.sh install`, `pnpm dev` (in `web/`, after `./cert.sh setup`), and `./js.sh check` / `./js.sh audit` to `## Development checks`.
- `AGENTS.md`:
  - Add `web/` (the React web client) to `## Layout`.
  - In `## Stack`, name the web client's stack (React, strict TypeScript, Vite, Tailwind CSS, shadcn/ui) and say that only the Flutter client still arrives with contract 04.
  - In `## Commands`, add `./js.sh install`, `./js.sh check` and the scoped `pnpm exec vitest run <path>` (in `web/`). The separate `web/AGENTS.md` stays with 04 C7.
- `docs/contracts/03. Infrastructure and tooling.md`:
  - In [Files](../contracts/03.%20Infrastructure%20and%20tooling.md#files) and [Images](../contracts/03.%20Infrastructure%20and%20tooling.md#images), note that `docker/web/` holds `web.conf.template` and `30-axon-web.sh` (the placeholder page was replaced by 04 C2).
- Create `docs/plans/2026-12-26-c2-web-scaffold-sign-in-and-shell-verification.md` with the live human checks required for the C2 exit:
  1. **Native Vite dev server (`oidc` mode):** with `./compose.sh up`, `cargo serve`, and `pnpm dev` in `web/`, open `https://axongw.local:44415`, sign in as `admin@axongw.dev` through Zitadel, land in the shell, reload the page (`prompt=none` restores the session without returning to `/sign-in`), verify in DevTools that `localStorage` holds only `axon.theme` and `sessionStorage` holds no access/refresh tokens, and sign out through Zitadel.
  2. **Refresh-token rotation (`oidc` mode; the C2 risk check of contract 04):** in the Zitadel console's default settings, note the OIDC access token lifetime, set it to a few minutes, and sign in again as `admin@axongw.dev`. After the token expires, switch to another tab and back so the pending count is fetched again. DevTools shows a `401` from the API, one `POST` to Zitadel's token endpoint with `grant_type=refresh_token` that returns a different `refresh_token`, and a successful retry, with no return to `/sign-in`. Let the token expire a second time and repeat, which proves that the rotated token was kept. Then restore the original lifetime.
  3. **Docker build (`oidc` mode):** stop the Vite dev server and `cargo serve` first, because the app profile uses their ports. With `./compose.sh build` and `./compose.sh up --app`, open `https://axongw.local:44415`, repeat Zitadel sign-in, reload, and sign-out, confirming zero CSP or console errors in DevTools and self-hosted WOFF2 fonts loaded from `'self'`.
  4. **`api_key` mode:** run the server with `AXON__AUTH__MODE=api_key`, confirm a mistyped key shows the wrong-key message with `unauthenticated` and a request id, confirm the vault key from `!ref/vault/development/axon.env` signs in and lands in the shell, confirm the key is stored in `sessionStorage` only (not `localStorage`), survives a tab reload, and clears on sign-out.
  5. **Responsive shell and theming:** verify desktop 248 px sidebar, `<960 px` 64 px rail with tooltips, `<600 px` bottom bar + More sheet down to 360 px wide, and System / Light / Dark switching with zero theme flash on reload.

- [ ] **Step 5: Run the full C2 exit verification suite**

Run:

```bash
./js.sh check
./js.sh audit
(cd backend && cargo xtask openapi --check && cargo xtask tokens --check)
bash tests/scripts/run.sh test_docker_files.sh
bash tests/scripts/run.sh test_web_entrypoint.sh
bash tests/scripts/run.sh test_js.sh
bash tests/scripts/run.sh test_docs.sh
bash docker/ci/check.sh
bash docker/ci/smoke.sh
MSYS_NO_PATHCONV=1 docker run --rm -v "$(pwd -W):/repo:ro" -w /repo lycheeverse/lychee:0.24.2 --offline --include-fragments --no-progress 'docs/*.md' 'docs/contracts/*.md'
```

Expected: every check exits `0`, `docker/ci/smoke.sh` builds and verifies the real React web image (including immutable hashed assets, `theme-init.js`, zero inline scripts, and CSP headers), and `lychee` reports `0 Errors`.

- [ ] **Step 6: Commit**

Commit: `feat(docker): build the React web app in web.Dockerfile` (staging `docker/web.Dockerfile`, `docker/web/placeholder/index.html`, `docker/ci/smoke.sh`, `tests/scripts/test_docker_files.sh`, `THIRD_PARTY_NOTICES.md`, `README.md`, `AGENTS.md`, `docs/contracts/03. Infrastructure and tooling.md`, `docs/plans/2026-12-26-c2-web-scaffold-sign-in-and-shell-verification.md`).

## Out of scope

- Full data-driven Home, Profile (with account deletion), Tokens, Teams with `/invite#<code>` and Pending "I have an invite" redemption, Admin Users (with ownerless teams), Admin Audit, and the opt-in Playwright Zitadel smoke flow: 04 C3.
- The `web` CI job, CodeQL JavaScript/TypeScript, and `web/AGENTS.md` / `web/CLAUDE.md`: 04 C7.
- CLI (`axon-cli`) and Flutter (`app/`): 04 C4–C6.

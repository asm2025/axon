# C3: Web Screens Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the data-driven web screens in `web/` — Home, Profile (with account deletion), Gateway Tokens, Teams and Invites (including `/invite#<code>`, Flutter deep links, and Pending "I have an invite"), Admin Users (including ownerless teams), Admin Audit, and the opt-in Playwright Zitadel smoke flow.

**Architecture:** Replace every C2 placeholder route in `web/src/router.tsx` with TanStack Query + typed `openapi-fetch` screens built on the C2a design-system controls (`Button`, `Field`, `StatusBadge`, `ProblemAlert`, `Sheet`, `DropdownMenu`) plus shared C3 primitives (`Dialog`, `ConfirmDialog`, `Select`, `Pagination`, `CopyButton`, `PageHeader`). A `RequireSignedIn` guard opens `/invite#<code>` to both `authenticated` and `pending` users while preserving the hash through OIDC sign-in; one-time secrets (created tokens and invite codes) live only in dialog component state and are wiped on close. Every table follows the design system's hairline-only, tabular-numeric rules and scrolls horizontally down to 360 px.

**Tech Stack:** React 19.3.1, TypeScript 5.9.3 (strict), Vite 8.4.6, Tailwind CSS 4.3.5, `radix-ui` 1.9.1 (`Dialog`, `AlertDialog`), `lucide-react` 1.96.0, `sonner` 2.0.8, `react-router` 8.5.5, `@tanstack/react-query` 5.108.9, `openapi-fetch` 0.17.0, `i18next` 27.2.16, Vitest 5.1.2, Testing Library, MSW 3.0.13, and `@playwright/test` (opt-in E2E smoke test, not in CI).

**Spec:** [Contract 04 C3](../contracts/04.%20Client%20shells.md#c3-web-screens), with [Web (`web/`)](../contracts/04.%20Client%20shells.md#web-web) and [Tests](../contracts/04.%20Client%20shells.md#tests). Design references: [Design system README](../design/system/README.md), [KeyVault](../design/system/components/KeyVault/README.md), [UsageAudit](../design/system/components/UsageAudit/README.md), [Input](../design/system/components/Input/README.md), [Button](../design/system/components/Button/README.md), and [StatusBadge](../design/system/components/StatusBadge/README.md).

## Carried-over work

Every open `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2026-12-26:

- **Pulled in:** none. No open `-deferred.md` entry has a C3 trigger.
- **Not C3:** `f2-deferred` (`aws-lc-sys` mobile builds) waits for 04 C5; `c2a-deferred` (LAN-reachable dev stack for physical phones) and `c2a-verification-deferred` (real touch device) wait for the user or 04 C5–C7; `f8-deferred` and `i8-deferred` wait for contract 05 or the first release.
- **Completed before C3:** `c2-verification-done` and `c2a-verification-done` are closed. `i4-verification` has partial fresh-machine Windows notes that do not block C3.
- **Handed off from C2 to C3:** the opt-in Playwright smoke flow against the dev stack with Zitadel (`docs/plans/2026-12-26-c2-web-scaffold-sign-in-and-shell.md` "Out of scope") is Task 9 below.

## Checked before planning

Checked on 2026-12-26 at `094d364`, on Windows:

- `web/src/api/schema.d.ts` already contains every C3 endpoint and schema: `/api/v1/me` (`GET`, `DELETE`), `/api/v1/tokens` (`GET`, `POST`), `/api/v1/tokens/{id}` (`DELETE`), `/api/v1/teams` (`GET`, `POST`), `/api/v1/teams/{id}` (`GET`, `PATCH`, `DELETE`), `/api/v1/teams/{id}/invites` (`GET`, `POST`), `/api/v1/teams/{id}/invites/{invite_id}` (`DELETE`), `/api/v1/teams/{id}/members/{user_id}` (`PATCH`, `DELETE`), `/api/v1/invites/inspect` (`POST`), `/api/v1/invites/redeem` (`POST`), `/api/v1/admin/users` (`GET`), `/api/v1/admin/users/{id}` (`GET`, `PATCH`, `DELETE`), `/api/v1/admin/teams/ownerless` (`GET`), `/api/v1/admin/teams/{id}/owners` (`POST`), `/api/v1/admin/teams/{id}/owners/{user_id}` (`DELETE`), `/api/v1/admin/teams/{id}` (`DELETE`), and `/api/v1/admin/audit` (`GET`). No backend or OpenAPI changes are needed.
- `Token.prefix` (`backend/crates/auth/src/codes.rs`) is already 12 characters (`axk_` plus 8 base62 chars), so rendering `${token.prefix}••••` produces `axk_1a2b3c4d••••` with no trailing characters.
- `clean_name` (`backend/crates/auth/src/names.rs`) trims names for both gateway tokens and teams and accepts 1 to 100 non-control characters. `MAX_LIVE_TOKENS` is 50 (`409 token_limit_reached`).
- `Users::update` (`backend/crates/auth/src/users.rs`) allows `pending → active`, `pending → disabled`, `active → disabled`, `disabled → active`, and role changes (`admin` ↔ `member`) on `active` or `disabled` users only (never `pending`).
- `AuditEvent` (`backend/crates/data/src/audit.rs`) defines 18 `AuditKind` variants. `details` carries `{"status": "..."}` for `user_provisioned`, `{"from": "...", "to": "..."}` for `role_changed` and `team_role_changed`, and `{}` otherwise. `audit_log` filters by `kind`, `from` (`>=`), `to` (`<`), `user` (`actor_id` or `subject_user_id` UUID), `page` (1-based), and `page_size` (1–100, default 50).
- After sign-in, `AuthCallbackPage` navigates straight to the saved `returnTo`, so a pending user keeps `/invite#<code>` as soon as that route admits pending users; the `RequireSignedIn` guard of Task 6 is what makes the flow work. `SignInPage` (`web/src/pages/sign-in-page.tsx`) sends every pending user to `/pending`, which would drop the code only for someone who becomes `pending` while on `/sign-in`. Task 6 changes it too, as a safeguard.
- `radix-ui` 1.9.1 already exports `Dialog` and `AlertDialog`, so Tasks 1–8 require zero new npm packages. `.gitignore` and `js.sh clean` already include `web/test-results/` and `web/playwright-report/`.
- `refreshMe()` (`loadProfile` in `web/src/auth/auth-provider.tsx`) keeps the page only while the state is `pending`. For an active user it sets `loading_profile`, so `RequireActive` unmounts the whole shell, and any failure replaces it with the full-page error. C3 calls it after team, invite and role changes, so Task 1 changes this first.
- `web/src/App.tsx` creates a default `QueryClient`, which retries every error three times (about 7 s) before showing it, a 404 or 403 too. `web/src/test/render.tsx` sets `retry: false`, so component tests do not show this. Task 1 fixes it.
- `POST /api/v1/invites/inspect` and `/redeem` share the provisioning limit: 10 per minute, burst 5, per IP (`backend/config/default.toml`).
- `GET /api/v1/admin/users/{id}` answers 404 for the tombstone user and for the local `api_key` user, and `invited_by` can be either: a deleted inviter becomes the tombstone, and members whom the local user invited keep that id after a switch to `oidc` mode.
- An admin may disable or demote their own account while another active admin remains (`Users::update`).
- `App.test.tsx` navigates to `/tokens`, `/teams`, `/admin/users`, and `/admin/audit` with minimal MSW handlers; Tasks 4–8 update those tests' MSW setup as placeholders are replaced.

## Global Constraints

- Follow [docs/design/system/README.md](../design/system/README.md): warm neutrals, 1 px `line` hairlines, no shadowed cards, no nested boxes, no gradients/blur, no zebra stripes or vertical table rules, at most one `accent` primary button per screen, no `accent` on destructive buttons, no emoji anywhere.
- Use generated type recipes (`heading-1`, `heading-2`, `heading-3`, `body`, `body-strong`, `caption`, `eyebrow`, `label-mono`, `metric`, `metric-lg`, `code`); never write literal `text-[12px]` or `text-[14px]` (enforced by `app-css.test.ts`).
- US English and sentence case for every label, title, button, and message; uppercase only in `eyebrow`. Every user-facing string goes in `web/src/i18n/locales/en-US.json`.
- Never edit generated files (`web/src/api/schema.d.ts`, `web/src/styles/tokens.css`, `web/public/axon-*.svg`).
- Keep hooks/helpers out of component files (`eslint-plugin-react-refresh` stays enabled and clean).
- Never persist secrets (created token secrets, invite codes) to `localStorage` or `sessionStorage`, never put them in a query key, and wipe them from React state when their reveal dialog closes. TanStack caches the variables and results of queries and mutations, so the four calls that send or return a secret (`POST /api/v1/tokens`, `POST /api/v1/teams/{id}/invites`, `POST /api/v1/invites/inspect`, `POST /api/v1/invites/redeem`) are plain async calls with `useState`, never `useQuery` or `useMutation`. Everything else may use both.
- One-time reveal dialogs use `DialogContent dismissible={false}`: a click outside or Escape must not lose a secret that cannot be shown again.
- After a change to the signed-in user's own account, team names, team roles or memberships, call `refreshMe()`: Home, Profile and the guards read `me`, not a query.
- After deleting something, never invalidate its own detail query: the refetch would answer 404.
- Tables right-align `metric` columns (dates and counts) with their headers. User statuses always render through `UserStatusBadge`.
- Every interactive control carries `ax-touch` (44 px minimum on `pointer: coarse`), visible `:focus-visible` ring, and clean layout down to 360 px wide in both light and dark themes.
- Disabled action buttons describe what is happening ("Saving…", "Revoking…", "Deleting…"), never a spinner alone.
- Run only scoped tests (`pnpm exec vitest run <path>` in `web/`) plus `pnpm run typecheck && pnpm run lint && pnpm run format:check && pnpm run build` during Tasks 1–8. Run the full `./js.sh check`, `./js.sh audit`, and Docker checks once in Task 9.
- Commit directly on local `stage` using Conventional Commits; never push without user confirmation; never touch running `axon-*` containers or volumes.
- `pnpm add` / `pnpm install` run outside the sandbox on Windows; all other commands run sandboxed first.

## Review Focus

| Condition | Expected result | Test |
| --- | --- | --- |
| User deletes their own account in OIDC mode (`DELETE /api/v1/me` 204) | Client calls `signOut()` so reload does not silently re-provision a new `pending` account via `prompt=none` | Task 3, `delete_account_signs_out_cleanly_after_204` |
| `account_url` has a non-http(s) scheme (e.g. `javascript:`) | No external account link renders | Task 3, `profile_ignores_unsafe_account_url_scheme` |
| User closes the one-time token or invite reveal dialog | Plain secret / invite code is removed from the DOM, state and TanStack caches, and never written to storage | Task 4, `closing_token_reveal_clears_secret_from_dom_storage_and_caches`; Task 5, `closing_invite_reveal_clears_link_from_dom_storage_and_caches`; Task 6, `invite_code_never_enters_the_tanstack_caches` |
| User clicks outside a one-time reveal, or presses Escape | The dialog stays open; only "Done" or the close button closes it | Task 2, `dialog_that_is_not_dismissible_ignores_escape_and_outside_clicks` |
| Active user creates, joins, renames or leaves a team, and `GET /api/v1/me` is slow or fails | The shell stays mounted, and a transient failure keeps the last known profile | Task 1, `refresh_keeps_an_active_user_on_the_page_and_survives_a_transient_failure` |
| User switches tabs while `/invite#<code>` is open | The code is inspected once, so the shared rate limit is left for "Join team" | Task 6, `invite_page_inspects_once_across_window_focus_and_reconnect` |
| API answers 403, 404 or 429 to a query | The error shows at once, without retries | Task 1, `query_retry_policy_retries_only_transient_problems` |
| Clipboard API is blocked or rejects when clicking Copy | No unhandled rejection; user sees fallback feedback telling them to copy manually | Task 2, `copy_button_handles_clipboard_rejection_without_crashing` |
| Signed-out new user opens `/invite#<code>` | Code survives OIDC sign-in; pending user lands on `/invite#<code>` (not bounced early to `/pending`), confirms, lands on `/pending` naming the team, then enters shell on approval | Task 6, `signed_out_new_user_opens_invite_signs_in_redeems_sees_team_on_pending_then_enters_shell_after_approval` |
| Admin deletes a user who is sole owner of a team (`409 sole_team_owner`) | Error names the blocking teams (resolved from user detail, UUID fallback) and explains: disable user, settle teams here, then delete | Task 7, `sole_team_owner_delete_names_teams_and_explains_recovery_path` |
| Admin approves a pending user, disables a sole owner, or demotes self | Pending badge updates, ownerless teams section refreshes, and self-demotion calls `refreshMe()` and leaves `/admin/*` | Task 7, `approving_user_invalidates_pending_count_and_disabling_refreshes_ownerless_teams`, `admin_demoting_self_refreshes_me_and_leaves_admin_page` |
| Admin disables their own account while another active admin remains | `refreshMe()` runs and the disabled screen replaces the shell | Task 7, `admin_disabling_self_lands_on_the_disabled_screen` |
| Non-UUID text in Audit user filter, or changing filters on page 2+ | Invalid UUID shows field error without sending a 400 request; filter changes reset `page` to 1 | Task 7, `changing_filter_resets_pagination_to_page_one`; Task 8, `invalid_user_id_filter_shows_validation_error_without_fetching`, `changing_audit_filter_resets_pagination_to_page_one` |

## Browser harness

Every screen gets its visual, responsive, and accessibility check in the task that builds it, so a flaw in a shared component is fixed before the next screen copies it. Task 2 creates the harness, each screen task adds its own mock data, and Task 9 makes one final pass. It uses the same local Playwright pattern as C2a (the `browser_run_code_unsafe` tool). If a subagent has no browser tools, the controlling session does the check before accepting the task.

- Serve `web/` on port 44425 beside any running stack: `pnpm exec vite --port 44425 --strictPort`.
- Keep the mock script in `!tmp/c3/mock.js` (git-ignored) and capture screenshots in `!tmp/c3/` at `360`, `640`, and `1440` px in both `dark` and `light` themes using synthetic data only (never real keys, tokens, or invite codes).
- Intercept `/config.json` and `/api/v1/*` with `page.route` (same-origin `API_BASE_URL: "https://axongw.local:44425"`) so every C3 screen and dialog state (including long names, 4-digit counts, empty states, ownerless teams with `can_delete: false`, and audit UUIDs) is verified for contrast, focus rings, hairline alignment, 44 px coarse targets, and zero unintended page overflow.
- **Pass criteria:** no page-level horizontal overflow at 360 px (tables scroll inside their panels), readable contrast in both themes, visible focus rings, 44 px touch targets on a coarse pointer, hairline-only styling, right-aligned numeric columns, and no console errors. Fix every defect before the commit, in the shared component when it comes from there.
- Stop the Vite server you started when the check ends.

## File Structure

| File | Responsibility |
| --- | --- |
| `web/src/api/unwrap.ts`, `web/src/api/query-keys.ts` | `unwrap` / `unwrapVoid` / `asProblem` `openapi-fetch` helpers and centralized TanStack Query keys |
| `web/src/api/problem.ts`, `web/src/api/query-client.ts`, `web/src/App.tsx`, `web/src/auth/auth-provider.tsx` | `isTransientProblem`, the query retry policy, and a profile refresh that keeps the page |
| `web/src/components/status/user-status-badge.tsx` | The one mapping from account status to `StatusBadge` |
| `web/src/lib/format.ts`, `web/src/lib/invite.ts` | Date/time formatting, `isSafeHttpUrl`, `isUuid`, safe `copyText`, invite URL / Flutter deep-link / code extraction |
| `web/src/components/ui/{dialog,confirm-dialog,select,pagination,copy-button,page-header}.tsx` | Shared C3 design-system UI primitives |
| `web/src/pages/home-page.tsx`, `web/src/pages/profile-page.tsx` | Account summary & next steps; Profile (OIDC & `api_key` modes, `account_url`, `DELETE /api/v1/me`) |
| `web/src/pages/tokens-page.tsx` | Gateway token table (`KeyVault` layout), create dialog with one-time reveal, revoke confirmation |
| `web/src/routes/guards.tsx`, `web/src/pages/sign-in-page.tsx`, `web/src/pages/pending-page.tsx` | `RequireSignedIn` guard, preserving `/invite#<code>` for pending users, Pending "I have an invite" |
| `web/src/components/teams/{use-invite-redemption.ts,redeem-invite-dialog.tsx}`, `web/src/pages/invite-page.tsx` | One inspect-and-join flow, the shared paste-link/code invite redemption dialog and `/invite#<code>` screen with Flutter deep link |
| `web/src/pages/teams-page.tsx`, `web/src/pages/team-detail-page.tsx` | Teams list, team detail (members, roles, rename, invites, leave, delete) |
| `web/src/components/admin/{ownerless-teams-section,user-detail-dialog}.tsx`, `web/src/pages/admin-users-page.tsx` | Admin Users search/filter/pagination, user detail with inviter resolution, ownerless teams recovery |
| `web/src/pages/admin-audit-page.tsx` | Admin Audit timeline (`UsageAudit` layout) filtered by kind, time range, and user UUID |
| `web/src/router.tsx`, `web/src/components/shell/app-shell.tsx`, `web/src/i18n/locales/en-US.json` | Real C3 routes, shared `queryKeys.adminPendingCount`, all C3 `en-US` copy, removal of `section-placeholder-page.tsx` |
| `web/src/test/msw/handlers.ts`, `web/src/App.test.tsx`, `web/src/**/*.test.ts(x)` | MSW fixtures/handlers and Vitest + Testing Library coverage for every screen and helper |
| `web/package.json`, `web/pnpm-lock.yaml`, `web/playwright.config.ts`, `web/e2e/smoke.spec.ts`, `web/vitest.config.ts`, `web/tsconfig.node.json`, `web/eslint.config.js`, `web/.prettierignore` | Opt-in Playwright smoke test against live dev stack + Zitadel |
| `README.md`, `docs/plans/2026-12-26-c3-web-screens-verification-done.md` | E2E smoke command docs and C3 live human verification checklist |

---

### Task 1: API helpers, query retry policy, and a profile refresh that keeps the page

This task changes how every signed-in session behaves, so it has its own commit and review.

**Files:**
- Create: `web/src/api/unwrap.ts`, `web/src/api/query-keys.ts`, `web/src/api/query-client.ts`
- Modify: `web/src/api/problem.ts`, `web/src/App.tsx`, `web/src/auth/auth-provider.tsx`, `web/src/components/shell/app-shell.tsx`
- Test: `web/src/api/query-client.test.ts`, `web/src/api/unwrap.test.ts`, `web/src/auth/oidc-auth.test.tsx`

**Interfaces:**
- Consumes: `ApiProblemError`, `toApiProblemError`, `toNetworkProblemError`, `isApiProblemError` (`@/api/problem`).
- Produces:
  - `unwrap<T>(result: { data?: T; error?: unknown; response: Response }): T` and `unwrapVoid(result: { error?: unknown; response: Response }): void` in `web/src/api/unwrap.ts`, with `asProblem(error: unknown): ApiProblemError`, which returns an `ApiProblemError` as it is and turns anything else (`fetch` rejects with a plain `TypeError` when offline) into `toNetworkProblemError()`. Every query and mutation error reaches `ProblemAlert` through it.
  - `isTransientProblem(problem: ApiProblemError): boolean` in `web/src/api/problem.ts`: true for `network_error`, 408, 429 and 5xx.
  - `shouldRetryQuery(failureCount: number, error: unknown): boolean` and `createQueryClient(): QueryClient` in `web/src/api/query-client.ts`.
  - `queryKeys` in `web/src/api/query-keys.ts`. Invite inspection has no key: it never goes through TanStack Query.
    - `tokens` = `["tokens"]`
    - `teams` = `["teams", "list"]`, `teamDetail(id)` = `["teams", "detail", id]`, `teamInvites(id)` = `["teams", "invites", id]`: siblings, so invalidating the list never refetches a team that is gone
    - `adminUsersAll` = `["admin", "users"]`, the prefix of `adminPendingCount` = `["admin", "users", "pending-count"]`, `adminUserLists` = `["admin", "users", "list"]`, `adminUsers(params)` = `["admin", "users", "list", params]` and `adminUserDetail(id)` = `["admin", "users", "detail", id]`
    - `adminOwnerlessTeamsAll` = `["admin", "ownerless-teams"]`, the prefix of `adminOwnerlessTeams(page)`
    - `adminAuditAll` = `["admin", "audit"]`, the prefix of `adminAudit(params)`

- [ ] **Step 1: Write the failing tests**

In `web/src/api/query-client.test.ts`:
- `query_retry_policy_retries_only_transient_problems`: asserts `shouldRetryQuery(0, error)` is `true` for a `TypeError`, `network_error`, 408, 500 and 503, `false` for 400, 401, 403, 404, 409, 422 and 429, and `false` for any error at `failureCount` 3.

In `web/src/auth/oidc-auth.test.tsx`:
- `refresh_keeps_an_active_user_on_the_page_and_survives_a_transient_failure`: signs in, calls `refreshMe()` with a pending `/api/v1/me` response and asserts the state stays `authenticated`; then answers 503, and in a second refresh a network error, and asserts the state is still `authenticated` with the previous `me`.
- `refresh_applies_a_new_role_and_a_disabled_account`: a refresh that returns another role updates `me` in place; one that answers 403 `account_disabled` moves to `disabled`.
- The existing `keeps_error_state_with_retry_on_503_from_me` still passes: the first load has no profile to keep.

In `web/src/api/unwrap.test.ts`:
- `unwrap_returns_data_and_throws_the_problem`: asserts the data of a 200, and an `ApiProblemError` with the code and request id for a 409; `unwrapVoid` accepts a 204 without data.
- `as_problem_keeps_problems_and_maps_the_rest_to_network_error`: asserts an `ApiProblemError` comes back unchanged and a `TypeError` becomes `network_error`.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `web/`): `pnpm exec vitest run src/api/query-client.test.ts src/api/unwrap.test.ts src/auth/oidc-auth.test.tsx`
Expected: FAIL because the modules do not exist yet and `refreshMe()` leaves the page.

- [ ] **Step 3: Implement the API helpers, the retry policy, and the profile refresh**

- `web/src/api/unwrap.ts`: `unwrap` throws `toApiProblemError(result.error ?? null, result.response)` unless `result.response.ok && result.data !== undefined`; `unwrapVoid` throws unless `result.response.ok`; `asProblem` as described above.
- `web/src/api/query-client.ts`: `shouldRetryQuery` returns `false` once `failureCount` reaches 3, for a 429 (a retry would only use up the limit), and for an `ApiProblemError` that is not transient; `createQueryClient` sets it as `defaultOptions.queries.retry`. `web/src/App.tsx` uses `createQueryClient()`.
- `web/src/auth/auth-provider.tsx`: `loadProfile` keeps the current state while it loads when that is `pending` or `authenticated`. When it fails with `isTransientProblem` and the state is `authenticated`, it keeps that state and its `me`; every other outcome stays as it is today. Update the comment there.
- `web/src/api/query-keys.ts`: export `queryKeys` as a `const` object; update `web/src/components/shell/app-shell.tsx` to use `queryKeys.adminPendingCount` and `unwrap`.

- [ ] **Step 4: Verify tests and checks pass**

Run (in `web/`):
```bash
pnpm exec vitest run src/api src/auth src/components/shell src/App.test.tsx
pnpm run typecheck && pnpm run lint && pnpm run format:check && pnpm run build
```
Expected: all tests and checks pass.

- [ ] **Step 5: Commit**

```bash
git add web/src/api/ web/src/App.tsx web/src/auth/ web/src/components/shell/app-shell.tsx
git commit -m "feat(web): keep the page during a profile refresh and retry only transient errors"
```

---

### Task 2: Shared C3 primitives, formatters, MSW fixtures, and the browser harness

**Files:**
- Create: `web/src/lib/format.ts`, `web/src/lib/invite.ts`
- Create: `web/src/components/ui/{dialog,confirm-dialog,select,pagination,copy-button,page-header}.tsx`, `web/src/components/status/user-status-badge.tsx`
- Create (git-ignored): `!tmp/c3/mock.js`
- Modify: `web/src/i18n/locales/en-US.json`, `web/src/test/msw/handlers.ts`
- Test: `web/src/lib/format.test.ts`, `web/src/lib/invite.test.ts`, `web/src/components/ui/c3-primitives.test.tsx`

**Interfaces:**
- Consumes: `ApiProblemError` (`@/api/problem`), `Button` (`@/components/ui/button`), `Field` (`@/components/ui/input`), `ProblemAlert` (`@/components/feedback/problem-alert`), `AppEnv` (`@/config/runtime`), `cn` (`@/lib/utils`).
- Produces:
  - `formatDateTime(iso: string | null | undefined): string`, `formatDate(iso: string | null | undefined): string`, `isSafeHttpUrl(raw: string | null | undefined): boolean`, `isUuid(value: string): boolean`, `copyText(text: string): Promise<boolean>` in `web/src/lib/format.ts`.
  - `APP_SCHEMES: Record<AppEnv, string>`, `buildInviteLink(webUrl: string | null | undefined, code: string): string`, `buildAppInviteDeepLink(env: AppEnv, code: string): string`, `extractInviteCode(raw: string): string`, `isInvitePath(path: string): boolean` in `web/src/lib/invite.ts`.
  - `Dialog`, `DialogContent`, `DialogHeader`, `DialogTitle`, `DialogDescription`, `DialogFooter`, `DialogClose` in `web/src/components/ui/dialog.tsx`. `DialogContent` takes `dismissible?: boolean` (default `true`).
  - `ConfirmDialog` in `web/src/components/ui/confirm-dialog.tsx`: props `{ open, onOpenChange, title, description, confirmLabel, pendingLabel, variant?: "danger" | "primary" | "secondary", confirmValue?: string, confirmInputLabel?: string, confirmInputPlaceholder?: string, pending?: boolean, error?: ApiProblemError | null, errorExtra?: ReactNode, onConfirm: () => void | Promise<void> }`.
  - `Select`, `SelectField` in `web/src/components/ui/select.tsx`.
  - `Pagination` in `web/src/components/ui/pagination.tsx`: props `{ page, pageSize, total, onPageChange }`.
  - `CopyButton` in `web/src/components/ui/copy-button.tsx`: props `{ value, label?, copiedLabel?, size?, variant?, className? }`.
  - `PageHeader` in `web/src/components/ui/page-header.tsx`: props `{ eyebrow?, title, description?, actions? }`.
  - `UserStatusBadge` in `web/src/components/status/user-status-badge.tsx`: props `{ status: UserStatus }`, rendering `active` as `ok` (`●`) and both `pending` and `disabled` as `idle` (`○`), per the design system's Status table.
  - MSW fixture builders & handlers in `web/src/test/msw/handlers.ts`: `sampleToken`, `sampleTeam`, `sampleTeamDetail`, `sampleInvite`, `sampleUser`, `sampleUserDetail`, `sampleOwnerlessTeam`, `sampleAuditEvent`, `tokensHandler`, `teamsHandler`, `ownerlessTeamsHandler`, `auditHandler`.

- [ ] **Step 1: Write the failing tests**

In `web/src/lib/format.test.ts`:
- `is_safe_http_url_accepts_http_and_https_and_rejects_other_schemes`: asserts `true` for `https://axongw.local:44400/ui/console`, `http://127.0.0.1:8080`; `false` for `javascript:alert(1)`, `data:text/html,x`, `ftp://host`, `""`, `null`.
- `is_uuid_accepts_canonical_uuids_and_rejects_non_uuids`: asserts `true` for `01950000-0000-7000-8000-000000000001`, `false` for `not-a-uuid`, `""`.
- `format_date_time_returns_readable_text_and_handles_missing_values`: asserts non-empty formatted string for `"2026-12-26T12:34:56Z"` and `"—"` for `null`/`undefined`.

In `web/src/lib/invite.test.ts`:
- `build_invite_link_uses_web_url_without_trailing_slash_and_fragment`: asserts `buildInviteLink("https://axongw.local:44415/", "axi_abc")` === `"https://axongw.local:44415/invite#axi_abc"`, and falls back to `window.location.origin` when `webUrl` is `null`.
- `build_app_invite_deep_link_uses_flavor_scheme_for_each_env`: asserts:
  - `development` → `"io.github.asm2025.axon.dev:/invite/axi_abc"`
  - `qa` → `"io.github.asm2025.axon.qa:/invite/axi_abc"`
  - `production` → `"io.github.asm2025.axon:/invite/axi_abc"`
- `extract_invite_code_parses_raw_codes_web_links_and_app_deep_links`: asserts `"axi_123"` from `"  axi_123  "`, `"https://axongw.local:44415/invite#axi_123"`, `"io.github.asm2025.axon.dev:/invite/axi_123"`, and `""` from `""` or `"#"`.
- `is_invite_path_matches_invite_route_with_or_without_fragment`: asserts `true` for `"/invite"`, `"/invite#axi_123"`, `false` for `"/teams"`, `"/invited"`.

In `web/src/components/ui/c3-primitives.test.tsx`:
- `confirm_dialog_requires_exact_text_match_when_confirm_value_is_set`: renders `ConfirmDialog` with `confirmValue="core-team"`, asserts confirm button is disabled until `"core-team"` is typed verbatim (case-sensitive), fires `onConfirm` on click, and shows `pendingLabel` disabled when `pending` is `true`.
- `confirm_dialog_renders_problem_alert_and_extra_content`: passes `error` (`sole_team_owner`) and `errorExtra`, asserts both render inside the dialog.
- `copy_button_handles_clipboard_rejection_without_crashing`: mocks `navigator.clipboard.writeText` to reject with `new DOMException("Denied", "NotAllowedError")`, clicks the button, and asserts fallback status text (`"Copy failed"`) renders without an unhandled rejection.
- `pagination_disables_bounds_and_emits_adjacent_pages`: renders page 1 of 120 (pageSize 50), asserts `"1–50 of 120"`, Previous disabled, clicking Next calls `onPageChange(2)`.
- `pagination_steps_back_when_the_page_is_past_the_end`: renders page 2 with `total={50}` and `pageSize={50}`, asserts `onPageChange(1)` is called once and no range such as `"51–50 of 50"` renders.
- `dialog_that_is_not_dismissible_ignores_escape_and_outside_clicks`: renders `DialogContent dismissible={false}`, presses Escape and clicks the overlay, asserts the dialog stays open, then closes it with the close button. A default dialog closes on Escape.
- `user_status_badge_follows_the_design_system`: asserts `●` for `active` and `○` for `pending` and `disabled`, each with its word.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `web/`): `pnpm exec vitest run src/lib/format.test.ts src/lib/invite.test.ts src/components/ui/c3-primitives.test.tsx`
Expected: FAIL because the modules do not exist yet.

- [ ] **Step 3: Implement the formatters, invite helpers, UI primitives, common i18n keys, and MSW fixtures**

- `web/src/lib/format.ts`: `Intl.DateTimeFormat("en-US", { dateStyle: "medium", timeStyle: "short" })` for `formatDateTime`, `{ dateStyle: "medium" }` for `formatDate`, RFC 4122/general 8-4-4-4-12 hex regex for `isUuid`, `URL` protocol check (`http:` / `https:`) for `isSafeHttpUrl`, `try { await navigator.clipboard.writeText(text); return true; } catch { return false; }` for `copyText`.
- `web/src/lib/invite.ts`: implement `APP_SCHEMES`, `buildInviteLink`, `buildAppInviteDeepLink`, `extractInviteCode`, and `isInvitePath`.
- `web/src/components/ui/dialog.tsx`: Radix `Dialog` styled with `bg-surface border border-line rounded-[var(--radius-md)] shadow-[var(--shadow-float)]`, `p-4 min-[600px]:p-[var(--space-5)]`, close button (`X` icon, `ax-touch`, `aria-label={t("common.close")}`). With `dismissible={false}`, `onEscapeKeyDown` and `onInteractOutside` call `preventDefault()`.
- `web/src/components/ui/confirm-dialog.tsx`: Radix `AlertDialog` resetting typed input whenever `open` transitions to `false`, disabling confirm when `pending` or when `confirmValue !== undefined && typed !== confirmValue`, rendering `ProblemAlert` + `errorExtra` on failure.
- `web/src/components/ui/select.tsx`: native `<select>` + `ChevronDown` icon styled identically to `Input`, plus `SelectField` mirroring `Field`'s `label`, `help`, `error`, and `aria-describedby` contract.
- `web/src/components/ui/pagination.tsx`: range in `metric`, Previous/Next ghost buttons (`size="sm"`), hidden when `total <= pageSize && page === 1`. When `page` is past the last page (the last row of a page was approved or deleted), an effect calls `onPageChange` with the last page, at least 1, and nothing renders meanwhile.
- `web/src/components/ui/copy-button.tsx`: calls `copyText`, sets transient `"copied"` or `"failed"` state announced via `role="status"`.
- `web/src/components/ui/page-header.tsx`: `eyebrow`, `h1.heading-1`, optional `body text-ink-muted` description, optional right-aligned actions wrapping cleanly at 360 px.
- `web/src/components/status/user-status-badge.tsx`: `StatusBadge` with the mapping above and `status.*` labels.
- Add `status.active`, `status.pending`, `status.disabled` and `common.*` keys (`close`, `cancel`, `save`, `saving`, `copy`, `copied`, `copy_failed`, `never`, `previous`, `next`, `showing_range`, `loading`, `none`) to `web/src/i18n/locales/en-US.json`.
- Add the shared C3 fixture builders and handlers to `web/src/test/msw/handlers.ts`.
- Create `!tmp/c3/mock.js` as described in [Browser harness](#browser-harness), and prove it on the existing Home page at 360 px and 1440 px in both themes.

- [ ] **Step 4: Verify tests and checks pass**

Run (in `web/`):
```bash
pnpm exec vitest run src/lib/format.test.ts src/lib/invite.test.ts src/components/ui/c3-primitives.test.tsx src/styles/app-css.test.ts
pnpm run typecheck && pnpm run lint && pnpm run format:check && pnpm run build
```
Expected: all tests and checks pass.

- [ ] **Step 5: Commit**

```bash
git add web/src/lib/ web/src/components/ui/ web/src/components/status/ web/src/i18n/locales/en-US.json web/src/test/msw/handlers.ts
git commit -m "feat(web): add shared dialog, select, pagination and invite primitives"
```

---

### Task 3: Home and Profile screens (with account deletion)

**Files:**
- Modify: `web/src/pages/home-page.tsx`, `web/src/router.tsx`, `web/src/i18n/locales/en-US.json`
- Create: `web/src/pages/profile-page.tsx`
- Test: `web/src/pages/home-profile.test.tsx`

**Interfaces:**
- Consumes: `useAuth` (`@/auth/auth-context`), `unwrapVoid` (`@/api/unwrap`), `isSafeHttpUrl` / `formatDate` (`@/lib/format`), `PageHeader`, `ConfirmDialog`, `UserStatusBadge`, `Button`, `ProblemAlert`.
- Produces:
  - `HomePage` (`web/src/pages/home-page.tsx`) rendered at `/`.
  - `ProfilePage` (`web/src/pages/profile-page.tsx`) rendered at `/profile`.

- [ ] **Step 1: Write the failing tests**

In `web/src/pages/home-profile.test.tsx`:
- `home_shows_account_summary_and_links_to_tokens_and_teams`: renders `/` as active member with 2 teams; asserts display name (`wrap-anywhere`), email, active `StatusBadge`, team count `2`, and links `"Create a gateway token"` (`href="/tokens"`) and `"Create a team"` (`href="/teams"`).
- `profile_oidc_shows_read_only_idp_fields_account_link_teams_and_delete`: renders `/profile` as OIDC member with `account_url` and 1 team; asserts read-only name and email, external link to `account_url` (`target="_blank"`, `rel="noopener noreferrer"`), role, status, team link to `/teams/<id>`, Sign out button, and `"Delete my axon account"` button.
- `profile_ignores_unsafe_account_url_scheme`: renders `/profile` with `account_url: "javascript:alert(1)"`; asserts no external account link is rendered.
- `profile_api_key_mode_explains_local_key_and_hides_idp_and_deletion`: renders `/profile` with `apiKeyBootstrap()`; asserts local-key explanation text, role, status, teams, and Sign out are shown, while IdP email/account link and `"Delete my axon account"` are absent.
- `delete_account_signs_out_cleanly_after_204`: opens `"Delete my axon account"`, verifies confirm button stays disabled until `"Mia Member"` is typed verbatim, submits `DELETE /api/v1/me` with `{ confirm_display_name: "Mia Member" }`, and asserts `manager.revokeTokens`, `manager.removeUser`, and `manager.signoutRedirect` are called.
- `delete_account_sole_team_owner_names_blocking_teams_and_links_to_them`: `DELETE /api/v1/me` returns 409 `sole_team_owner` with `teams: ["t-core", "t-unknown"]` where `me.teams` contains `t-core` (`"Core platform"`); asserts the dialog displays the `sole_team_owner` `ProblemAlert`, a link to `/teams/t-core` labeled `"Core platform"`, and the fallback UUID `"t-unknown"` in `label-mono`.
- `delete_account_last_admin_shows_problem_alert`: `DELETE /api/v1/me` returns 409 `last_admin`; asserts `ProblemAlert` shows `"axon needs at least one active administrator."` and keeps the user signed in.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `web/`): `pnpm exec vitest run src/pages/home-profile.test.tsx`
Expected: FAIL (`ProfilePage` not mounted; `HomePage` lacks summary/links).

- [ ] **Step 3: Implement `HomePage`, `ProfilePage`, route wiring, and i18n copy**

- `web/src/pages/home-page.tsx`:
  - `PageHeader` with title `"Home"` and subtitle.
  - Account summary panel (`border-line bg-surface rounded-[var(--radius-md)] border`) with hairline rows: display name (`wrap-anywhere`), email (OIDC only; in `api_key` mode show `"Local key"`), role (`label-mono`), status (`UserStatusBadge`), auth mode (`label-mono`), and teams count (`metric`, linking to `/teams`).
  - Next steps section (`eyebrow`) with two hairline-bordered link rows: `"Create a gateway token"` → `/tokens` and `"Create a team"` → `/teams`.
- `web/src/pages/profile-page.tsx`:
  - `PageHeader` with title `"Profile"`.
  - In `api_key` mode: concise hairline panel explaining that this deployment uses one local key.
  - In `oidc` mode: Identity panel with read-only display name (`wrap-anywhere`), email (plus verified/unverified caption), and external link `"Manage account at identity provider"` when `isSafeHttpUrl(me.account_url)` is true.
  - Account panel: role (`label-mono`), status (`UserStatusBadge`), member since (`formatDate(me.user.created_at)` in `metric`), and Teams list (each linking to `/teams/${m.team.id}` with role in `label-mono`, or empty caption).
  - Session actions: `"Sign out"` (`variant="secondary"`).
  - Danger zone (OIDC mode only): `"Delete my axon account"` (`variant="danger"`) opening `ConfirmDialog` with `confirmValue={me.user.display_name}`. On submit, sends `DELETE /api/v1/me`; on 204 calls `await signOut()`; on 409 `sole_team_owner` passes `errorExtra` listing each team from `error.teams` (resolved to `me.teams` name + link, or UUID in `label-mono`) with guidance to add another active owner or delete the team first.
- Replace the `profile` placeholder in `web/src/router.tsx` with `<ProfilePage />`.
- Add `home.*` and `profile.*` strings to `web/src/i18n/locales/en-US.json`.

- [ ] **Step 4: Run tests and checks**

Run (in `web/`):
```bash
pnpm exec vitest run src/pages/home-profile.test.tsx src/App.test.tsx src/styles/app-css.test.ts
pnpm run typecheck && pnpm run lint && pnpm run format:check && pnpm run build
```
Expected: all tests and checks pass.

- [ ] **Step 5: Check the screens in the browser**

Add this task's mock data to `!tmp/c3/mock.js` and check, by the [Browser harness](#browser-harness) pass criteria: Home with 0 and 2 teams and a long display name; Profile in `oidc` and `api_key` mode; the delete dialog, plain and with `sole_team_owner`.

- [ ] **Step 6: Commit**

```bash
git add web/src/pages/home-page.tsx web/src/pages/profile-page.tsx web/src/pages/home-profile.test.tsx web/src/router.tsx web/src/i18n/locales/en-US.json
git commit -m "feat(web): implement Home and Profile screens with account deletion"
```

---

### Task 4: Gateway Tokens screen

**Files:**
- Create: `web/src/pages/tokens-page.tsx`
- Modify: `web/src/router.tsx`, `web/src/i18n/locales/en-US.json`, `web/src/App.test.tsx`
- Test: `web/src/pages/tokens-page.test.tsx`

**Interfaces:**
- Consumes: `useAuth`, `unwrap` / `unwrapVoid`, `queryKeys.tokens`, `formatDateTime`, `PageHeader`, `Dialog`, `ConfirmDialog`, `SelectField`, `Field`, `CopyButton`, `StatusBadge`, `Button`, `ProblemAlert`, `toast` (`sonner`).
- Produces: `TokensPage` (`web/src/pages/tokens-page.tsx`) rendered at `/tokens`.

- [ ] **Step 1: Write the failing tests**

In `web/src/pages/tokens-page.test.tsx`:
- `tokens_list_renders_masked_prefix_without_trailing_chars_and_tabular_dates`: seeds two tokens (`prefix: "axk_1a2b3c4d"`, one with future `expires_at` + `last_used_at`, one with `expires_at: null` + `last_used_at: null`, plus one expired token); asserts `"axk_1a2b3c4d••••"` in `.label-mono` with no characters after `••••`, `"Never"` for missing dates, and `"Expired"` `StatusBadge` on the expired token.
- `create_token_shows_plain_secret_once_with_warning_and_refreshes_list`: opens `"Create token"`, fills name `"ci-runner"`, selects `"30 days"`, verifies `POST /api/v1/tokens` body has trimmed `name` and a future ISO `expires_at`; asserts the plain `axk_...` secret renders with a Copy button and `"will not be shown again"` warning, and the token list refetches.
- `closing_token_reveal_clears_secret_from_dom_storage_and_caches`: after creating a token, presses Escape and asserts the reveal stays open; closes it with `"Done"`, then asserts the secret no longer appears anywhere in `document.body`, `localStorage`, `sessionStorage`, any state in `queryClient.getQueryCache().getAll()`, or any state in `queryClient.getMutationCache().getAll()`.
- `create_token_custom_expiry_rejects_past_date_and_shows_token_limit_error`: verifies custom expiry in the past shows a field error without posting, and a `409 token_limit_reached` response renders `ProblemAlert` inside the dialog.
- `revoke_token_confirms_and_deletes`: clicks `"Revoke"` on a row, asserts confirm dialog names the token and its masked prefix, confirms, verifies `DELETE /api/v1/tokens/<id>`, and asserts row disappears after invalidation.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `web/`): `pnpm exec vitest run src/pages/tokens-page.test.tsx`
Expected: FAIL because `TokensPage` does not exist yet.

- [ ] **Step 3: Implement `TokensPage`, route wiring, i18n copy, and `App.test.tsx` MSW handlers**

- `web/src/pages/tokens-page.tsx` (following `KeyVault` design reference):
  - `PageHeader` with title `"Tokens"`, description explaining gateway tokens are accepted only on `/v1/*` front doors, and single primary button `"Create token"`.
  - Hairline-bordered table panel (`border-line bg-surface rounded-[var(--radius-md)] border overflow-x-auto`) with `eyebrow` headers (`Name`, `Token`, `Expires`, `Last used`, empty action column), no zebra stripes, no vertical rules:
    - Name in `body-strong wrap-anywhere`
    - Token prefix `${token.prefix}••••` in `label-mono text-ink-muted`
    - Expiry in `metric` (`<time>`) or `"Never"`, with `StatusBadge state="warn" label="Expired"` when `Date.parse(expires_at) <= Date.now()`
    - Last use in `metric` (`<time>`) or `"Never"`
    - Expiry and last use are right-aligned, headers included
    - Row action: `"Revoke"` (`variant="ghost"`, `size="sm"`, `text-danger`) opening `ConfirmDialog`.
  - Loading, error (`ProblemAlert` + Retry), and empty states.
  - Create dialog (`Dialog`):
    - Phase 1 (form): `Field` for name (1–100 chars, trimmed), `SelectField` for expiry (`"never"`, `"30d"`, `"90d"`, `"365d"`, `"custom"`), conditional `<input type="datetime-local">` when `"custom"` is selected (validated to be in the future before submit), `ProblemAlert` on API error, disabled `"Creating…"` while pending.
    - Phase 2 (one-time reveal, `dismissible={false}`): warning banner (`StatusBadge state="warn"`), `code` block with `createdSecret` (`break-all`), `CopyButton`, and `"Done"` button. The create call is a plain async handler; its pending flag, problem and `createdSecret` are component state. Closing the dialog resets `createdSecret` to `null`.
  - Revoke `ConfirmDialog` naming `token.name` and `${token.prefix}••••`; invalidates `queryKeys.tokens` and shows `toast` on 204.
- Replace the `tokens` placeholder in `web/src/router.tsx` with `<TokensPage />`.
- Update `api_key_sign_in_returns_to_the_requested_page` and `expired_session_returns_to_the_page_the_user_was_on` in `web/src/App.test.tsx` to supply `tokensHandler([])`.
- Add `tokens.*` keys to `web/src/i18n/locales/en-US.json`.

- [ ] **Step 4: Run tests and checks**

Run (in `web/`):
```bash
pnpm exec vitest run src/pages/tokens-page.test.tsx src/App.test.tsx src/styles/app-css.test.ts
pnpm run typecheck && pnpm run lint && pnpm run format:check && pnpm run build
```
Expected: all tests and checks pass.

- [ ] **Step 5: Check the screens in the browser**

Add this task's mock data to `!tmp/c3/mock.js` and check, by the [Browser harness](#browser-harness) pass criteria: the token table with active, expired and long-named tokens, and empty; the create form with custom expiry; the one-time reveal; the revoke dialog.

- [ ] **Step 6: Commit**

```bash
git add web/src/pages/tokens-page.tsx web/src/pages/tokens-page.test.tsx web/src/router.tsx web/src/App.test.tsx web/src/i18n/locales/en-US.json
git commit -m "feat(web): implement Gateway Tokens screen"
```

---

### Task 5: Teams list and Team detail screens

**Files:**
- Create: `web/src/pages/teams-page.tsx`, `web/src/pages/team-detail-page.tsx`
- Modify: `web/src/router.tsx`, `web/src/i18n/locales/en-US.json`, `web/src/App.test.tsx`
- Test: `web/src/pages/teams-pages.test.tsx`

**Interfaces:**
- Consumes: `useAuth`, `unwrap` / `unwrapVoid` / `asProblem`, `queryKeys`, `buildInviteLink`, `formatDateTime`, `formatDate`, `PageHeader`, `Dialog`, `ConfirmDialog`, `Field`, `CopyButton`, `UserStatusBadge`, `Button`, `ProblemAlert`, `toast`.
- Produces: `TeamsPage` (`/teams`), `TeamDetailPage` (`/teams/:teamId`).

- [ ] **Step 1: Write the failing tests**

In `web/src/pages/teams-pages.test.tsx`:
- `teams_list_and_create_team_navigates_to_new_team`: renders `/teams`, lists teams with roles, creates team `"Platform"` via dialog (`POST /api/v1/teams`), calls `refreshMe()`, and lands on `/teams/<newId>`. Asserts that `"Checking your session…"` never renders on the way.
- `team_owner_renames_creates_invite_with_web_url_fragment_and_revokes_invite`: renders `/teams/<id>` as owner; renames team (`PATCH /api/v1/teams/<id>`) and asserts `GET /api/v1/me` is requested again so Profile shows the new name; creates an email-restricted invite (`POST /api/v1/teams/<id>/invites`), asserts the one-time link `<web_url>/invite#<code>` renders with Copy button and warning; revokes an open invite after confirmation (`DELETE /api/v1/teams/<id>/invites/<inviteId>`).
- `create_invite_omits_a_blank_email`: submits the invite form with an empty and then a whitespace-only email; asserts the request body has no `email` key (the backend answers 422 to an empty string).
- `closing_invite_reveal_clears_link_from_dom_storage_and_caches`: closes the created-invite dialog and asserts the invite code is absent from `document.body`, `localStorage`, `sessionStorage`, every `queryClient.getQueryCache().getAll()` key and state, and every `queryClient.getMutationCache().getAll()` state.
- `team_owner_changes_roles_removes_member_handles_last_owner_and_deletes_team`: promotes an active member to owner, demotes an owner with confirmation, verifies `409 last_team_owner` shows `ProblemAlert`, disables promotion for a `pending` member, removes a member with confirmation, and deletes the team by typing its exact name (`DELETE /api/v1/teams/<id>` with `{ confirm_name }`) navigating back to `/teams`. Asserts no `GET /api/v1/teams/<id>` or `GET /api/v1/teams/<id>/invites` follows the deletion.
- `owner_demoting_self_refreshes_me_and_loses_owner_controls`: a co-owner makes themselves a member with confirmation; asserts `GET /api/v1/me` is requested again, the owner controls disappear, and the invites are not requested again.
- `team_member_cannot_fetch_invites_or_see_owner_controls_and_can_leave`: renders `/teams/<id>` as `role: "member"`, asserts zero requests to `/api/v1/teams/<id>/invites`, no rename/invite/delete controls, clicks `"Leave team"`, confirms, sends `DELETE /api/v1/teams/<id>/members/<selfId>`, refreshes `me`, navigates to `/teams`, and asserts no `GET /api/v1/teams/<id>` follows.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `web/`): `pnpm exec vitest run src/pages/teams-pages.test.tsx`
Expected: FAIL because the pages do not exist yet.

- [ ] **Step 3: Implement `TeamsPage`, `TeamDetailPage`, and route wiring**

- `web/src/pages/teams-page.tsx`: `PageHeader` with `"Create team"` (primary); table of `TeamMembership[]` (team name link, role in `label-mono`, created date in `metric`, right-aligned); create team `Dialog` (`POST /api/v1/teams`, invalidates `queryKeys.teams`, awaits `refreshMe()`, navigates to `/teams/${created.id}`). Task 6 adds `"Join with invite"`.
- `web/src/pages/team-detail-page.tsx`:
  - Fetches `GET /api/v1/teams/{id}`; fetches `GET /api/v1/teams/{id}/invites` ONLY when `detail?.role === "owner"`. A 404 shows `ProblemAlert` and the back link instead of cached data.
  - Back link to `/teams`, `PageHeader` with team name, owner-only `"Invite member"` primary button & `"Rename"` secondary button, and `"Leave team"` danger button (always offered; backend refuses `last_team_owner` with 409).
  - Members table (display name `wrap-anywhere`, email, account status `UserStatusBadge`, team role `label-mono`, joined date `metric`, right-aligned, owner actions: Make owner [disabled with caption/title if member `status !== "active"`], Make member [confirmed], Remove [confirmed]).
  - Owner-only Open invites table (email or `"Anyone with the link"`, expires, created, Revoke confirmed) + Create invite dialog (optional email, trimmed and left out of the body when blank; one-time `<web_url>/invite#<code>` reveal with `CopyButton` in `DialogContent dismissible={false}`). The create call is a plain async handler with component state, and closing the reveal clears that state.
  - Owner-only Danger zone: `"Delete team"` `ConfirmDialog` requiring exact `detail.team.name` → `DELETE /api/v1/teams/{id}`.
  - After a rename, or a role change of the signed-in user, invalidate `queryKeys.teams` and `queryKeys.teamDetail(id)` and call `refreshMe()`, because Profile reads team names and roles from `me`. Other member and invite changes invalidate only `teamDetail(id)` and `teamInvites(id)`.
  - After leaving or deleting, navigate to `/teams`, invalidate `queryKeys.teams` only, and call `refreshMe()`. Never invalidate the detail or invites of a team that is gone: that would refetch a 404.
- Replace the `teams` placeholder in `web/src/router.tsx` with `<Route path="teams" element={<TeamsPage />} />` and add `<Route path="teams/:teamId" element={<TeamDetailPage />} />`.
- Update `expired_session_returns_to_the_page_the_user_was_on` in `web/src/App.test.tsx` if needed now that `/teams` fetches `GET /api/v1/teams` automatically on mount.
- Add `teams.*` strings to `web/src/i18n/locales/en-US.json`.

- [ ] **Step 4: Run tests and checks**

Run (in `web/`):
```bash
pnpm exec vitest run src/pages/teams-pages.test.tsx src/App.test.tsx src/styles/app-css.test.ts
pnpm run typecheck && pnpm run lint && pnpm run format:check && pnpm run build
```
Expected: all tests and checks pass.

- [ ] **Step 5: Check the screens in the browser**

Add this task's mock data to `!tmp/c3/mock.js` and check, by the [Browser harness](#browser-harness) pass criteria: the team list, filled and empty; team detail as owner and as member, with a long name and a pending member; the invite reveal; the delete dialog.

- [ ] **Step 6: Commit**

```bash
git add web/src/pages/teams-page.tsx web/src/pages/team-detail-page.tsx web/src/pages/teams-pages.test.tsx web/src/router.tsx web/src/App.test.tsx web/src/i18n/locales/en-US.json
git commit -m "feat(web): implement Teams list and Team detail screens"
```

---

### Task 6: Invite redemption (`/invite#<code>`) and Pending "I have an invite"

**Files:**
- Modify: `web/src/routes/guards.tsx`, `web/src/pages/sign-in-page.tsx`, `web/src/pages/pending-page.tsx`, `web/src/pages/teams-page.tsx`, `web/src/router.tsx`, `web/src/i18n/locales/en-US.json`
- Create: `web/src/components/teams/use-invite-redemption.ts`, `web/src/components/teams/redeem-invite-dialog.tsx`, `web/src/pages/invite-page.tsx`
- Test: `web/src/pages/invites.test.tsx`

**Interfaces:**
- Consumes: `TeamsPage` and `TeamDetailPage` (Task 5), `useAuth`, `unwrap` / `asProblem`, `queryKeys`, `buildAppInviteDeepLink`, `extractInviteCode`, `isInvitePath`, `formatDateTime`, `Dialog`, `Field`, `StatusLayout`, `Button`, `ProblemAlert`, `toast`.
- Produces:
  - `RequireSignedIn` guard in `web/src/routes/guards.tsx` (allows `authenticated` and `pending`; redirects `unauthenticated` to `/sign-in` preserving `pathname + search + hash`; redirects `disabled` to `/disabled`).
  - `useInviteRedemption()` in `web/src/components/teams/use-invite-redemption.ts`, used by both the page and the dialog: `{ phase: "idle" | "inspecting" | "ready" | "joining", preview: InvitePreview | null, problem: ApiProblemError | null, inspect: (code: string) => Promise<void>, join: () => Promise<TeamMembership | null>, reset: () => void }`.
  - `RedeemInviteDialog` in `web/src/components/teams/redeem-invite-dialog.tsx`: props `{ open, onOpenChange, onJoined: (membership: TeamMembership) => void | Promise<void> }`.
  - `InvitePage` (`/invite`).

- [ ] **Step 1: Write the failing tests**

In `web/src/pages/invites.test.tsx`:
- `signed_out_new_user_opens_invite_signs_in_redeems_sees_team_on_pending_then_enters_shell_after_approval`:
  1. Starts signed out at `/invite#axi_newuser123` (silent reload fails with `login_required`, `returnTo: "/invite#axi_newuser123"`).
  2. Clicks `"Sign in"` → verifies `signinRedirect` receives `{ state: { returnTo: "/invite#axi_newuser123" } }`.
  3. Returns through `/auth/callback` as a `pending` user → lands on `/invite#axi_newuser123` (NOT bounced to `/pending`).
  4. `POST /api/v1/invites/inspect` returns `{ team_id: "t-alpha", team_name: "Alpha" }`; asserts `"Alpha"` and `"Open in the app"` link `io.github.asm2025.axon.dev:/invite/axi_newuser123` (and tests `qa` and `production` schemes separately).
  5. Clicks `"Join team"` → `POST /api/v1/invites/redeem` succeeds and `GET /api/v1/me` now includes `"Alpha"` while still `pending` → navigates to `/pending` naming `"Alpha"`.
  6. Flips mocked `/api/v1/me` to `active` with `"Alpha"`, clicks `"Check status"` → enters shell at `/`, and `/teams` lists `"Alpha"`.
- `active_user_joins_from_invite_page_without_inspecting_a_used_code`: an active user joins from `/invite#<code>` and lands on `/teams/<id>`; asserts exactly one inspect request in the whole flow and that neither `"Checking your session…"` nor an alert renders on the way.
- `invite_page_inspects_once_in_strict_mode`: renders `/invite#<code>` with `strict: true` and asserts one inspect request.
- `invite_page_inspects_once_across_window_focus_and_reconnect`: after the team name renders, fires focus and online events (`focusManager`, `onlineManager`) and asserts the inspect request count stays 1.
- `invite_page_shows_the_new_team_when_the_code_in_the_url_changes`: navigates from `/invite#axi_one` to `/invite#axi_two` while mounted; asserts the second team is named and the first never appears for the second code.
- `invite_code_never_enters_the_tanstack_caches`: asserts no key or state in `queryClient.getQueryCache().getAll()` or `queryClient.getMutationCache().getAll()` holds the code, while `/invite` is open, after joining, and after the redeem dialog closes.
- `pending_user_redeems_pasted_invite_link_from_pending_screen`: renders `/pending`, clicks `"I have an invite"`, pastes `"https://axongw.local:44415/invite#axi_pasted"`, inspects, confirms, redeems, refreshes `me`, stays on `/pending`, and sees the newly joined team listed immediately.
- `active_user_joins_with_invite_from_teams_page`: clicks `"Join with invite"` on `/teams`, redeems a pasted code, and lands on `/teams/<id>`.
- `invite_page_handles_invalid_code_and_already_member_conflict`: tests 422 `invite_invalid` on inspect and 409 `conflict` on redeem, asserting translated `ProblemAlert` with code and request id.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `web/`): `pnpm exec vitest run src/pages/invites.test.tsx`
Expected: FAIL because the `/invite` route and the redeem dialog do not exist yet.

- [ ] **Step 3: Implement `RequireSignedIn`, `SignInPage` safeguard, `useInviteRedemption`, `RedeemInviteDialog`, `PendingPage` update, `InvitePage`, and route wiring**

- `web/src/routes/guards.tsx`: add `RequireSignedIn` matching `RequireActive`'s loading/error/redirect states while rendering children for both `state.status === "authenticated"` and `state.status === "pending"`.
- `web/src/pages/sign-in-page.tsx` (safeguard; the callback does not pass through here): when `state.status === "pending"`, navigate to `isInvitePath(returnTo) ? returnTo : "/pending"`.
- `web/src/components/teams/use-invite-redemption.ts`: plain async calls through `apiClient`, `unwrap` and `asProblem`, with the code held in a ref.
  - `inspect(code)` does nothing when that code is already being inspected or is ready. This keeps StrictMode's second effect run from sending a second request, so an effect that calls it must not reset the hook in its cleanup. A failed inspection clears the ref, so the user can try again.
  - Each call carries a run number, and a response from an older run is ignored. `reset()` starts a new run and clears the code, preview and problem.
  - `join()` redeems the code from the ref and returns the membership. On failure it sets `problem`, goes back to `ready` and returns `null`.
  - Nothing refetches, which matters because inspect and redeem share the provisioning limit (10 per minute, burst 5, per IP): a refetch on every tab switch would end in a 429 on `"Join team"`.
- `web/src/components/teams/redeem-invite-dialog.tsx`: two-step `Dialog` — (1) paste invite link or code (`extractInviteCode`) → `POST /api/v1/invites/inspect`, (2) preview team name & expiry + `"Join team"` confirmation → `POST /api/v1/invites/redeem` → invoke `onJoined(membership)`. Both steps go through `useInviteRedemption`; closing the dialog calls `reset()`.
- `web/src/pages/pending-page.tsx`: add secondary button `"I have an invite"` opening `RedeemInviteDialog`; `onJoined` calls `await refreshMe()` and shows `toast` naming the joined team.
- `web/src/pages/teams-page.tsx`: add `"Join with invite"` (secondary) opening `RedeemInviteDialog`; `onJoined` invalidates `queryKeys.teams`, awaits `refreshMe()`, and navigates to `/teams/${joined.team.id}`.
- `web/src/pages/invite-page.tsx`:
  - Uses `StatusLayout` so both `pending` and `active` users get a focused redemption card.
  - Reads `code = extractInviteCode(location.hash)`. When empty, renders an inline form to paste a link/code and inspect it.
  - When `code` is non-empty, renders an inner component with `key={code}`, so another code starts from a fresh `useInviteRedemption`, and calls `inspect(code)` in an effect. A failed inspection shows `ProblemAlert` and `"Retry"`.
  - Shows team name, expiry (`formatDateTime`), primary `"Join team"` button (`join()`), secondary `"Open in the app"` link (`<Button variant="secondary" asChild><a href={buildAppInviteDeepLink(bootstrap.runtime.env, code)}>...</a></Button>`), and ghost `"Cancel"` button (`/` or `/pending`).
  - On redeem success: `await refreshMe()`, invalidate `queryKeys.teams`, and navigate with `replace: true` to `/pending` when `state.status === "pending"`, otherwise `/teams/${joined.team.id}`.
- Wire `<Route path="/invite" element={<RequireSignedIn><InvitePage /></RequireSignedIn>} />` in `web/src/router.tsx`.
- Add `invite.*`, `teams.join_with_invite`, and `pending.have_invite` strings to `web/src/i18n/locales/en-US.json`.

- [ ] **Step 4: Run tests and checks**

Run (in `web/`):
```bash
pnpm exec vitest run src/pages/invites.test.tsx src/pages/teams-pages.test.tsx src/App.test.tsx src/styles/app-css.test.ts
pnpm run typecheck && pnpm run lint && pnpm run format:check && pnpm run build
```
Expected: all tests and checks pass.

- [ ] **Step 5: Check the screens in the browser**

Add this task's mock data to `!tmp/c3/mock.js` and check, by the [Browser harness](#browser-harness) pass criteria: `/invite#<code>` as a pending and as an active user, with a valid and an invalid code; the paste form; Pending with "I have an invite" open; the redeem dialog on `/teams`.

- [ ] **Step 6: Commit**

```bash
git add web/src/routes/guards.tsx web/src/pages/sign-in-page.tsx web/src/pages/pending-page.tsx web/src/pages/teams-page.tsx web/src/pages/invite-page.tsx web/src/pages/invites.test.tsx web/src/components/teams/ web/src/router.tsx web/src/i18n/locales/en-US.json
git commit -m "feat(web): implement invite redemption for active and pending users"
```

---

### Task 7: Admin Users and Ownerless Teams screen

**Files:**
- Create: `web/src/components/admin/ownerless-teams-section.tsx`, `web/src/components/admin/user-detail-dialog.tsx`, `web/src/pages/admin-users-page.tsx`
- Modify: `web/src/router.tsx`, `web/src/i18n/locales/en-US.json`, `web/src/App.test.tsx`
- Test: `web/src/pages/admin-users-page.test.tsx`

**Interfaces:**
- Consumes: `useAuth`, `unwrap` / `unwrapVoid`, `queryKeys`, `formatDateTime`, `PageHeader`, `Dialog`, `ConfirmDialog`, `Pagination`, `Field`, `StatusBadge`, `UserStatusBadge`, `Button`, `ProblemAlert`, `toast`.
- Produces: `AdminUsersPage` (`web/src/pages/admin-users-page.tsx`) rendered at `/admin/users`.

- [ ] **Step 1: Write the failing tests**

In `web/src/pages/admin-users-page.test.tsx`:
- `users_search_status_filter_and_pagination_query_api_and_render_rows`: verifies segmented status filter (`All`, `Pending`, `Active`, `Disabled`), debounced search input, and pagination pass `search`, `status`, `page`, and `page_size` to `GET /api/v1/admin/users`.
- `changing_filter_resets_pagination_to_page_one`: navigates to page 2, changes status filter to `"pending"`, asserts next `GET /api/v1/admin/users` requests `page=1`.
- `pending_user_detail_shows_joined_teams_and_inviter_name_with_unknown_fallback`: opens detail for a pending user whose `teams` has one team invited by `"u-inviter"` (`GET /api/v1/admin/users/u-inviter` returns `"Ada Admin"`) and one team invited by `"u-gone"` (404); asserts `"Ada Admin"` renders for the first team and `"Unknown or removed user"`, without the id, renders for the second; asserts role change is NOT offered while pending.
- `approving_user_invalidates_pending_count_and_disabling_refreshes_ownerless_teams`: approves a pending user (`PATCH` `{ status: "active" }`) and verifies `["admin", "users", "pending-count"]` refetches; disables an active user after confirmation (`PATCH` `{ status: "disabled" }`) and verifies `GET /api/v1/admin/teams/ownerless` refetches; re-enables a disabled user (`PATCH` `{ status: "active" }`).
- `admin_demoting_self_refreshes_me_and_leaves_admin_page`: opens own user detail, changes role to `"member"` with confirmation; mocked `/api/v1/me` now returns `role: "member"`; asserts redirect to `/` and admin nav removed.
- `admin_disabling_self_lands_on_the_disabled_screen`: disables the signed-in admin's own account with confirmation; `/api/v1/me` then answers 403 `account_disabled`; asserts the disabled screen replaces the shell.
- `deleting_a_user_closes_the_detail_without_refetching_it`: deletes a user from the detail dialog; asserts the dialog closes, the list, pending count and ownerless teams refetch, and no `GET /api/v1/admin/users/<id>` follows the deletion.
- `approving_the_last_user_on_page_two_returns_to_page_one`: approves the only row on page 2 of the `pending` filter; asserts page 1 is requested and its rows render.
- `sole_team_owner_delete_names_teams_and_explains_recovery_path`: clicks Delete on an active user (not self), confirms, server returns `409 sole_team_owner` with `teams: ["t-core"]`; asserts error names `"Core"` (resolved from `UserDetail.teams`) and explains to disable the user, settle those teams on this page, then delete the user. Also verifies Delete is hidden for self.
- `ownerless_teams_supports_make_owner_remove_owner_and_can_delete_rules`:
  - Renders two ownerless teams:
    1. `can_delete: true`, one disabled owner and one active member → clicks `"Make owner"` (`POST /api/v1/admin/teams/<id>/owners`), clicks `"Remove as owner"` with confirmation (`DELETE /api/v1/admin/teams/<id>/owners/<uid>`), clicks `"Delete team"` requiring exact team name (`DELETE /api/v1/admin/teams/<id>` with `{ confirm_name }`).
    2. `can_delete: false`, `members` contains only an active member (no owner, because the local `api_key` user owns it) → asserts `"No owner"` renders, `"Delete team"` is NOT rendered, and the local-user explanation text renders instead.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `web/`): `pnpm exec vitest run src/pages/admin-users-page.test.tsx`
Expected: FAIL because `AdminUsersPage` does not exist yet.

- [ ] **Step 3: Implement `OwnerlessTeamsSection`, `UserDetailDialog`, `AdminUsersPage`, route wiring, i18n copy, and `App.test.tsx` MSW handlers**

- `web/src/components/admin/ownerless-teams-section.tsx`:
  - Queries `GET /api/v1/admin/teams/ownerless` with `page` and `page_size: 20`. Returns `null` when loaded and `total === 0` (so the section only appears when teams without an active owner exist).
  - Each team row/item shows team name (`body-strong wrap-anywhere`), team id (`label-mono`), and members:
    - Owners (`role === "owner"`) get confirmed `"Remove as owner"` (`DELETE /api/v1/admin/teams/{id}/owners/{user_id}`).
    - Active members (`role === "member"`) get `"Make owner"` (`POST /api/v1/admin/teams/{id}/owners`).
    - When no listed member has `role === "owner"`, displays `StatusBadge state="warn" label="No owner"`.
    - When `can_delete` is `true`, shows `"Delete team"` (`variant="danger"`) opening `ConfirmDialog` with `confirmValue={item.team.name}`. When `false`, hides Delete and renders `caption`: `"The local user of api_key mode owns this team, so only an owner made here can delete it."`
  - Every mutation invalidates `queryKeys.adminOwnerlessTeamsAll` and `queryKeys.adminUsersAll` and calls `refreshMe()`, because the admin may belong to the team.
- `web/src/components/admin/user-detail-dialog.tsx`:
  - Fetches `GET /api/v1/admin/users/{userId}` when open; for each unique non-null `invited_by` in `detail.teams`, resolves display name via `useQueries` against `GET /api/v1/admin/users/{inviterId}` (404 → `null`, rendered as `"Unknown or removed user"` without the id: a 404 means the tombstone or the local `api_key` user, who still exists).
  - Shows user id (`label-mono`), email + verified status, role, status `UserStatusBadge`, created/last-seen timestamps (`metric`), `"View audit log"` link to `/admin/audit?user=${user.id}`, and Teams list with role + `"Invited by …"`.
  - Actions: Approve (`pending`), Re-enable (`disabled`), Change role (`active`/`disabled` only, confirmed), Disable (`pending`/`active`, confirmed), Delete (hidden when `user.id === me.user.id`, confirmed; on `409 sole_team_owner`, renders `errorExtra` listing team names from `detail.teams` with UUID fallback + recovery instructions).
  - On a status or role change: invalidates `queryKeys.adminUsersAll` and `queryKeys.adminOwnerlessTeamsAll`; if `user.id === me.user.id`, calls `await refreshMe()`, whichever field changed.
  - On a deletion: closes the dialog, then invalidates `queryKeys.adminUserLists`, `queryKeys.adminPendingCount` and `queryKeys.adminOwnerlessTeamsAll`, but not the deleted user's detail.
- `web/src/pages/admin-users-page.tsx`:
  - Syncs `search`, `status` (`"" | "pending" | "active" | "disabled"`), and `page` with URL `useSearchParams` (debouncing search input 200 ms, resetting `page` to 1 on any filter change).
  - Renders `PageHeader` (`"Users"`), `OwnerlessTeamsSection`, filter toolbar (search `Input` + status segmented control), hairline-bordered users table (User name/email, Role, Status `UserStatusBadge`, Last seen `metric`, right-aligned, quick `"Approve"` for pending rows (`variant="secondary" size="sm"`: never one accent button per row) + `"Details"` ghost button), `Pagination`, and `UserDetailDialog`.
- Replace the `admin/users` placeholder in `web/src/router.tsx` with `<AdminUsersPage />`.
- Update `active_admin_sees_admin_group_pending_count_and_production_env_chip` and `demoted_admin_loses_admin_navigation` in `web/src/App.test.tsx` to supply `ownerlessTeamsHandler(0)`.
- Add `admin_users.*` strings to `web/src/i18n/locales/en-US.json`.

- [ ] **Step 4: Run tests and checks**

Run (in `web/`):
```bash
pnpm exec vitest run src/pages/admin-users-page.test.tsx src/App.test.tsx src/styles/app-css.test.ts
pnpm run typecheck && pnpm run lint && pnpm run format:check && pnpm run build
```
Expected: all tests and checks pass.

- [ ] **Step 5: Check the screens in the browser**

Add this task's mock data to `!tmp/c3/mock.js` and check, by the [Browser harness](#browser-harness) pass criteria: the user list with all three statuses, two pages and a 4-digit total; ownerless teams with `can_delete` true and false; the detail dialog of a pending user, and with `sole_team_owner`.

- [ ] **Step 6: Commit**

```bash
git add web/src/components/admin/ web/src/pages/admin-users-page.tsx web/src/pages/admin-users-page.test.tsx web/src/router.tsx web/src/App.test.tsx web/src/i18n/locales/en-US.json
git commit -m "feat(web): implement Admin Users and ownerless teams screen"
```

---

### Task 8: Admin Audit Log screen and placeholder cleanup

**Files:**
- Create: `web/src/pages/admin-audit-page.tsx`
- Modify: `web/src/router.tsx`, `web/src/i18n/locales/en-US.json`, `web/src/App.test.tsx`
- Delete: `web/src/pages/section-placeholder-page.tsx`
- Test: `web/src/pages/admin-audit-page.test.tsx`

**Interfaces:**
- Consumes: `useAuth`, `unwrap`, `queryKeys.adminAudit`, `formatDateTime`, `isUuid`, `PageHeader`, `SelectField`, `Field`, `Pagination`, `Button`, `ProblemAlert`.
- Produces: `AdminAuditPage` (`web/src/pages/admin-audit-page.tsx`) rendered at `/admin/audit`.

- [ ] **Step 1: Write the failing tests**

In `web/src/pages/admin-audit-page.test.tsx`:
- `audit_timeline_renders_events_with_glyphs_mono_kinds_and_structured_details`: seeds `user_approved`, `role_changed` (`{ from: "member", to: "admin" }`), `user_disabled`, and `user_provisioned` (`{ status: "pending" }`); asserts timestamps in `<time>`, status glyphs (`●`, `▲`, `✕`, `○`), exact `label-mono` kinds, actor/subject ids, and `"member → admin"` / `"status: pending"` details.
- `audit_filters_by_kind_range_preset_custom_dates_and_user_uuid`: selects `kind="team_created"`, clicks `"24h"` range preset (asserting an RFC 3339 `from` param is sent without re-rendering into a loop), switches to `"Custom"` with From/To values, and filters by a valid UUID from `?user=<uuid>` URL prefill; verifies query params on `GET /api/v1/admin/audit`.
- `invalid_user_id_filter_shows_validation_error_without_fetching`: types `"not-a-uuid"` into the User ID filter and applies; asserts field error renders and no `GET /api/v1/admin/audit` request carries `user=not-a-uuid`.
- `changing_audit_filter_resets_pagination_to_page_one`: moves to page 2, changes Kind filter, asserts next request uses `page=1`.
- `refresh_recomputes_the_preset_range`: selects `"24h"`, moves the clock one hour forward, clicks `"Refresh"`, and asserts the new request's `from` is one hour later.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `web/`): `pnpm exec vitest run src/pages/admin-audit-page.test.tsx`
Expected: FAIL because `AdminAuditPage` does not exist yet.

- [ ] **Step 3: Implement `AdminAuditPage`, delete `section-placeholder-page.tsx`, and update `router.tsx` and `App.test.tsx`**

- `web/src/pages/admin-audit-page.tsx` (following `UsageAudit` design reference):
  - All 18 `AuditKind` values in a typed constant array; glyph & color map matching the design system Status table:
    - `●` (`text-success`): `user_approved`, `user_enabled`, `bootstrap_admin_granted`, `gateway_token_created`, `team_created`, `team_member_joined`, `team_invite_created`
    - `▲` (`text-warning`): `role_changed`, `team_role_changed`, `team_renamed`, `team_member_left`, `team_invite_revoked`
    - `✕` (`text-danger`): `user_disabled`, `user_deleted`, `gateway_token_revoked`, `team_deleted`, `team_member_removed`
    - `○` (`text-ink-faint`): `user_provisioned`
  - Filter bar:
    - Kind `SelectField` (`All kinds` + 18 `AuditKind` options).
    - Time range segmented control (`All`, `1h`, `24h`, `7d`, `30d`, `Custom`): clicking a preset snapshots `from = new Date(Date.now() - ms).toISOString()` into state/params once (never recomputed on every render; `"Refresh"` recomputes it, or the range would widen while the page stays open); `"Custom"` shows From and To `datetime-local` fields converted to UTC ISO strings (validating `from < to` when both are set).
    - User ID `Field` (`mono`) initialized from `?user=` URL search param; validates with `isUuid` before applying (showing inline error if non-empty and not a valid UUID).
    - `"Clear filters"` and `"Refresh"` ghost/secondary buttons; `"Refresh"` also invalidates `queryKeys.adminAuditAll`; changing any filter resets `page` to 1.
  - Timeline panel (`border-line bg-surface rounded-[var(--radius-md)] border divide-y divide-line`): newest first, each row showing `<time>` in `metric`, colored glyph, `event.kind` in `label-mono`, and detail metadata (actor id, subject user/team/id, and parsed `details` object `from → to` or `status`), all wrapping cleanly with `break-all` / `wrap-anywhere`.
  - `Pagination` below the panel.
- Replace the `admin/audit` placeholder in `web/src/router.tsx` with `<AdminAuditPage />`, delete `web/src/pages/section-placeholder-page.tsx`, and remove `"section"` from `web/src/i18n/locales/en-US.json`.
- Update `active_admin_sees_admin_group_pending_count_and_production_env_chip` and `nav_links_keep_their_classes_inside_radix_slots` in `web/src/App.test.tsx` to supply `auditHandler()`.
- Add `admin_audit.*` strings to `web/src/i18n/locales/en-US.json`.

- [ ] **Step 4: Run tests and checks**

Run (in `web/`):
```bash
pnpm exec vitest run src/pages/admin-audit-page.test.tsx src/App.test.tsx src/styles/app-css.test.ts
pnpm run typecheck && pnpm run lint && pnpm run format:check && pnpm run build
```
Expected: all tests and checks pass.

- [ ] **Step 5: Check the screens in the browser**

Add this task's mock data to `!tmp/c3/mock.js` and check, by the [Browser harness](#browser-harness) pass criteria: the timeline with every glyph, UUIDs and details; the filter bar with custom dates and an invalid user id; the empty state.

- [ ] **Step 6: Commit**

```bash
git add web/src/pages/admin-audit-page.tsx web/src/pages/admin-audit-page.test.tsx web/src/router.tsx web/src/App.test.tsx web/src/i18n/locales/en-US.json
git rm web/src/pages/section-placeholder-page.tsx
git commit -m "feat(web): implement Admin Audit screen and remove placeholders"
```

---

### Task 9: Opt-in Playwright Zitadel smoke flow, browser visual/a11y checks, docs, and final C3 gate

**Files:**
- Modify: `web/package.json`, `web/pnpm-lock.yaml`, `web/vitest.config.ts`, `web/tsconfig.node.json`, `web/eslint.config.js`, `web/.prettierignore`, `README.md`
- Create: `web/playwright.config.ts`, `web/e2e/smoke.spec.ts`, `docs/plans/2026-12-26-c3-web-screens-verification-done.md`

**Interfaces:**
- Consumes: the complete C3 web app and dev stack URL (`AXON_E2E_BASE_URL`, default `https://axongw.local:44415`).
- Produces: opt-in `pnpm run test:e2e` command (in `web/`), `docs/plans/2026-12-26-c3-web-screens-verification-done.md`.

- [ ] **Step 1: Add `@playwright/test` and wire config exclusions cleanly**

- Outside the sandbox (Windows rule for `pnpm add`), in `web/`: add `@playwright/test` as an exact `devDependency` pinned to a release older than 24 hours so pnpm 12.30.1 creates no `web/pnpm-workspace.yaml` and `docker/web.Dockerfile`'s `pnpm install --frozen-lockfile` stays green.
- Add `"test:e2e": "playwright test"` to `web/package.json` (`test` remains `"vitest run"`).
- In `web/vitest.config.ts`, add `exclude: ["node_modules/**", "dist/**", "e2e/**"]` under `test`.
- In `web/tsconfig.node.json`, include `"playwright.config.ts"` and `"e2e/**/*.ts"`.
- In `web/eslint.config.js` and `web/.prettierignore`, ignore `test-results/` and `playwright-report/`.

- [ ] **Step 2: Write `web/playwright.config.ts` and `web/e2e/smoke.spec.ts`**

- `web/playwright.config.ts`: `testDir: "./e2e"`, `use: { baseURL: process.env.AXON_E2E_BASE_URL ?? "https://axongw.local:44415", ignoreHTTPSErrors: false }`, single worker (`workers: 1`), HTML + list reporter, no webServer auto-start (runs against the running dev stack).
- `web/e2e/smoke.spec.ts`:
  - Reads `AXON_E2E_ADMIN_EMAIL`, `AXON_E2E_ADMIN_PASSWORD`, `AXON_E2E_MEMBER_EMAIL`, `AXON_E2E_MEMBER_PASSWORD` from `process.env`; calls `test.skip(...)` with a clear message naming the required env vars when any are unset (never hardcodes passwords).
  - Drives two isolated browser contexts (`memberContext`, `adminContext`):
    1. Member signs in through Zitadel Login V2; if on `/pending`, admin signs in through Zitadel, approves the member in `/admin/users`, and member clicks `"Check status"` to enter the shell.
    2. Member opens `/tokens`, creates a token, verifies the one-time secret appears and the masked prefix appears in the list, then revokes it.
    3. Member opens `/teams`, creates a uniquely named smoke team, creates an invite link, and copies the `<web_url>/invite#<code>` URL.
    4. Admin opens that `/invite#<code>` link, confirms joining the team, and lands on the team page; admin visits `/admin/audit` and sees recent events.
    5. Member deletes the smoke team by typing its name so the dev database stays tidy.

- [ ] **Step 3: Final browser pass across all C3 screens**

Each screen was checked in its own task; this pass catches what later tasks changed in shared components. Using the local mock harness (`pnpm exec vite --port 44425 --strictPort` + `!tmp/c3/mock.js` via Playwright), capture screenshots into `!tmp/c3/` at `360`, `640`, and `1440` px in both `dark` and `light` themes for:
- Home, Profile (OIDC and `api_key`), Tokens (table + create reveal dialog), Teams (list + team detail owner/member + `/invite#<code>` + Pending "I have an invite"), Admin Users (list + ownerless teams with `can_delete: true/false` + user detail dialog), Admin Audit (filtered timeline).
Apply the [Browser harness](#browser-harness) pass criteria and fix any defect found before proceeding.

- [ ] **Step 4: Update `README.md` and write `docs/plans/2026-12-26-c3-web-screens-verification-done.md`**

- `README.md`: add one concise line under `## Development checks` documenting the opt-in `pnpm run test:e2e` smoke test (with its `AXON_E2E_*` env vars and `pnpm exec playwright install chromium` prerequisite).
- Create `docs/plans/2026-12-26-c3-web-screens-verification-done.md` with the live human checks for the C3 exit. Give each entry its item, why an agent cannot do it (it needs account passwords, the vault's local key, or a real Zitadel session) and its trigger (the C3 exit):
  1. **Member approval, tokens, teams, invites, and audit (`oidc` mode):** sign in as `member@axongw.dev` (landing on `/pending`, or after resetting the member row), approve them as `admin@axongw.dev` in `/admin/users` (checking joined teams & inviter on pending detail), confirm member enters the shell on `"Check status"`, creates and revokes a gateway token in `/tokens` (verifying one-time reveal and `axk_...••••` mask), creates a team and invite link in `/teams`, and `admin@axongw.dev` joins via `/invite#<code>`; confirm events appear in `/admin/audit` with kind/time/user filters.
  2. **Signed-out invite link through Zitadel:** open a fresh invite link `/invite#<code>` in a signed-out browser, sign in through Zitadel, confirm `#<code>` survives the redirect, confirm and redeem, and verify `"Open in the app"` carries `io.github.asm2025.axon.dev:/invite/<code>`.
  3. **Ownerless team recovery and `sole_team_owner`:** attempt to delete a user who is sole owner of a team (verify team name + recovery guidance), disable the user, settle the team in "Teams without an active owner" (Make owner / Remove as owner / Delete team), then delete or re-enable the user.
  4. **`api_key` mode Profile:** verify `/profile` explains the local key and hides IdP fields, account link, and account deletion.
  5. **Opt-in Playwright smoke run:** run `pnpm run test:e2e` against the running dev stack with the `AXON_E2E_*` env vars set and confirm it passes.

- [ ] **Step 5: Run the full C3 exit verification gate**

Run (from repo root, and `backend/` for xtask):
```bash
./js.sh check
./js.sh audit
(cd backend && cargo xtask openapi --check && cargo xtask tokens --check)
bash tests/scripts/run.sh test_docker_files.sh
bash docker/ci/check.sh
bash docker/ci/smoke.sh
```
Expected: every command exits `0` (`./js.sh check` runs `typecheck`, `lint`, `format:check`, all Vitest tests, and `vite build`; `docker/ci/smoke.sh` builds and verifies `docker/web.Dockerfile` with `--frozen-lockfile` and CSP checks).

- [ ] **Step 6: Commit**

```bash
git add web/package.json web/pnpm-lock.yaml web/playwright.config.ts web/e2e/smoke.spec.ts web/vitest.config.ts web/tsconfig.node.json web/eslint.config.js web/.prettierignore README.md docs/plans/2026-12-26-c3-web-screens-verification-done.md
git commit -m "test(web): add opt-in Playwright smoke flow and C3 verification checklist"
```

## Out of scope

- CLI shell (`axon-cli`, `loopback` feature, and `axon-client` complete sign-out): 04 C4.
- Flutter app, Rust bridge, and flavor deep-link handling on devices: 04 C5–C6.
- `web` and `app` CI jobs, CodeQL JavaScript/TypeScript, and `web/AGENTS.md` / `web/CLAUDE.md`: 04 C7.
- Chat, providers, key vault, usage charts, and CLI manager UI: contracts 05–08.

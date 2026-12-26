# C2a: Web and Zitadel Design System Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Bring the C2 web screens and the development Zitadel login into visual agreement with the design system, and give C3 tested shared controls.

**Architecture:** Fix the shared React components first, then the status screens, then the shell. `cargo xtask zitadel-bootstrap` applies Zitadel's own branding settings to the default organization, with colors read from `tokens.json`, so every clone gets the same login page on a fresh or existing instance.

**Tech Stack:** React, TypeScript, Tailwind CSS, Radix, Lucide, i18next, Vitest, Testing Library, MSW; Rust `xtask` with `axon-http` and wiremock; development Zitadel v4.22.1 with Login V2.

**Spec:** [Design system](../design/system/README.md), [contract 04, Web](../contracts/04.%20Client%20shells.md#web-web), [contract 03, Zitadel bootstrap](../contracts/03.%20Infrastructure%20and%20tooling.md#zitadel-bootstrap) and the [C2 plan](2026-12-26-c2-web-scaffold-sign-in-and-shell.md).

## Global Constraints

- **Source order.** When design sources disagree, the first one that speaks wins: contract 04, the design system `README.md`, `components/<name>/README.md`, then `components/bundle.css` and `preview.html`. WCAG AA text contrast (4.5:1) beats all of them. The decisions already made from this order are in the tables of Tasks 1 to 3; do not reopen them.
- Keep the C2 routes, roles, status transitions and placeholder pages. Do not change OIDC PKCE, callback, renewal, sign-out, storage or local key behavior.
- `docs/design/system/components/bundle.css` is a reference. Never import it into the web client.
- Colors, fonts and type come from the generated tokens. Never edit `web/src/styles/tokens.css` by hand.
- US English and sentence case. New UI text goes in `web/src/i18n/locales/en-US.json`.
- No credential forms in React beyond the existing local key field, no new DOM overrides in the hosted login, no CSP change, and no theme shared across origins. QA and production issuers are untouched.
- Screenshots use synthetic data only, and stay in the git-ignored `!tmp/c2a/`. Never capture a real key, token, callback URL or authorization parameter.
- Run only the tests named in each task. The full `./js.sh check` runs once, in Task 5.

## Review Focus

| Condition | Expected result | Test |
| --- | --- | --- |
| System theme changes while storage is blocked | The palette follows the system | Task 1, `theme_provider_tracks_system_changes_without_storage` |
| Rejected local key | The field is described by the error, and the key is not in the page text | Task 2, `rejected_key_describes_the_field_and_is_not_echoed` |
| Four-digit pending count | The link names the count; the 64 px rail shows no clipped number | Task 3, `four_digit_pending_count_stays_out_of_the_rail` |
| An admin is demoted while on an admin page | Admin links go away and the page returns to Home | Task 3, `demoted_admin_loses_admin_navigation` |
| Bootstrap reruns on an instance that is already branded | It succeeds and uploads the current assets | Task 4, `rerun_accepts_an_unchanged_label_policy` |

## Browser harness

jsdom cannot check layout, so Tasks 1 to 3 and 5 also look at the real page with mock data. Set this up once, before changing code.

- Serve the client beside the running stack, which already holds port 44415: in `web/`, `pnpm exec vite --port 44425 --strictPort`.
- Drive `https://axongw.local:44425` with Playwright (the `browser_run_code_unsafe` tool). Keep the script in `!tmp/c2a/mock.js`.
- Intercept with `page.route`. `/config.json` answers `{"API_BASE_URL": "https://axongw.local:44425", "ENV": <env>}`, so API calls stay on one origin and need no CORS headers. `/api/v1/auth/config`, `/api/v1/me` and `/api/v1/admin/users` answer the shapes built in `web/src/test/msw/handlers.ts`.
- For signed-in states use `mode: "api_key"` and set `sessionStorage["axon.api_key"]` to `axk_` plus 43 `v` characters in an init script. For the signed-out OIDC screen use `mode: "oidc"` and set `sessionStorage["axon.oidc.signed_out"]` to `1`, which stops the `prompt=none` redirect.

| Scenario | Mock |
| --- | --- |
| Sign in, OIDC and local key | as above, and no stored key |
| Rejected key | `/api/v1/me` answers 401 `unauthenticated` with a 64-character request id |
| Bootstrap error | `/api/v1/auth/config` answers 503 `service_unavailable` |
| Pending, disabled | `pendingMe()`; 403 `account_disabled` |
| Member, admin | `activeMemberMe()`; `activeAdminMe()` with a pending total of 1234 |
| Long name | `display_name` of 80 characters with no space |
| Production | `ENV: "production"` |

---

## Task 1: Shared controls

**Files:**
- Modify: `web/src/components/ui/{button,input,sheet,tooltip}.tsx`, `web/src/components/status/{env-chip,status-badge}.tsx`, `web/src/components/theme/theme-switcher.tsx`, `web/src/components/feedback/problem-alert.tsx`
- Modify (type recipes only): `web/src/App.tsx`, `web/src/components/shell/{sidebar,mobile-nav}.tsx`, `web/src/pages/*.tsx`, `web/src/routes/guards.tsx`
- Modify: `docs/design/system/README.md` (the "Disabled" line)
- Test: `web/src/components/components.test.tsx`, `web/src/styles/app-css.test.ts`, `web/src/theme/theme.test.tsx`

**Interfaces:**
- Produces: `ProblemAlert` accepts an optional `id?: string`, set on its root element. `Field` joins a caller's `aria-describedby` with its own help or error id. Task 2 uses both.

Decisions:

| Control | Now | Target |
| --- | --- | --- |
| Type sizes | Literal `text-[14px] leading-[22px]` and `text-[12px] leading-[18px]` | `body`, `body-strong` (when `font-medium`) and `caption` |
| Button, small | 12 px label | `text-[13px]`, still 28 px high |
| Button, secondary hover | `hover:bg-surface` | `hover:border-line-strong`, same fill |
| Button, danger hover | `hover:bg-raised` | `hover:border-danger`, same fill |
| Button, disabled | Transparent fill | Keep. `ink-faint` on an `accent` fill is unreadable, so the README line changes instead |
| Input | 34 px high | `h-[36px]` |
| Input, mono | `label-mono` overridden to 14 px | `code` recipe (13 px) in place of `body` |
| Input, placeholder | `ink-muted` | Keep. `ink-faint` on `raised` is 4.2:1 in light |
| Field label | 14 px | `text-[13px] leading-[18px] font-medium` |
| StatusBadge | 14 px sans, `ink` word | `label-mono`, and glyph and word both in the state color; the `idle` word is `ink-muted` |
| EnvChip | `px-1.5`, `gap-1` | `px-2`, `gap-1.5` |
| ThemeSwitcher | 12 px label, 16 px icons | `text-[13px] leading-[18px] font-medium`; icons `size-5 min-[600px]:size-4`; the pressed segment gets `ring-1 ring-line` |
| Sheet close icon | 16 px | 20 px, because the sheet is phone only |
| ProblemAlert request id | `ink-faint` | `ink-muted`, because people copy it; `break-all` on the code and the id |

- [ ] **Step 1: Record the baseline.** In `backend/`, run `cargo xtask tokens --check` (expected: exit 0). Capture every harness scenario at 360, 640 and 1440 px in both themes into `!tmp/c2a/before/`.

- [ ] **Step 2: Write the failing tests.**

In `app-css.test.ts`, walk `src/**/*.tsx` (skip `*.test.tsx`):

```ts
it("components_use_type_recipes_for_body_and_caption", () => {
  for (const file of tsxFiles) {
    expect(readFileSync(file, "utf8"), file).not.toMatch(/text-\[1[24]px\]/);
  }
});
```

In `components.test.tsx`:

```tsx
it("status_badge_colors_the_word_and_keeps_idle_readable", () => {
  const { rerender } = render(<StatusBadge state="down" label="Circuit open" />);
  expect(screen.getByText("Circuit open")).toHaveClass("text-danger");
  rerender(<StatusBadge state="idle" label="No session" />);
  expect(screen.getByText("No session")).toHaveClass("text-ink-muted");
});

it("field_joins_its_help_with_a_caller_description", () => {
  render(
    <>
      <Field label="Key" htmlFor="key" help="Kept in this tab." aria-describedby="problem" />
      <p id="problem">That key is not valid.</p>
    </>,
  );
  expect(screen.getByLabelText("Key")).toHaveAccessibleDescription(
    "That key is not valid. Kept in this tab.",
  );
});

it("mono_input_uses_the_code_recipe", () => {
  render(<Field label="Key" htmlFor="key" mono />);
  expect(screen.getByLabelText("Key")).toHaveClass("code");
  expect(screen.getByLabelText("Key")).not.toHaveClass("body");
});

it("problem_alert_wraps_long_request_ids", () => {
  render(<ProblemAlert id="p" code="internal" requestId={"r".repeat(64)} />);
  expect(screen.getByRole("alert")).toHaveAttribute("id", "p");
  expect(screen.getByText("r".repeat(64))).toHaveClass("break-all", "text-ink-muted");
});
```

In `theme.test.tsx`, `theme_provider_tracks_system_changes_without_storage`: make `getItem` and `setItem` throw as the existing storage test does, render with `installMatchMedia(false)`, expect `data-theme` `dark`, call `act(() => media.set(true))`, expect `light`.

- [ ] **Step 3: Run them.** In `web/`: `pnpm exec vitest run src/components src/styles src/theme`. Expected: the five tests above in `app-css.test.ts` and `components.test.tsx` fail. The theme test may pass at once; it pins existing behavior.

- [ ] **Step 4: Apply the decisions table.** The recipes live in the `components` layer, so a utility such as `text-[13px]` still overrides them. Keep `app.css` and the numeric Tailwind spacing scale unchanged. In the design system README, the Disabled line becomes: "Disabled: `ink-faint` label, `line` border, transparent fill; explain why in a tooltip or `caption`."

- [ ] **Step 5: Run the tests of the controls and of the pages that use them.** `pnpm exec vitest run src/components src/styles src/theme src/App.test.tsx`, then `pnpm typecheck` and `pnpm lint`. Expected: all pass.

- [ ] **Step 6: Check in the browser.** Both themes: hover, keyboard focus (2 px ring, 2 px offset, not clipped), disabled, invalid, open tooltip and sheet. Emulate a coarse pointer at 360 px: every target is at least 44 px and none overlap. Emulate reduced motion: no visible transition.

- [ ] **Step 7: Commit.** `style(web): align shared controls with the design system`

---

## Task 2: Sign-in and status screens

**Files:**
- Create: `web/src/components/shell/status-views.tsx`
- Modify: `web/src/components/shell/status-layout.tsx`, `web/src/routes/guards.tsx`, `web/src/App.tsx`, `web/src/pages/{sign-in,auth-callback,bootstrap-error,pending,disabled}-page.tsx`, `web/src/i18n/locales/en-US.json`
- Test: `web/src/App.test.tsx`

**Interfaces:**
- Consumes: `ProblemAlert` `id` and the `Field` description join (Task 1).
- Produces: `StatusLoading({ labelKey }: { labelKey: string })` and `StatusError({ error }: { error: ApiProblemError })`. They replace `LoadingView` and `ErrorView` in `guards.tsx` and the same markup repeated in `sign-in-page.tsx`.

Decisions:

- `StatusLayout` drops the bordered `surface` card. Content sits on `ground` at `max-w-md`, separated by whitespace. `ProblemAlert` keeps its own panel.
- The eyebrow in `pending-page.tsx` becomes `ink-muted`: without the card, `ink-faint` on light `ground` is 4.46:1. The team list keeps row hairlines with `border-y` and loses its box.
- Every status screen has one `heading-1`. `StatusError` gets the new key `auth.profile_error_title`: "Your account could not be loaded". `auth-callback-page.tsx` moves from `heading-2` to `heading-1`.
- `StatusLoading` renders its text with `role="status"`. The bootstrap loading view in `App.tsx` uses `StatusLayout` too, so the logo does not appear late.
- A rejected key stays in `ProblemAlert` below the field, with `id="api-key-problem"`, and the field points to it with `aria-describedby`. Do not add the `sealed` adornment: this key is kept in the tab, not sealed.
- The failed callback message gets the `✕` glyph, marked `aria-hidden`.

- [ ] **Step 1: Write the failing tests** in `App.test.tsx`. These cases are already covered, so do not repeat them: bootstrap retry, Back from the IdP, failed interactive sign-in, pending teams and refresh, disabled, sign-out in progress.

  - `rejected_key_describes_the_field_and_is_not_echoed`: reuse the 401 handler and `BAD_API_KEY`; after submitting, assert:

```ts
expect(screen.getByLabelText("Local key")).toHaveAccessibleDescription(/That key is not valid/);
expect(document.body).not.toHaveTextContent(BAD_API_KEY);
```

  - `profile_error_has_a_heading_and_retry`: `/api/v1/me` answers `problemResponse(problem("service_unavailable", 503, "req-503"))` with a signed-in manager at `/`; expect the heading "Your account could not be loaded" and the button "Retry".
  - `session_check_is_announced`: `/api/v1/me` never resolves; expect `role="status"` with "Checking your session…".

- [ ] **Step 2: Run them.** `pnpm exec vitest run src/App.test.tsx src/auth`. Expected: the three new tests fail, the rest pass.

- [ ] **Step 3: Implement the decisions.**

- [ ] **Step 4: Run the tests again** with the same command, then `pnpm typecheck` and `pnpm lint`. Expected: all pass.

- [ ] **Step 5: Check in the browser** at 360 and 1440 px in both themes: sign in (both modes), rejected key with the 64-character request id, bootstrap error, pending, disabled. The header wraps without overlap at 360 px with the `production` chip. Tab order follows the reading order.

- [ ] **Step 6: Commit.** `style(web): unify sign-in and account status screens`

---

## Task 3: Navigation and workspace

**Files:**
- Modify: `web/src/components/shell/{nav-items.ts,sidebar.tsx,mobile-nav.tsx}`, `web/src/pages/{home,section-placeholder,not-found}-page.tsx`
- Test: `web/src/App.test.tsx`

`not-found-page.tsx` belongs here: it renders inside `AppShell`, not `StatusLayout`.

C2 already has the 248 px sidebar, the 64 px rail with the 36 px mark, `aria-current`, `accent-soft`, the 1120 px measure and the page gutters. Change only this:

| Item | Now | Target |
| --- | --- | --- |
| Nav row | `px-2 py-2 gap-2` | `h-[34px] px-3 gap-3`; icon centered in the rail (`justify-center min-[960px]:justify-start`, but left-aligned in the More sheet) |
| Active bar | `inset-y-1` | `inset-y-2`, rounded |
| Pending count in the rail | Shown, and clipped from two digits up | `hidden min-[960px]:inline`; the rail tooltip shows the link's full name, "Users, 1234 pending" |
| Pending count color | `ink` | Keep |
| User name | 14 px | `text-[13px] leading-[18px] font-medium`, truncated |
| User role and mode | 12 px sans | `label-mono text-ink-muted` |
| Avatar | 28 px, no border | 30 px with a `line` border |
| Admin eyebrow in the More sheet | `ink-faint` | `ink-muted`, as in the sidebar |
| Display name on Home and Profile | Can overflow | `wrap-anywhere` |

- [ ] **Step 1: Write the tests** in `App.test.tsx`:

  - `four_digit_pending_count_stays_out_of_the_rail`: admin with `userPage(1234)`. In the sidebar, find the link "Users, 1234 pending"; its "1234" element has classes `hidden` and `min-[960px]:inline`. Hover the link; the tooltip has the text "Users, 1234 pending".
  - `demoted_admin_loses_admin_navigation`: start as admin at `/admin/users`, switch the `/api/v1/me` handler to `activeMemberMe()`, run `await act(() => getAuth().refreshMe())`; expect the path `/`, no "Admin" group, and no link whose name starts with "Users".
  - `more_sheet_closes_on_escape_and_returns_focus`: open More, press Escape; expect no dialog and focus on the "More" button.
  - `unknown_route_keeps_the_shell`: member at `/nope`; expect the heading "Page not found" and the sidebar.
  - `long_display_name_can_wrap_on_home`: an 80-character name with no space; in `main`, its element has the class `wrap-anywhere`.

- [ ] **Step 2: Run them.** `pnpm exec vitest run src/App.test.tsx src/components`. Expected: the pending count and long name tests fail. The other three may pass; they pin existing behavior.

- [ ] **Step 3: Apply the table.**

- [ ] **Step 4: Run the tests again**, then `pnpm typecheck` and `pnpm lint`. Expected: all pass.

- [ ] **Step 5: Check in the browser** at 360, 599, 600, 959, 960 and 1440 px in both themes, as member and as admin with 1234 pending and the long name. No horizontal scroll, no clipped rail content, the last page content is not hidden by the bottom bar, and `accent` marks at most two places per screen.

- [ ] **Step 6: Commit.** `style(web): align responsive navigation and workspace`

---

## Task 4: Brand the development Zitadel login

**Files:**
- Create: `backend/xtask/src/zitadel/branding.rs`
- Modify: `backend/xtask/src/{zitadel,main}.rs`, `backend/xtask/src/tokens/mod.rs`
- Modify: `README.md` (first-run step 5 and the `xtask` row), `docs/contracts/03. Infrastructure and tooling.md` (Zitadel bootstrap)
- Test: `backend/xtask/src/zitadel/tests.rs`

**Interfaces:**
- Consumes: `tokens::schema::{load, resolve_color, ColorPair}`. `mod schema` is private in `tokens/mod.rs`, so make it `pub(crate)`.
- Produces: `Branding::load(root: &Path) -> Result<Branding>`; `ZitadelClient::apply_branding(&self, branding: &Branding) -> Result<bool>`, true when it created the policy; `run_bootstrap(http, issuer, key, now, branding: &Branding)`; `CreatedFlags.branding: bool`.

What Zitadel v4.22.1 does, read from its source:

- The first login prompt uses the default organization's branding, with no OIDC scope. The bootstrap's machine user belongs to that organization (`Axon`) and owns it.
- An organization policy leaves the instance default alone, so "Reset" in the console restores the original look.
- Zitadel picks the primary button's text color: black at 87% or white, whichever contrasts more. On `accent` that gives 6.0:1 in dark and 5.3:1 in light.
- Login V2 loads an uploaded font. It does not show the icon, so do not upload one.
- An unchanged update answers 400 with "has not been changed", not the "No changes" text that `ensure_oidc_app` matches.
- Login V2 caches branding for up to 60 minutes.
- **Side effect:** Zitadel applies the same policy to its console and emails for this organization. No setting separates them. This is accepted for the development instance only.

Request mapping (`LabelPolicy`, camelCase JSON; the dark value goes in the field with the `Dark` suffix):

| Field | Value |
| --- | --- |
| `primaryColor` | `accent` |
| `backgroundColor` | `ground` |
| `fontColor` | `ink` |
| `warnColor` | `danger` |
| `themeMode` | `THEME_MODE_AUTO`, which keeps the login's own theme switcher |
| `hideLoginNameSuffix`, `disableWatermark` | `false`, the provider defaults |

| Upload (`POST`, multipart field `file`) | File in `docs/design/system/` |
| --- | --- |
| `assets/v1/org/policy/label/logo` | `assets/Logos/axon-lockup-on-light.svg` |
| `assets/v1/org/policy/label/logo/dark` | `assets/Logos/axon-lockup-on-dark.svg` |
| `assets/v1/org/policy/label/font` | `fonts/Onest-Variable.woff2` |

`apply_branding` runs in this order, and any other status is an error with the context "Zitadel refused the login branding":

1. `PUT management/v1/policies/label`. On 404, `POST` the same body to the same path. On 400 with "has not been changed", continue.
2. The three uploads, on every run, so a changed file is picked up.
3. `POST management/v1/policies/label/_activate` with `{}`. Without it, the changes stay a preview.

- [ ] **Step 1: Extend the fake server and write the failing tests.** Give `FakeState` `label_policy: Option<Value>`, `uploads: Vec<(String, String, Vec<u8>)>` (path, content type, body), `calls: Vec<String>` and `label_policy_status: Option<u16>`. A `PUT` answers 404 with no policy, and 400 `{"code": 9, "message": "Private Label Policy has not been changed"}` when the body is equal.

  - `branding_reads_colors_and_files_from_the_design_system`: `Branding::load(&repo_root())`; the policy serializes to exactly the mapping above, compared with `resolve_color`, not with copied hex values.
  - `bootstrap_brands_the_default_organization`: `created_flags.branding` is true; `calls` equals `["PUT policy", "POST policy", "upload logo", "upload logo/dark", "upload font", "activate"]`; each upload's content type starts with `multipart/form-data; boundary=`, and its body contains `name="file"` and the file's bytes.
  - `rerun_accepts_an_unchanged_label_policy`: the second run returns `branding: false`, uploads three files again and activates again.
  - `refused_branding_fails_the_bootstrap`: status 403; the error contains "Zitadel refused the login branding" and not `ACCESS_TOKEN`.

  Update `bootstrap_creates_resources_and_is_idempotent_against_wiremock` for the new flag and parameter.

- [ ] **Step 2: Run them.** In `backend/`: `cargo test -p xtask zitadel`. Expected: they do not compile, because `Branding` does not exist.

- [ ] **Step 3: Implement `branding.rs`.** Build the multipart body by hand: one part, with a filename and content type (`image/svg+xml` or `font/woff2`). The workspace's `reqwest` has no `multipart` feature, and one part does not justify a new dependency. Fail if the boundary occurs in the file.

- [ ] **Step 4: Wire it in.** `run_bootstrap_command` loads `Branding` from `root` before it contacts Zitadel, and prints `login branding (created|existing)` with the other results. Update the module comments in `main.rs` and `zitadel.rs`.

- [ ] **Step 5: Run the checks.** `cargo test -p xtask`, `cargo clippy -p xtask --all-targets -- -D warnings`, `cargo fmt --check`. Expected: all pass.

- [ ] **Step 6: Apply it to the running development instance.** Run `cargo xtask zitadel-bootstrap` twice; expected `login branding (created)`, then `(existing)`, both exit 0. Run `./compose.sh restart` to clear the login's cache.

- [ ] **Step 7: Check the hosted login in a browser.** Start from the Sign in button on 44415. At the login name prompt, and at the password prompt for `member@axongw.dev`, in light and dark: axon lockup, `ground` page, `accent` button with readable text, Onest (including bold, which the browser may synthesize), and a working password toggle. The console shows no CSP error. Do not submit a password and do not save the URL.

- [ ] **Step 8: Document it.**
  - Contract 03, in the bootstrap list: the branding policy, its token mapping and assets, the console and email side effect, and the limits: no control over the button text color, shapes, spacing or copy, and white text on destructive buttons, which is 3.3:1 on dark `danger`.
  - README step 5: the bootstrap also brands the login. On an instance that was already running, restart with `./compose.sh restart`. To undo it, reset the branding of the `Axon` organization in the Zitadel console; the next bootstrap applies it again.
  - Do not use `docs/configuration.md`: it documents axon's own settings.

- [ ] **Step 9: Commit.** `feat(xtask): brand the development Zitadel login`

---

## Task 5: Final checks and handoff

**Files:**
- Create: `docs/plans/2026-12-26-c2a-web-and-zitadel-design-system-verification.md`
- Modify: `docs/contracts/04. Client shells.md`

- [ ] **Step 1: Run the full gate once.** `cargo xtask tokens --check` in `backend/`, and `./js.sh check` at the root. Expected: both exit 0.

- [ ] **Step 2: Capture `!tmp/c2a/after/`** with the same scenarios, widths and themes as the baseline. Compare them, and fix every defect found. Put the results in the final report, not in the verification file: that file holds human checks only.

- [ ] **Step 3: Update contract 04.** Add "C2a: Design system alignment" between C2 and C3, with this plan's goal and exit, and change the order line to `C1 -> C2 -> C2a -> C3`. In C3, name the references: Tokens follows KeyVault, Users and Audit follow UsageAudit and the README's table rules, Profile and Teams follow Input and Button.

- [ ] **Step 4: Write the verification file** with these human checks, each with its reason and trigger ("before 04 C3 starts"):
  - Full sign-in through the branded login as admin and as member: a wrong password message, the password toggle, callback and sign-out, in both themes.
  - The Zitadel console is still readable with the organization's branding, in both themes.
  - Touch targets and the More sheet on a real phone or tablet.

- [ ] **Step 5: Remind the user** in the final report that "Expired session and sign-out after the C2 review fixes" in the [C2 verification file](2026-12-26-c2-web-scaffold-sign-in-and-shell-verification.md) is still open and is due before C3. Skip this if it has been resolved by then.

- [ ] **Step 6: Commit.** `docs: record C2a in the contracts and list its human checks`

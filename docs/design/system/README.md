axon is a self-hosted AI gateway and coding agent: one OpenAI-compatible endpoint that fans out across Groq, Google AI Studio, OpenRouter, Cloudflare Workers AI, Cohere, AI Horde, Ollama and ephemeral Kaggle T4 compute, and falls back when one fails. The interface should feel like a well-set technical journal: warm neutrals, real typography, hairlines instead of boxes, and one sharp vermilion signal that marks where the request actually went.

This system covers four clients — the REST/SSE server's own pages, `axon-cli`, the React web app and the Flutter app (Android, iOS, Windows, macOS, Linux). Use the same tokens on all of them.

## Principles

1. **Show the route.** Every answer names the provider and model that served it (`X-Gateway-Provider`, `X-Gateway-Model`). The serving provider is the one place `accent` appears in a transcript.
2. **Structure from alignment, not containers.** Separate regions with a 1px `line` hairline and whitespace (`space-5`, `space-6`). No shadowed cards, no nested boxes.
3. **One accent, spent sparingly.** `accent` marks the primary action, the active location and the live route — at most two places per screen, not counting the user's avatar in the sidebar. Everything else is `ink`, `ink-muted`, `ink-faint` on warm neutrals.
4. **Numbers are data.** Token counts, latency, cost and quotas are set in `metric` / `metric-lg` (JetBrains Mono, `tabular-nums`) so columns line up and values don't jitter while streaming.
5. **Secrets never render.** Keys are shown as a mono prefix plus a mask (`gsk_••••••••3f9a`), never in full, not even on reveal-hover.

## Voice and content

- Plain, exact and calm. Say what happened and what axon did about it: "Groq returned 429. Retried on OpenRouter in 212 ms." Not "Oops! Something went wrong."
- Sentence case for every label, button, title and menu item ("Add provider", "Rotate key"). Uppercase only in `eyebrow` labels.
- Address the user as "you"; axon speaks as "axon", not "we" or "I". The coding agent's own turns are the only first-person voice.
- Use the real identifiers in mono: provider ids (`groq`, `openrouter`, `kaggle`), model ids, header names, request ids, env names (`development`, `qa`, `production`).
- No emoji in the UI or the CLI. Status is a glyph plus a word (see Status).
- Errors map to the API's problem+json: show the human `title`, then the stable `code` and request id in `label-mono` so they can be pasted into an issue.

## Logo

The mark is a relay: one input line enters a vermilion node and branches to three terminals — a request arriving once and fanning out to providers. Files are in the **Logos** asset group.

- **Mark** (`axon-mark.svg`, square 32×32 viewBox) for the favicon, the CLI banner, the sidebar rail (36px) and avatars of the gateway in chat. Minimum 16px.
- **Lockup** (`axon-lockup.svg`, mark + `axon` wordmark in Bricolage Grotesque Bold, outlined) for the expanded sidebar header, the sign-in screen and docs. Minimum 20px tall.
- **App icon** (`axon-app-icon.svg`, 1024×1024) — the mark on a `ground` charcoal tile, radius 224. Use it for Android adaptive, iOS, macOS, Windows and Linux icons; the OS applies its own mask.
- Inline the adaptive SVGs so they theme: ink is `currentColor` (set `color: var(--ink-logo)`), the node is `var(--signal, #f04f1c)`. In an `<img>` (README badges, emails, GitHub) use the fixed `-on-dark` / `-on-light` files instead.
- Clear space: one node diameter (10 units of the 32-unit grid) on every side. Do not recolor the node, outline the mark, add effects or set the wordmark in another face. The wordmark is always lowercase `axon`; in running text the product is "axon".

## Color

Two themes, plus **System** (follow `prefers-color-scheme`). Dark is the reference theme.

| Layer   | Token         | Use                                           |
| ------- | ------------- | --------------------------------------------- |
| Page    | `ground`      | Behind sidebar and workspace                  |
| Panel   | `surface`     | Transcript column, tables, panels, sheets     |
| Control | `raised`      | Inputs, secondary buttons, hovered rows, code |
| Rule    | `line`        | Every structural hairline                     |
| Edge    | `line-strong` | Input and control borders that must be seen   |

- Text: `ink` for primary content, `ink-muted` for secondary, `ink-faint` for eyebrows, placeholders and idle glyphs. `ink-faint` is below 4.5:1 on some grounds (see its usage note): never use it for anything the user must read to act.
- `accent` (vermilion — `#ff5a26` dark, `#c43a0b` light) is the only chromatic UI color besides status. Fill primary buttons with `accent` and label them in `on-accent`. Active nav item: `accent-soft` background, `ink` label, a 2px `accent` bar on the leading edge of the row (an indicator, not a card border).
- `signal` (`#f04f1c`) is the brand constant for the logo, cover and icon. Do not use it in UI controls.
- No gradients, glows, glass or blur anywhere. Floating layers (menus, popovers, command palette) get `surface`, a `line` border and `shadow-float`; nothing else casts a shadow.

### Status

Provider health, Kaggle sessions and audit results share one vocabulary. Every status is **glyph + word + color**, so it survives color blindness and monochrome terminals.

| State                             | Glyph | Token       | Where                                                                          |
| --------------------------------- | ----- | ----------- | ------------------------------------------------------------------------------ |
| Serving                           | ◆     | `accent`    | The provider that fulfilled this request; the live route in the fallback chain |
| Healthy / session active          | ●     | `success`   | Provider list, Kaggle session running, 2xx                                     |
| Rate-limited / degraded / warming | ▲     | `warning`   | 429 with reset time, p95 over budget, Kaggle session starting                  |
| Down / circuit open               | ✕     | `danger`    | 5xx, timeouts, open breaker, failed auth                                       |
| Idle / cold / disabled            | ○     | `ink-faint` | No Kaggle session, provider turned off, pending user; the word is `ink-muted`  |

Put the remaining quota or reset time next to the word in `metric` ("▲ Rate-limited · resets 00:42").

## Typography

- **Bricolage Grotesque** (`display`) for display and headings: bold weights, tight tracking (`-0.01em` to `-0.03em`), optical size set per style. Never for body text or numbers.
- **Onest** (`sans`) for all UI and reading text: `body` by default, `body-lg` for chat messages, `body-strong` for button labels and emphasis, `caption` for helper text.
- **JetBrains Mono** (`mono`) for `eyebrow` (always uppercase, `0.08em`), `label-mono` identifiers, `metric` / `metric-lg` numbers and `code`. Set `font-variant-numeric: tabular-nums` on every element that shows a number — counts, latency, cost, timestamps.
- One `display-*` style per screen at most. Headings stay sentence case.
- The font files are in `fonts/` (variable, Latin subset). Flutter: bundle the same three families as assets; CLI: inherits the terminal font.

## Spacing and layout

- 4px base: `space-1` … `space-8`. Use `space-5` (24px) inside desktop panels and `space-4` (16px) on mobile; `space-6` as the workspace gutter.
- **Shell:** a left sidebar (`sidebar-width`, 248px by default; the user can resize or unpin it) on `ground` with a `line` divider, holding the lockup, primary navigation (Chat, Providers, Vault, Usage, Audit, Admin), the environment indicator under the lockup and the user card, which opens the account menu, at the bottom. The theme switcher sits at the top right of the workspace. Below 960px it collapses to `rail-width` (64px) with the 36px mark; on phones it becomes a bottom navigation bar plus a sheet.
- **Environment indicator:** `label-mono` text in a `radius-xs` chip with a `line` border — `development`, `qa`, `production`. Production adds a `warning` ▲ so nobody mistakes it for a sandbox.
- **Theme switcher:** a three-segment control (System / Light / Dark) at the top right of the workspace, and in the More sheet on phones; System is the default.
- Management views cap at `content-max` (1120px); the chat transcript at `chat-measure` (720px).
- Tables: no zebra stripes, no vertical rules; `line` between rows, `eyebrow` column headers, numbers right-aligned in `metric`.

## Shape and borders

- `radius-xs` (3px) for badges and chips, `radius-sm` (6px) for buttons and inputs, `radius-md` (10px) for panels, the composer and code blocks, `radius-lg` (16px) for mobile sheets, `radius-full` for dots and toggles.
- Every border is `hairline` (1px). Interactive edges use `line-strong`; structural ones use `line`.

## States and interaction

- Hover: `raised` background on rows and ghost buttons; primary buttons darken nothing — they keep `accent` and gain nothing but the cursor.
- Focus: a `focus-width` (2px) solid `focus` ring with a 2px offset on every focusable element, keyboard and touch alike. It passes 4.5:1 on all surfaces in both themes.
- Disabled: `ink-faint` label, `line` border, transparent fill; explain why in a tooltip or `caption`.
- Streaming: a 2px × 1em `accent` caret at the end of the growing message; the provider badge appears with the first chunk. Fallback retries happen before the first chunk, so show them as a single `caption` line above the answer ("Retried: groq ✕ 429 → openrouter ◆").
- Motion is functional only: 120ms ease-out for hover and disclosure, 200ms for sheets. Respect `prefers-reduced-motion` (drop to instant; keep the caret static).

## Iconography

No icon set exists in the source material. Use **Lucide** at 16px (20px on mobile), 1.5px stroke, in `ink-muted` (`ink` when active, `accent` only on the active nav item). This is a choice made for this system, not an inherited asset — replace it if axon adopts its own set. Status uses the text glyphs ◆ ● ▲ ✕ ○, not icons.

## CLI

`axon chat` and `axon code` inherit the terminal's own foreground and background. Map tokens to ANSI so it works on any theme: `accent` → 256-color 202 (truecolor `#ff5a26` when `COLORTERM=truecolor`), `success` → 2, `warning` → 3, `danger` → 1, `ink-muted` → dim. Print the provider route as `◆ groq/llama-3.3-70b · 412 ms` after each answer. Honor `NO_COLOR`.

## Components and views

Styles live in `components/bundle.css` (classes prefixed `ax-`), loaded after `tokens.css`. Wrap a screen in `.ax`. There is no JavaScript bundle; each component's README says what markup to provide.

- **Actions and forms:** Button, Input, ThemeSwitcher.
- **Status:** StatusBadge (status, provider chip, environment chip).
- **Shell:** Sidebar.
- **Views:** ChatWorkspace, ProviderChain, KeyVault, UsageAudit, MobileApp. Use them as the reference layouts for the web app and the Flutter client.

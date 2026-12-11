You are designing the brand identity and UI system for **axon** — a self-hosted, multi-client AI gateway and coding agent that exposes a single OpenAI-compatible endpoint (`/v1/chat/completions`) and transparently fans out, normalizes, and falls back across multiple LLM providers (Groq, Google AI Studio, OpenRouter, Cloudflare Workers AI, Cohere, AI Horde, Ollama, and ephemeral Kaggle T4 compute).

axon ships four clients:

1. REST API (`axon-server`)
2. CLI chat & coding agent (`axon chat`, `axon code`)
3. React web app (chat, provider/key management, usage & audit)
4. Flutter desktop + mobile app (Android, iOS, Windows, macOS, Linux)

### Phase 1 Deliverable (Start Here): SVG Logo

Design the **axon** logo as a clean, standalone SVG first, before moving on to the web/mobile UI.

- **Concept:** An axon relays a signal from one source and branches it out to multiple terminals. The mark should evoke signal routing, convergence/fan-out, or a relay node—minimalist, geometric, and instantly recognizable at 16×16 (favicon/CLI), 36×36 (sidebar), and app-icon sizes.
- **Variants:** Provide:
    1. The standalone icon mark (square `viewBox`).
    2. The horizontal lockup (icon + `axon` wordmark).
- **Technical rules:** Pure flat vector paths, no gradients, no drop shadows, no embedded raster images. Use `currentColor` or a CSS variable (e.g., `var(--ink-logo)`) for the primary ink so it adapts cleanly between light and dark themes, plus one accent color.

### Phase 2 Deliverable: Design System & UI (Web + Mobile)

Once the logo is approved, design the web and mobile interfaces using an **editorial-technical, warm-minimal** aesthetic—avoiding generic AI SaaS tropes (no purple/blue gradients, no glowing glassmorphism, no shadowed hover-lift card grids, no generic hero banners).

- **Color & Surface Tokens (Light + Dark + System):**
    - **Dark:** Deep warm charcoal ground (`#121012`), elevated surface (`#1b181a`), raised control (`#242022`), hairline borders (`#2f2a2d`), off-white ink (`#f4eff1`), muted/faint secondary ink (`#aea4a9` / `#8c8388`).
    - **Light:** Warm off-white ground (`#f6f3f1`), crisp white surface (`#ffffff`), raised control (`#f1ece9`), hairline borders (`#e5ddd9`), deep charcoal ink (`#1d1a1c`), muted secondary ink (`#5f565b` / `#776e73`).
    - **Accent:** Pick **one** sharp, distinctive accent color (not default blue/indigo) and spend it sparingly on primary CTAs, active indicators, and key status highlights. Ensure WCAG-readable contrast shades on both light and dark surfaces.
- **Typography:**
    - Display / Headings: `Bricolage Grotesque` (tight tracking, bold weights).
    - Body / UI: `Onest` (clean, legible).
    - Labels / Eyebrows / Metrics / Code: `JetBrains Mono` (uppercase `0.08em` tracking for section labels, `tabular-nums` for all numbers and token counts).
- **Layout & Craft:**
    - Structure comes from alignment, generous whitespace, and `1px` hairline borders—not heavy boxes or shadows.
    - Persistent left sidebar (navigation, environment indicator, user card) + fluid main workspace with a 3-state theme switcher (System / Light / Dark).
    - Build real, functional views for axon: Chat workspace (streaming + provider badge `X-Gateway-Provider`), Provider & Fallback Chain status (showing health/rate-limits/Kaggle session state), Encrypted Key Vault, and Usage/Audit timeline.

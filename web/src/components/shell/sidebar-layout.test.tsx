import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { API_KEY_STORAGE_KEY } from "@/auth/storage";
import {
  SIDEBAR_DEFAULT,
  SIDEBAR_MAX,
  SIDEBAR_MIN,
  SIDEBAR_PINNED_KEY,
  SIDEBAR_WIDTH_KEY,
} from "@/components/shell/sidebar-layout";
import { activeMemberMe, apiKeyBootstrap, meHandler, teamsHandler } from "@/test/msw/handlers";
import { server } from "@/test/msw/server";
import { renderApp } from "@/test/render";

/** A window at least 960 px wide; `set(false)` narrows it to the rail. */
function wideWindow() {
  let wide = true;
  const listeners = new Set<() => void>();
  vi.spyOn(window, "matchMedia").mockImplementation(
    (query) =>
      ({
        get matches() {
          return query === "(min-width: 960px)" && wide;
        },
        media: query,
        addEventListener: (_type: string, listener: () => void) => listeners.add(listener),
        removeEventListener: (_type: string, listener: () => void) => listeners.delete(listener),
      }) as unknown as MediaQueryList,
  );
  return {
    set(next: boolean) {
      wide = next;
      act(() => listeners.forEach((listener) => listener()));
    },
  };
}

async function renderShell() {
  window.sessionStorage.setItem(API_KEY_STORAGE_KEY, `axk_${"v".repeat(43)}`);
  const app = renderApp({ bootstrap: apiKeyBootstrap() });
  const title = await screen.findByRole("heading", { name: "Home" });
  return { ...app, title };
}

const handle = () => screen.getByRole("separator", { name: "Resize sidebar" });
const noOverlay = () => waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

describe("sidebar pinning and resizing", () => {
  beforeAll(() => server.listen({ onUnhandledFrame: "error" }));
  beforeEach(() => {
    window.localStorage.clear();
    server.use(meHandler(activeMemberMe()));
  });
  afterEach(() => {
    server.resetHandlers();
    window.sessionStorage.clear();
    window.localStorage.clear();
    vi.restoreAllMocks();
  });
  afterAll(() => server.close());

  it("default_width_matches_the_design_token", () => {
    const tokens = readFileSync(resolve(process.cwd(), "src/styles/tokens.css"), "utf8");
    expect(tokens).toContain(`--sidebar-width: ${SIDEBAR_DEFAULT}px;`);
  });

  it("unpinning_hides_the_sidebar_and_is_remembered", async () => {
    wideWindow();
    const user = userEvent.setup();
    const { unmount } = await renderShell();
    expect(screen.queryByRole("button", { name: "Open sidebar" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Unpin sidebar" }));
    expect(screen.queryByTestId("sidebar")).not.toBeInTheDocument();
    expect(screen.queryByRole("separator")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open sidebar" })).toHaveFocus();
    expect(window.localStorage.getItem(SIDEBAR_PINNED_KEY)).toBe("false");
    unmount();
    await renderShell();
    expect(screen.queryByTestId("sidebar")).not.toBeInTheDocument();
  });

  it("menu_button_opens_the_overlay_and_pinning_docks_it", async () => {
    window.localStorage.setItem(SIDEBAR_PINNED_KEY, "false");
    wideWindow();
    const user = userEvent.setup();
    await renderShell();
    const open = screen.getByRole("button", { name: "Open sidebar" });
    await user.click(open);
    await screen.findByRole("dialog");
    await user.keyboard("{Escape}");
    await noOverlay();
    expect(open).toHaveFocus();
    await user.click(open);
    const overlay = within(await screen.findByRole("dialog"));
    await user.click(overlay.getByRole("button", { name: "Pin sidebar" }));
    expect(await screen.findByTestId("sidebar")).toBeInTheDocument();
    await noOverlay();
    expect(screen.getByRole("button", { name: "Unpin sidebar" })).toHaveFocus();
    expect(window.localStorage.getItem(SIDEBAR_PINNED_KEY)).toBe("true");
  });

  it("choosing_a_page_closes_the_overlay", async () => {
    server.use(teamsHandler([]));
    window.localStorage.setItem(SIDEBAR_PINNED_KEY, "false");
    wideWindow();
    const user = userEvent.setup();
    await renderShell();
    await user.click(screen.getByRole("button", { name: "Open sidebar" }));
    const overlay = within(await screen.findByRole("dialog"));
    await user.click(overlay.getByRole("link", { name: "Teams" }));
    expect(await screen.findByRole("heading", { name: "Teams" })).toBeInTheDocument();
    expect(await screen.findByText("No teams yet.")).toBeInTheDocument();
    await noOverlay();
  });

  it("edge_hover_opens_without_taking_focus_and_leaving_hides_it", async () => {
    window.localStorage.setItem(SIDEBAR_PINNED_KEY, "false");
    wideWindow();
    const user = userEvent.setup();
    const { title } = await renderShell();
    await user.hover(screen.getByTestId("sidebar-edge"));
    const overlay = await screen.findByRole("dialog");
    expect(overlay).not.toContainElement(document.activeElement as HTMLElement);
    await user.hover(overlay);
    await user.hover(title);
    await noOverlay();
  });

  it("edge_opened_overlay_stays_once_used", async () => {
    window.localStorage.setItem(SIDEBAR_PINNED_KEY, "false");
    wideWindow();
    const user = userEvent.setup();
    const { title } = await renderShell();
    await user.hover(screen.getByTestId("sidebar-edge"));
    const overlay = await screen.findByRole("dialog");
    await user.click(within(overlay).getByRole("navigation"));
    await user.hover(title);
    await new Promise((done) => setTimeout(done, 500));
    expect(screen.getByRole("dialog")).toBeInTheDocument();
  });

  it("dragging_resizes_within_limits_and_is_remembered", async () => {
    // jsdom refuses to capture a pointer that only a test event made.
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => undefined);
    wideWindow();
    const { unmount } = await renderShell();
    fireEvent.pointerDown(handle(), { button: 0, clientX: 250 });
    fireEvent.pointerMove(handle(), { clientX: 302 });
    expect(handle()).toHaveAttribute("aria-valuenow", "300");
    fireEvent.pointerMove(handle(), { clientX: 5000 });
    expect(handle()).toHaveAttribute("aria-valuenow", String(SIDEBAR_MAX));
    fireEvent.pointerMove(handle(), { clientX: 322 });
    fireEvent.pointerUp(handle());
    fireEvent.pointerMove(handle(), { clientX: 400 });
    expect(handle()).toHaveAttribute("aria-valuenow", "320");
    expect(window.localStorage.getItem(SIDEBAR_WIDTH_KEY)).toBe("320");
    unmount();
    await renderShell();
    expect(handle()).toHaveAttribute("aria-valuenow", "320");
  });

  it("open_overlay_resizes_and_stays_open", async () => {
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => undefined);
    window.localStorage.setItem(SIDEBAR_PINNED_KEY, "false");
    wideWindow();
    const user = userEvent.setup();
    const { title } = await renderShell();
    expect(screen.queryByRole("separator")).not.toBeInTheDocument();
    await user.hover(screen.getByTestId("sidebar-edge"));
    const overlay = await screen.findByRole("dialog");
    expect(overlay).toContainElement(handle());
    fireEvent.pointerDown(handle(), { button: 0, clientX: 250 });
    act(() => handle().focus());
    fireEvent.pointerMove(handle(), { clientX: 352 });
    fireEvent.pointerUp(handle());
    expect(overlay).toHaveStyle({ width: "350px" });
    expect(window.localStorage.getItem(SIDEBAR_WIDTH_KEY)).toBe("350");
    await user.hover(title);
    await new Promise((done) => setTimeout(done, 500));
    expect(screen.getByRole("dialog")).toBeInTheDocument();
  });

  it("keyboard_resizes_and_double_click_resets", async () => {
    wideWindow();
    const user = userEvent.setup();
    await renderShell();
    act(() => handle().focus());
    await user.keyboard("{ArrowRight}");
    expect(handle()).toHaveAttribute("aria-valuenow", String(SIDEBAR_DEFAULT + 16));
    await user.keyboard("{Home}{ArrowLeft}");
    expect(handle()).toHaveAttribute("aria-valuenow", String(SIDEBAR_MIN));
    await user.keyboard("{End}");
    expect(handle()).toHaveAttribute("aria-valuenow", String(SIDEBAR_MAX));
    await user.dblClick(handle());
    expect(handle()).toHaveAttribute("aria-valuenow", String(SIDEBAR_DEFAULT));
  });

  it.each(["", "abc", "null", "99999", "-5"])("bad_saved_width_%j_is_safe", async (saved) => {
    window.localStorage.setItem(SIDEBAR_WIDTH_KEY, saved);
    wideWindow();
    await renderShell();
    const width = Number(handle().getAttribute("aria-valuenow"));
    expect(width).toBeGreaterThanOrEqual(SIDEBAR_MIN);
    expect(width).toBeLessThanOrEqual(SIDEBAR_MAX);
  });

  it("works_without_storage", async () => {
    wideWindow();
    await renderShell();
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("denied", "SecurityError");
    });
    await userEvent.setup().click(screen.getByRole("button", { name: "Unpin sidebar" }));
    expect(screen.queryByTestId("sidebar")).not.toBeInTheDocument();
  });

  it("narrow_window_shows_the_rail_even_when_unpinned", async () => {
    window.localStorage.setItem(SIDEBAR_PINNED_KEY, "false");
    const media = wideWindow();
    const user = userEvent.setup();
    await renderShell();
    await user.click(screen.getByRole("button", { name: "Open sidebar" }));
    await screen.findByRole("dialog");
    media.set(false);
    expect(screen.getByTestId("sidebar")).toBeInTheDocument();
    expect(screen.queryByRole("separator")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /pin sidebar/i })).not.toBeInTheDocument();
    await noOverlay();
    media.set(true);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });
});

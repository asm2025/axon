import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ThemeProvider } from "@/theme/theme";
import { ThemeSwitcher } from "@/components/theme/theme-switcher";

interface MediaController {
  matches: boolean;
  listeners: ((event: MediaQueryListEvent) => void)[];
  set(prefersLight: boolean): void;
}

function installMatchMedia(initialPrefersLight: boolean): MediaController {
  const controller: MediaController = {
    matches: initialPrefersLight,
    listeners: [],
    set(prefersLight: boolean) {
      controller.matches = prefersLight;
      for (const listener of controller.listeners) {
        listener({
          matches: prefersLight,
          media: "(prefers-color-scheme: light)",
        } as MediaQueryListEvent);
      }
    },
  };
  vi.spyOn(window, "matchMedia").mockImplementation((query: string) => {
    const mql = {
      get matches() {
        return controller.matches;
      },
      media: query,
      onchange: null,
      addListener: (listener: (event: MediaQueryListEvent) => void) => {
        controller.listeners.push(listener);
      },
      removeListener: (listener: (event: MediaQueryListEvent) => void) => {
        controller.listeners = controller.listeners.filter((item) => item !== listener);
      },
      addEventListener: (_type: string, listener: (event: MediaQueryListEvent) => void) => {
        controller.listeners.push(listener);
      },
      removeEventListener: (_type: string, listener: (event: MediaQueryListEvent) => void) => {
        controller.listeners = controller.listeners.filter((item) => item !== listener);
      },
      dispatchEvent: () => false,
    };
    return mql as unknown as MediaQueryList;
  });
  return controller;
}

function blockStorage(): void {
  for (const method of ["getItem", "setItem"] as const) {
    vi.spyOn(Storage.prototype, method).mockImplementation(() => {
      throw new DOMException("denied", "SecurityError");
    });
  }
  for (const access of ["get", "set"] as const) {
    vi.spyOn(document, "cookie", access as "get").mockImplementation(() => {
      throw new DOMException("denied", "SecurityError");
    });
  }
}

describe("ThemeProvider", () => {
  beforeEach(() => {
    document.cookie = "axon.theme=; Path=/; Max-Age=0";
    document.documentElement.removeAttribute("data-theme");
  });

  afterEach(() => {
    vi.restoreAllMocks();
    document.documentElement.removeAttribute("data-theme");
  });

  it("theme_provider_persists_preference_and_tracks_live_system_changes", async () => {
    const media = installMatchMedia(false);
    const user = userEvent.setup();
    render(
      <ThemeProvider>
        <ThemeSwitcher variant="labeled" />
      </ThemeProvider>,
    );

    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(screen.getByRole("button", { name: "System" })).toHaveAttribute("aria-pressed", "true");

    await user.click(screen.getByRole("button", { name: "Light" }));
    expect(document.cookie).toBe("axon.theme=light");
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(screen.getByRole("button", { name: "Light" })).toHaveAttribute("aria-pressed", "true");

    await user.click(screen.getByRole("button", { name: "System" }));
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(screen.getByRole("button", { name: "System" })).toHaveAttribute("aria-pressed", "true");

    act(() => media.set(true));
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(screen.getByRole("button", { name: "System" })).toHaveAttribute("aria-pressed", "true");
  });

  it("theme_provider_rereads_the_preference_when_the_page_comes_back", () => {
    installMatchMedia(false);
    render(
      <ThemeProvider>
        <ThemeSwitcher />
      </ThemeProvider>,
    );
    expect(document.documentElement.dataset.theme).toBe("dark");
    // The login, on another port of the same host, can change the cookie while this page is cached.
    document.cookie = "axon.theme=light; Path=/";
    act(() => {
      window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true }));
    });
    expect(document.documentElement.dataset.theme).toBe("light");
  });

  it("theme_provider_tracks_system_changes_without_storage", () => {
    const media = installMatchMedia(false);
    blockStorage();
    render(
      <ThemeProvider>
        <ThemeSwitcher />
      </ThemeProvider>,
    );
    expect(document.documentElement.dataset.theme).toBe("dark");
    act(() => media.set(true));
    expect(document.documentElement.dataset.theme).toBe("light");
  });

  it("theme_provider_survives_unavailable_storage", async () => {
    installMatchMedia(false);
    blockStorage();
    const user = userEvent.setup();
    render(
      <ThemeProvider>
        <ThemeSwitcher variant="labeled" />
      </ThemeProvider>,
    );

    await user.click(screen.getByRole("button", { name: "Light" }));
    expect(document.documentElement.dataset.theme).toBe("light");
  });
});

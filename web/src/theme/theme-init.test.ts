import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const scriptSource = readFileSync(resolve(process.cwd(), "public/theme-init.js"), "utf8");

function runScript(): void {
  new Function(scriptSource)();
}

function stubMatchMedia(prefersLight: boolean): void {
  vi.spyOn(window, "matchMedia").mockImplementation((query: string): MediaQueryList => ({
    matches: prefersLight,
    media: query,
    onchange: null,
    addListener: () => undefined,
    removeListener: () => undefined,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
    dispatchEvent: () => false,
  }));
}

describe("theme-init.js", () => {
  beforeEach(() => {
    window.localStorage.clear();
    document.documentElement.removeAttribute("data-theme");
  });

  afterEach(() => {
    vi.restoreAllMocks();
    document.documentElement.removeAttribute("data-theme");
  });

  it("theme_init_defaults_to_system_dark_and_light", () => {
    stubMatchMedia(false);
    runScript();
    expect(document.documentElement.getAttribute("data-theme")).toBe("dark");

    document.documentElement.removeAttribute("data-theme");
    stubMatchMedia(true);
    runScript();
    expect(document.documentElement.getAttribute("data-theme")).toBe("light");
  });

  it("theme_init_applies_explicit_stored_preference_and_ignores_invalid", () => {
    const setStored = (value: string) => {
      window.localStorage.setItem("axon.theme", value);
      document.documentElement.removeAttribute("data-theme");
    };

    stubMatchMedia(false);
    setStored("light");
    runScript();
    expect(document.documentElement.getAttribute("data-theme")).toBe("light");

    setStored("dark");
    runScript();
    expect(document.documentElement.getAttribute("data-theme")).toBe("dark");

    stubMatchMedia(true);
    setStored("bogus");
    runScript();
    expect(document.documentElement.getAttribute("data-theme")).toBe("light");
  });

  it("theme_init_survives_throwing_local_storage", () => {
    stubMatchMedia(false);
    const original = Object.getOwnPropertyDescriptor(window, "localStorage");
    Object.defineProperty(window, "localStorage", {
      configurable: true,
      get() {
        throw new DOMException("denied", "SecurityError");
      },
    });
    try {
      expect(() => runScript()).not.toThrow();
      expect(document.documentElement.getAttribute("data-theme")).toBe("dark");
    } finally {
      if (original) {
        Object.defineProperty(window, "localStorage", original);
      }
    }
  });
});

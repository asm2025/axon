import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import {
  THEME_STORAGE_KEY,
  ThemeContext,
  resolveTheme,
  type ThemePreference,
} from "@/theme/use-theme";

const LIGHT_QUERY = "(prefers-color-scheme: light)";

function isThemePreference(value: string | null): value is ThemePreference {
  return value === "system" || value === "light" || value === "dark";
}

function readStoredPreference(): ThemePreference {
  try {
    const stored = window.localStorage.getItem(THEME_STORAGE_KEY);
    if (isThemePreference(stored)) {
      return stored;
    }
  } catch {
    // Storage is unavailable; fall back to the default.
  }
  return "system";
}

function writeStoredPreference(preference: ThemePreference): void {
  try {
    window.localStorage.setItem(THEME_STORAGE_KEY, preference);
  } catch {
    // Storage is unavailable; keep the preference in memory only.
  }
}

function readPrefersLight(): boolean {
  try {
    if (typeof window.matchMedia === "function") {
      return window.matchMedia(LIGHT_QUERY).matches;
    }
  } catch {
    // Media queries are unavailable; default to dark.
  }
  return false;
}

function subscribeToLightQuery(onStoreChange: () => void): () => void {
  if (typeof window.matchMedia !== "function") {
    return () => undefined;
  }
  let media: MediaQueryList;
  try {
    media = window.matchMedia(LIGHT_QUERY);
  } catch {
    return () => undefined;
  }
  if (typeof media.addEventListener === "function") {
    media.addEventListener("change", onStoreChange);
    return () => media.removeEventListener("change", onStoreChange);
  }
  media.addListener(onStoreChange);
  return () => media.removeListener(onStoreChange);
}

export function ThemeProvider({ children }: { children: ReactNode }): React.JSX.Element {
  const [preference, setPreferenceState] = useState<ThemePreference>(readStoredPreference);
  const prefersLight = useSyncExternalStore(subscribeToLightQuery, readPrefersLight, () => false);
  const resolved = resolveTheme(preference, prefersLight);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", resolved);
  }, [resolved]);

  const setPreference = useCallback((next: ThemePreference) => {
    setPreferenceState(next);
    writeStoredPreference(next);
  }, []);

  const value = useMemo(
    () => ({ preference, resolved, setPreference }),
    [preference, resolved, setPreference],
  );

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

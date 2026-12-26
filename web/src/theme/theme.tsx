import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { safeLocalGet, safeLocalSet } from "@/lib/local-storage";
import { useMediaQuery } from "@/lib/use-media-query";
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
  const stored = safeLocalGet(THEME_STORAGE_KEY);
  return isThemePreference(stored) ? stored : "system";
}

export function ThemeProvider({ children }: { children: ReactNode }): React.JSX.Element {
  const [preference, setPreferenceState] = useState<ThemePreference>(readStoredPreference);
  const prefersLight = useMediaQuery(LIGHT_QUERY);
  const resolved = resolveTheme(preference, prefersLight);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", resolved);
  }, [resolved]);

  const setPreference = useCallback((next: ThemePreference) => {
    setPreferenceState(next);
    safeLocalSet(THEME_STORAGE_KEY, next);
  }, []);

  const value = useMemo(
    () => ({ preference, resolved, setPreference }),
    [preference, resolved, setPreference],
  );

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

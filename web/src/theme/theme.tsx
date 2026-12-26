import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { useMediaQuery } from "@/lib/use-media-query";
import { readThemeCookie, writeThemeCookie } from "@/theme/theme-cookie";
import { ThemeContext, resolveTheme, type ThemePreference } from "@/theme/use-theme";

const LIGHT_QUERY = "(prefers-color-scheme: light)";

export function ThemeProvider({ children }: { children: ReactNode }): React.JSX.Element {
  const [preference, setPreferenceState] = useState<ThemePreference>(readThemeCookie);
  const prefersLight = useMediaQuery(LIGHT_QUERY);
  const resolved = resolveTheme(preference, prefersLight);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", resolved);
  }, [resolved]);

  // Back from the login can restore this page from memory, with the preference it had before.
  useEffect(() => {
    const reread = (event: PageTransitionEvent) => {
      if (event.persisted) {
        setPreferenceState(readThemeCookie());
      }
    };
    window.addEventListener("pageshow", reread);
    return () => window.removeEventListener("pageshow", reread);
  }, []);

  const setPreference = useCallback((next: ThemePreference) => {
    setPreferenceState(next);
    writeThemeCookie(next);
  }, []);

  const value = useMemo(
    () => ({ preference, resolved, setPreference }),
    [preference, resolved, setPreference],
  );

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

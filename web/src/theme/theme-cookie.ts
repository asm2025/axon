import type { ThemePreference } from "@/theme/use-theme";

/**
 * A cookie rather than `localStorage`, because every port of a host shares its cookies: the
 * development Zitadel login reads and writes the same preference. `public/theme-init.js` reads it too.
 */
const THEME_COOKIE = /(?:^|; )axon\.theme=(system|light|dark)(?:;|$)/;

/** 400 days, the longest a browser keeps a cookie. */
const MAX_AGE_SECONDS = 34_560_000;

export function readThemeCookie(): ThemePreference {
  try {
    return (THEME_COOKIE.exec(document.cookie)?.[1] as ThemePreference | undefined) ?? "system";
  } catch {
    return "system";
  }
}

/** When cookies are blocked, the preference lasts until the page reloads. */
export function writeThemeCookie(preference: ThemePreference): void {
  try {
    document.cookie = `axon.theme=${preference}; Path=/; Max-Age=${MAX_AGE_SECONDS}; SameSite=Lax`;
  } catch {
    // The caller keeps the preference in memory.
  }
}

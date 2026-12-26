// Blocked site data makes even reading the `localStorage` property throw.

export function safeLocalGet(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

/** When storage is blocked or full, the value lasts until the page reloads. */
export function safeLocalSet(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // The caller keeps the value in memory.
  }
}

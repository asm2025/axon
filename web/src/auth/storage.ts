export const API_KEY_STORAGE_KEY = "axon.api_key";
export const OIDC_SILENT_ATTEMPT_KEY = "axon.oidc.silent_attempt";
export const OIDC_SIGNED_OUT_KEY = "axon.oidc.signed_out";

function withSession<T>(action: (storage: Storage) => T, fallback: () => T): T {
  try {
    return action(window.sessionStorage);
  } catch {
    return fallback();
  }
}

export function safeSessionGet(key: string): string | null {
  return withSession(
    (storage) => storage.getItem(key),
    () => null,
  );
}

export function safeSessionSet(key: string, value: string): void {
  withSession(
    (storage) => {
      storage.setItem(key, value);
    },
    () => undefined,
  );
}

export function safeSessionRemove(key: string): void {
  withSession(
    (storage) => {
      storage.removeItem(key);
    },
    () => undefined,
  );
}

function probeSessionStorage(): Storage | null {
  try {
    const storage = window.sessionStorage;
    const probe = "__axon_storage_probe__";
    storage.setItem(probe, "1");
    storage.removeItem(probe);
    return storage;
  } catch {
    return null;
  }
}

export function createSafeSessionStorage(): Storage {
  const memory = new Map<string, string>();
  const backing = probeSessionStorage();

  if (backing === null) {
    return {
      get length() {
        return memory.size;
      },
      clear() {
        memory.clear();
      },
      getItem(key: string) {
        return memory.get(key) ?? null;
      },
      key(index: number) {
        return Array.from(memory.keys())[index] ?? null;
      },
      removeItem(key: string) {
        memory.delete(key);
      },
      setItem(key: string, value: string) {
        memory.set(key, value);
      },
    };
  }

  return {
    get length() {
      try {
        return backing.length;
      } catch {
        return memory.size;
      }
    },
    clear() {
      try {
        backing.clear();
      } catch {
        memory.clear();
      }
    },
    getItem(key: string) {
      try {
        return backing.getItem(key);
      } catch {
        return memory.get(key) ?? null;
      }
    },
    key(index: number) {
      try {
        return backing.key(index);
      } catch {
        return Array.from(memory.keys())[index] ?? null;
      }
    },
    removeItem(key: string) {
      try {
        backing.removeItem(key);
      } catch {
        memory.delete(key);
      }
    },
    setItem(key: string, value: string) {
      try {
        backing.setItem(key, value);
      } catch {
        memory.set(key, value);
      }
    },
  };
}

const REJECTED_RETURN_PATHS = new Set(["/auth/callback", "/sign-in"]);

function hasControlCharacter(value: string): boolean {
  for (let index = 0; index < value.length; index += 1) {
    const code = value.charCodeAt(index);
    if (code < 0x20 || code === 0x7f) {
      return true;
    }
  }
  return false;
}

export function sanitizeReturnTo(raw: string | null | undefined): string {
  if (typeof raw !== "string" || raw.length === 0) {
    return "/";
  }
  if (!raw.startsWith("/") || raw.startsWith("//")) {
    return "/";
  }
  if (raw.includes("\\") || hasControlCharacter(raw)) {
    return "/";
  }
  const path = raw.split(/[?#]/)[0] ?? "";
  if (REJECTED_RETURN_PATHS.has(path)) {
    return "/";
  }
  try {
    const parsed = new URL(raw, "https://axongw.local");
    if (parsed.origin !== "https://axongw.local") {
      return "/";
    }
  } catch {
    return "/";
  }
  return raw;
}

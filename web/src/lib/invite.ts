import type { AppEnv } from "@/config/runtime";

export const APP_SCHEMES: Record<AppEnv, string> = {
  development: "io.github.asm2025.axon.dev",
  qa: "io.github.asm2025.axon.qa",
  production: "io.github.asm2025.axon",
};

export function buildInviteLink(webUrl: string | null | undefined, code: string): string {
  const base =
    webUrl !== null && webUrl !== undefined && webUrl.length > 0
      ? webUrl.replace(/\/+$/, "")
      : window.location.origin;
  return `${base}/invite#${code}`;
}

export function buildAppInviteDeepLink(env: AppEnv, code: string): string {
  return `${APP_SCHEMES[env]}:/invite/${code}`;
}

export function extractInviteCode(raw: string): string {
  const trimmed = raw.trim();
  if (trimmed.length === 0 || trimmed === "#") {
    return "";
  }
  const webIndex = trimmed.indexOf("/invite#");
  if (webIndex >= 0) {
    return (trimmed.slice(webIndex + "/invite#".length).split(/[?&#/]/)[0] ?? "").trim();
  }
  const deepIndex = trimmed.indexOf(":/invite/");
  if (deepIndex >= 0) {
    return (trimmed.slice(deepIndex + ":/invite/".length).split(/[?#/]/)[0] ?? "").trim();
  }
  if (trimmed.startsWith("#")) {
    return trimmed.slice(1).trim();
  }
  if (trimmed.includes("://")) {
    return "";
  }
  return trimmed;
}

export function isInvitePath(path: string): boolean {
  const pathname = path.split(/[?#]/)[0] ?? "";
  return pathname === "/invite";
}

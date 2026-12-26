import { useCallback, useState } from "react";
import { safeLocalGet, safeLocalSet } from "@/lib/local-storage";

export const SIDEBAR_PINNED_KEY = "axon.sidebar.pinned";
export const SIDEBAR_WIDTH_KEY = "axon.sidebar.width";
/** Pixels. The default is the `sidebar-width` token; a test keeps the two equal. */
export const SIDEBAR_DEFAULT = 248;
export const SIDEBAR_MIN = 200;
export const SIDEBAR_MAX = 480;

export function clampSidebarWidth(value: number): number {
  return Math.round(Math.min(SIDEBAR_MAX, Math.max(SIDEBAR_MIN, value)));
}

function readWidth(): number {
  const saved = Number.parseInt(safeLocalGet(SIDEBAR_WIDTH_KEY) ?? "", 10);
  return Number.isNaN(saved) ? SIDEBAR_DEFAULT : clampSidebarWidth(saved);
}

export interface SidebarLayout {
  pinned: boolean;
  width: number;
  setPinned: (pinned: boolean) => void;
  setWidth: (width: number) => void;
}

/** Whether the sidebar is pinned and how wide it is, remembered in this browser. */
export function useSidebarLayout(): SidebarLayout {
  const [pinned, setPinnedState] = useState(() => safeLocalGet(SIDEBAR_PINNED_KEY) !== "false");
  const [width, setWidthState] = useState(readWidth);
  const setPinned = useCallback((next: boolean) => {
    setPinnedState(next);
    safeLocalSet(SIDEBAR_PINNED_KEY, String(next));
  }, []);
  const setWidth = useCallback((next: number) => {
    const clamped = clampSidebarWidth(next);
    setWidthState(clamped);
    safeLocalSet(SIDEBAR_WIDTH_KEY, String(clamped));
  }, []);
  return { pinned, width, setPinned, setWidth };
}

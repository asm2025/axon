import { useRef } from "react";
import { useTranslation } from "react-i18next";
import { SIDEBAR_DEFAULT, SIDEBAR_MAX, SIDEBAR_MIN } from "@/components/shell/sidebar-layout";

const KEY_STEP = 16;

/** The sidebar's right edge: drag it, use the arrow keys, or double-click to reset the width. */
export function SidebarResizeHandle({
  width,
  onResize,
}: {
  width: number;
  onResize: (width: number) => void;
}): React.JSX.Element {
  const { t } = useTranslation();
  /** Distance from the pointer to the sidebar's edge while dragging, so the edge never jumps. */
  const grabOffset = useRef<number | null>(null);
  const endDrag = () => {
    grabOffset.current = null;
  };
  const keyWidths: Record<string, number> = {
    ArrowLeft: width - KEY_STEP,
    ArrowRight: width + KEY_STEP,
    Home: SIDEBAR_MIN,
    End: SIDEBAR_MAX,
  };

  return (
    <div
      role="separator"
      tabIndex={0}
      aria-label={t("shell.resize_sidebar")}
      aria-orientation="vertical"
      aria-valuenow={width}
      aria-valuemin={SIDEBAR_MIN}
      aria-valuemax={SIDEBAR_MAX}
      style={{ left: width }}
      className="after:bg-accent fixed inset-y-0 z-30 w-2 -translate-x-1/2 cursor-col-resize touch-none select-none after:absolute after:inset-y-0 after:left-1/2 after:w-0.5 after:-translate-x-1/2 after:opacity-0 after:transition-opacity after:duration-120 hover:after:opacity-100 focus-visible:outline-none focus-visible:after:opacity-100 active:after:opacity-100 pointer-coarse:w-4"
      onPointerDown={(event) => {
        if (event.button !== 0) {
          return;
        }
        grabOffset.current = event.clientX - width;
        event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onPointerMove={(event) => {
        if (grabOffset.current !== null) {
          onResize(event.clientX - grabOffset.current);
        }
      }}
      onPointerUp={endDrag}
      onPointerCancel={endDrag}
      onDoubleClick={() => onResize(SIDEBAR_DEFAULT)}
      onKeyDown={(event) => {
        const next = keyWidths[event.key];
        if (next !== undefined) {
          event.preventDefault();
          onResize(next);
        }
      }}
    />
  );
}

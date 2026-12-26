import { PanelLeft } from "lucide-react";
import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { SidebarContent, type SidebarContentProps } from "@/components/shell/sidebar";
import { useSidebarLayout } from "@/components/shell/sidebar-layout";
import { SidebarResizeHandle } from "@/components/shell/sidebar-resize-handle";
import { ThemeSwitcher } from "@/components/theme/theme-switcher";
import { Button } from "@/components/ui/button";
import { Sheet, SheetContent, SheetTitle, SheetTrigger } from "@/components/ui/sheet";
import { useMediaQuery } from "@/lib/use-media-query";

/** From this width up the full sidebar replaces the rail, and can be pinned and resized. */
const WIDE_QUERY = "(min-width: 960px)";

/** Grace time before an edge-opened overlay hides, so overshooting its edge does not close it. */
const AUTO_HIDE_MS = 300;

/**
 * The sidebar beside the workspace. Pinned, it is docked and resizable. Unpinned, it is hidden and
 * opens over the page, from the menu button or by moving the pointer to the left screen edge. It can
 * be resized there too.
 */
export function SidebarFrame({
  children,
  ...content
}: Omit<SidebarContentProps, "pin" | "pinRef"> & { children: ReactNode }): React.JSX.Element {
  const { t } = useTranslation();
  const wide = useMediaQuery(WIDE_QUERY);
  const { pinned, width, setPinned, setWidth } = useSidebarLayout();
  const floating = wide && !pinned;

  /**
   * How the overlay was opened. One opened from the edge hides when the pointer leaves it; focus
   * inside it, by click or keyboard, turns it into one that stays until dismissed.
   */
  const [overlay, setOverlay] = useState<"menu" | "edge" | null>(null);
  if (overlay !== null && !floating) {
    setOverlay(null);
  }
  /**
   * The edge opens the overlay only once the pointer has been over the page since it closed: a
   * browser fires `pointerenter` again when the overlay leaves from under a cursor resting there.
   */
  const edgeArmed = useRef(true);
  const returnFocus = useRef(false);
  const hideTimer = useRef<number | undefined>(undefined);
  const cancelHide = () => window.clearTimeout(hideTimer.current);
  useEffect(() => () => window.clearTimeout(hideTimer.current), []);
  const openOverlay = (from: "menu" | "edge") => {
    cancelHide();
    returnFocus.current = from === "menu";
    setOverlay(from);
  };
  const closeOverlay = () => {
    cancelHide();
    edgeArmed.current = false;
    setOverlay(null);
  };

  const menuButton = useRef<HTMLButtonElement>(null);
  const unpinButton = useRef<HTMLButtonElement>(null);
  /** The pin button that was pressed is gone after the switch, so focus moves to its successor. */
  const focusNext = useRef(false);
  useEffect(() => {
    if (focusNext.current) {
      focusNext.current = false;
      (pinned ? unpinButton : menuButton).current?.focus();
    }
  }, [pinned]);
  const pin = wide
    ? {
        pinned,
        onToggle: () => {
          focusNext.current = true;
          returnFocus.current = false;
          setPinned(!pinned);
        },
      }
    : undefined;

  return (
    <Sheet
      open={overlay !== null}
      onOpenChange={(next) => (next ? openOverlay("menu") : closeOverlay())}
      modal={false}
    >
      <div
        style={{ "--sidebar-size": floating ? "0px" : `${width}px` } as CSSProperties}
        onPointerMove={() => {
          edgeArmed.current = true;
        }}
      >
        {floating ? null : (
          // The whole sidebar scrolls, not the navigation alone: on a phone held sideways the logo
          // and the footer would leave the navigation room for a single link.
          <aside
            data-testid="sidebar"
            className="border-line bg-ground fixed inset-y-0 left-0 z-30 hidden w-[var(--rail-width)] [scrollbar-width:thin] flex-col overflow-x-hidden overflow-y-auto border-r min-[600px]:flex min-[960px]:w-[var(--sidebar-size)]"
          >
            <SidebarContent {...content} pin={pin} pinRef={unpinButton} />
          </aside>
        )}
        {wide && pinned ? <SidebarResizeHandle width={width} onResize={setWidth} /> : null}
        <div className="min-[600px]:pl-[var(--rail-width)] min-[960px]:pl-[var(--sidebar-size)]">
          <div
            data-testid="workspace-bar"
            className="hidden items-center px-[var(--space-6)] pt-4 min-[600px]:flex"
          >
            {floating ? (
              <SheetTrigger asChild>
                <Button
                  ref={menuButton}
                  variant="secondary"
                  size="icon"
                  aria-label={t("shell.open_sidebar")}
                  title={t("shell.open_sidebar")}
                >
                  <PanelLeft size={16} strokeWidth={1.5} aria-hidden="true" />
                </Button>
              </SheetTrigger>
            ) : null}
            <ThemeSwitcher variant="compact" className="ml-auto" />
          </div>
          {children}
        </div>
      </div>
      {floating ? (
        <div
          data-testid="sidebar-edge"
          aria-hidden="true"
          className="fixed inset-y-0 left-0 z-40 w-2"
          onPointerEnter={() => {
            if (overlay === null && edgeArmed.current) {
              openOverlay("edge");
            }
          }}
        />
      ) : null}
      <SheetContent
        style={{ width }}
        className="bg-ground inset-y-0 right-auto left-0 flex max-h-none [scrollbar-width:thin] flex-col overflow-x-hidden rounded-none border-t-0 border-r p-0"
        onOpenAutoFocus={(event) => {
          if (overlay === "edge") {
            event.preventDefault();
          }
        }}
        // React treats the account menu's portal as inside, so moving into it is not a leave.
        onPointerEnter={cancelHide}
        onPointerLeave={() => {
          if (overlay === "edge") {
            cancelHide();
            hideTimer.current = window.setTimeout(() => setOverlay(null), AUTO_HIDE_MS);
          }
        }}
        onFocus={() => {
          cancelHide();
          returnFocus.current = true;
          setOverlay((current) => (current === null ? null : "menu"));
        }}
        // Choosing a page closes the overlay, from the account menu too.
        onClick={(event) => {
          if (event.target instanceof Element && event.target.closest("a") !== null) {
            closeOverlay();
          }
        }}
        onCloseAutoFocus={(event) => {
          if (!returnFocus.current) {
            event.preventDefault();
          }
        }}
      >
        <SheetTitle className="sr-only">{t("shell.sidebar")}</SheetTitle>
        <SidebarContent {...content} pin={pin} />
        <SidebarResizeHandle width={width} onResize={setWidth} />
      </SheetContent>
    </Sheet>
  );
}

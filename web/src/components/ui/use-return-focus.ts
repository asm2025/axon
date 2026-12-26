import { useRef } from "react";

export interface ReturnFocus {
  onOpenAutoFocus: (event: Event) => void;
  onCloseAutoFocus: (event: Event) => void;
}

/**
 * Returns focus to the control that opened a dialog. Radix returns it only to its own `Trigger`, which
 * a dialog opened through state does not have.
 */
export function useReturnFocus(): ReturnFocus {
  const openerRef = useRef<HTMLElement | null>(null);
  return {
    onOpenAutoFocus: (event) => {
      const active = document.activeElement;
      const content = event.currentTarget;
      const inside = content instanceof Node && content.contains(active);
      if (active instanceof HTMLElement && active !== document.body && !inside) {
        openerRef.current = active;
      }
    },
    onCloseAutoFocus: (event) => {
      const opener = openerRef.current;
      if (opener !== null && opener.isConnected) {
        event.preventDefault();
        opener.focus();
      }
    },
  };
}

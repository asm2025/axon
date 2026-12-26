import type { ReactNode } from "react";
import { AxonLockup } from "@/components/brand/axon-logo";
import { EnvChip, type AppEnv } from "@/components/status/env-chip";
import { ThemeSwitcher } from "@/components/theme/theme-switcher";

export function StatusLayout({
  env,
  logo = true,
  children,
}: {
  env?: AppEnv;
  /** False when the page shows the logo itself. */
  logo?: boolean;
  children: ReactNode;
}): React.JSX.Element {
  return (
    <div className="bg-ground flex min-h-screen flex-col">
      <header className="flex flex-wrap items-center justify-between gap-3 px-4 py-4 min-[600px]:px-[var(--space-6)]">
        {logo ? <AxonLockup className="shrink-0" /> : null}
        <div className="ml-auto flex items-center gap-2">
          {env ? <EnvChip env={env} /> : null}
          <ThemeSwitcher variant="compact" />
        </div>
      </header>
      <main className="flex flex-1 items-start justify-center px-4 py-[var(--space-6)] min-[600px]:items-center min-[600px]:px-[var(--space-6)]">
        <div className="text-ink w-full max-w-md">{children}</div>
      </main>
    </div>
  );
}

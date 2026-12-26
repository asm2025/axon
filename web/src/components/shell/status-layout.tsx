import type { ReactNode } from "react";
import { AxonLockup } from "@/components/brand/axon-logo";
import { EnvChip, type AppEnv } from "@/components/status/env-chip";
import { ThemeSwitcher } from "@/components/theme/theme-switcher";

export function StatusLayout({
  env,
  children,
}: {
  env?: AppEnv;
  children: ReactNode;
}): React.JSX.Element {
  return (
    <div className="bg-ground flex min-h-screen flex-col">
      <header className="flex items-center justify-between gap-3 px-4 py-4 min-[600px]:px-6">
        <AxonLockup className="h-8 w-auto" />
        <div className="flex items-center gap-2">
          {env ? <EnvChip env={env} /> : null}
          <ThemeSwitcher variant="compact" />
        </div>
      </header>
      <main className="flex flex-1 items-start justify-center px-4 py-8 min-[600px]:items-center min-[600px]:px-6">
        <div className="border-line bg-surface text-ink w-full max-w-md rounded-[var(--radius-md)] border p-4 min-[600px]:p-6">
          {children}
        </div>
      </main>
    </div>
  );
}

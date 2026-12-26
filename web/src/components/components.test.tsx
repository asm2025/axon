import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import "@/i18n";
import { EnvChip } from "@/components/status/env-chip";
import { StatusBadge } from "@/components/status/status-badge";
import { ProblemAlert } from "@/components/feedback/problem-alert";

describe("EnvChip", () => {
  it("env_chip_marks_production_with_warning_glyph_only", () => {
    const { rerender } = render(<EnvChip env="production" />);
    expect(screen.getByText(/production/)).toBeInTheDocument();
    expect(screen.getByText("▲")).toBeInTheDocument();

    rerender(<EnvChip env="development" />);
    expect(screen.getByText(/development/)).toBeInTheDocument();
    expect(screen.queryByText("▲")).not.toBeInTheDocument();

    rerender(<EnvChip env="qa" />);
    expect(screen.getByText(/qa/)).toBeInTheDocument();
    expect(screen.queryByText("▲")).not.toBeInTheDocument();
  });
});

describe("StatusBadge", () => {
  it("status_badge_renders_glyph_word_and_optional_meta", () => {
    const glyphs = [
      ["serving", "◆"],
      ["ok", "●"],
      ["warn", "▲"],
      ["down", "✕"],
      ["idle", "○"],
    ] as const;
    for (const [state, glyph] of glyphs) {
      const { unmount } = render(
        <StatusBadge state={state} label="State word" meta="reset 00:42" />,
      );
      expect(screen.getByText(glyph)).toBeInTheDocument();
      expect(screen.getByText("State word")).toBeInTheDocument();
      expect(screen.getByText("reset 00:42")).toBeInTheDocument();
      unmount();
    }
  });
});

describe("ProblemAlert", () => {
  it("problem_alert_translates_code_and_shows_mono_metadata", () => {
    const { container } = render(<ProblemAlert code="unauthenticated" requestId="req-42" />);
    expect(screen.getByText("Your session is not valid. Sign in again.")).toBeInTheDocument();
    const mono = container.querySelectorAll(".label-mono");
    const text = Array.from(mono)
      .map((node) => node.textContent)
      .join(" ");
    expect(text).toContain("unauthenticated");
    expect(text).toContain("req-42");
  });
});

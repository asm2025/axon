import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { toast } from "sonner";
import { beforeEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import { EnvChip, EnvMark } from "@/components/status/env-chip";
import { StatusBadge } from "@/components/status/status-badge";
import { ProblemAlert } from "@/components/feedback/problem-alert";
import { ThemeSwitcher } from "@/components/theme/theme-switcher";
import { Button } from "@/components/ui/button";
import { Field } from "@/components/ui/input";
import { Sheet, SheetContent, SheetHeader, SheetTitle, SheetTrigger } from "@/components/ui/sheet";
import { Toaster } from "@/components/ui/toaster";
import { ThemeProvider } from "@/theme/theme";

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

describe("EnvMark", () => {
  it("env_mark_shows_only_in_production", () => {
    const { container, rerender } = render(<EnvMark env="production" />);
    expect(screen.getByRole("img", { name: "production" })).toHaveTextContent("▲");
    rerender(<EnvMark env="qa" />);
    expect(container).toBeEmptyDOMElement();
  });
});

describe("Button", () => {
  it("disabled_button_drops_its_fill_so_the_label_stays_readable", () => {
    render(<Button disabled>Signing in…</Button>);
    expect(screen.getByRole("button")).toHaveClass("disabled:bg-transparent");
  });
});

describe("Field", () => {
  it("secret_toggle_is_a_full_touch_target", () => {
    render(<Field label="Key" htmlFor="key" type="password" />);
    expect(screen.getByRole("button", { name: "Show value" })).toHaveClass("ax-touch");
  });

  it("field_joins_its_help_with_a_caller_description", () => {
    render(
      <>
        <Field label="Key" htmlFor="key" help="Kept in this tab." aria-describedby="problem" />
        <p id="problem">That key is not valid.</p>
      </>,
    );
    expect(screen.getByLabelText("Key")).toHaveAccessibleDescription(
      "That key is not valid. Kept in this tab.",
    );
  });

  it("mono_input_uses_the_code_recipe", () => {
    render(<Field label="Key" htmlFor="key" mono />);
    expect(screen.getByLabelText("Key")).toHaveClass("code");
    expect(screen.getByLabelText("Key")).not.toHaveClass("body");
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

  it("status_badge_colors_the_word_and_keeps_idle_readable", () => {
    const { rerender } = render(<StatusBadge state="down" label="Circuit open" />);
    expect(screen.getByText("Circuit open")).toHaveClass("text-danger");
    rerender(<StatusBadge state="idle" label="No session" />);
    expect(screen.getByText("No session")).toHaveClass("text-ink-muted");
  });

  it("status_badge_shows_its_meta_as_a_metric", () => {
    render(<StatusBadge state="down" label="Cooldown" meta="reset 00:42" />);
    expect(screen.getByText("reset 00:42")).toHaveClass("metric", "text-ink-muted");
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

  it("problem_alert_wraps_long_request_ids", () => {
    const requestId = "r".repeat(64);
    render(<ProblemAlert id="p" code="internal" requestId={requestId} />);
    expect(screen.getByRole("alert")).toHaveAttribute("id", "p");
    expect(screen.getByText(requestId)).toHaveClass("break-all", "text-ink-muted");
  });
});

describe("Toaster", () => {
  beforeEach(() => {
    window.localStorage.clear();
    document.documentElement.removeAttribute("data-theme");
  });

  it("toaster_follows_resolved_theme_and_token_variables", async () => {
    const user = userEvent.setup();
    render(
      <ThemeProvider>
        <ThemeSwitcher variant="labeled" />
        <Toaster />
      </ThemeProvider>,
    );
    await user.click(screen.getByRole("button", { name: "Light" }));
    act(() => {
      toast("Saved");
    });
    await waitFor(() => expect(document.querySelector("[data-sonner-toaster]")).not.toBeNull());
    const toaster = document.querySelector<HTMLElement>("[data-sonner-toaster]");
    expect(toaster).toHaveAttribute("data-sonner-theme", "light");
    expect(toaster?.style.getPropertyValue("--normal-bg")).toBe("var(--surface)");
    expect(toaster?.style.getPropertyValue("--normal-text")).toBe("var(--ink)");
    expect(toaster?.style.getPropertyValue("--normal-border")).toBe("var(--line)");
  });
});

describe("Sheet", () => {
  it("sheet_content_does_not_require_a_description", async () => {
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const user = userEvent.setup();
    render(
      <Sheet>
        <SheetTrigger>Open</SheetTrigger>
        <SheetContent>
          <SheetHeader>
            <SheetTitle>More</SheetTitle>
          </SheetHeader>
        </SheetContent>
      </Sheet>,
    );
    await user.click(screen.getByRole("button", { name: "Open" }));
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
    expect(errorSpy).not.toHaveBeenCalled();
  });
});

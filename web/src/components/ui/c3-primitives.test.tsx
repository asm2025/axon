import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { ApiProblemError } from "@/api/problem";
import { ConfirmDialog } from "@/components/ui/confirm-dialog";
import { CopyButton } from "@/components/ui/copy-button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { PageHeader } from "@/components/ui/page-header";
import { Pagination } from "@/components/ui/pagination";
import { UserStatusBadge } from "@/components/status/user-status-badge";

function soleTeamOwnerProblem(): ApiProblemError {
  return new ApiProblemError({
    status: 409,
    code: "sole_team_owner",
    title: "sole_team_owner",
    requestId: "req-409",
    detail: null,
    teams: ["t-core"],
    retryAfterSeconds: null,
  });
}

describe("C3 primitives", () => {
  it("confirm_dialog_requires_exact_text_match_when_confirm_value_is_set", async () => {
    const onConfirm = vi.fn();
    const { rerender } = render(
      <ConfirmDialog
        open={true}
        onOpenChange={() => undefined}
        title="Delete team"
        description="This cannot be undone."
        confirmLabel="Delete team"
        pendingLabel="Deleting…"
        confirmValue="core-team"
        confirmInputLabel="Team name"
        onConfirm={onConfirm}
      />,
    );
    const user = userEvent.setup();
    const confirmButton = screen.getByRole("button", { name: "Delete team" });
    expect(confirmButton).toBeDisabled();
    const input = screen.getByLabelText("Team name");
    await user.type(input, "Core-team");
    expect(confirmButton).toBeDisabled();
    await user.clear(input);
    await user.type(input, "core-team");
    expect(confirmButton).toBeEnabled();
    await user.click(confirmButton);
    expect(onConfirm).toHaveBeenCalledTimes(1);

    rerender(
      <ConfirmDialog
        open={true}
        onOpenChange={() => undefined}
        title="Delete team"
        description="This cannot be undone."
        confirmLabel="Delete team"
        pendingLabel="Deleting…"
        confirmValue="core-team"
        confirmInputLabel="Team name"
        pending={true}
        onConfirm={onConfirm}
      />,
    );
    const pendingButton = screen.getByRole("button", { name: "Deleting…" });
    expect(pendingButton).toBeDisabled();
  });

  it("confirm_dialog_renders_problem_alert_and_extra_content", () => {
    render(
      <ConfirmDialog
        open={true}
        onOpenChange={() => undefined}
        title="Delete account"
        description="This cannot be undone."
        confirmLabel="Delete account"
        pendingLabel="Deleting…"
        error={soleTeamOwnerProblem()}
        errorExtra={<p>Add another owner first.</p>}
        onConfirm={() => undefined}
      />,
    );
    expect(screen.getByRole("alert")).toHaveTextContent("sole_team_owner");
    expect(screen.getByText("Add another owner first.")).toBeInTheDocument();
  });

  it("copy_button_handles_clipboard_rejection_without_crashing", async () => {
    const writeText = vi
      .fn<() => Promise<void>>()
      .mockRejectedValue(new DOMException("Denied", "NotAllowedError"));
    const original = navigator.clipboard;
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });
    try {
      render(<CopyButton value="axk_secret" />);
      fireEvent.click(screen.getByRole("button", { name: "Copy" }));
      expect(await screen.findByRole("status")).toHaveTextContent("Copy failed");
    } finally {
      Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: original,
      });
    }
  });

  it("pagination_disables_bounds_and_emits_adjacent_pages", async () => {
    const onPageChange = vi.fn();
    render(<Pagination page={1} pageSize={50} total={120} onPageChange={onPageChange} />);
    expect(screen.getByText("1–50 of 120")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Previous" })).toBeDisabled();
    await userEvent.setup().click(screen.getByRole("button", { name: "Next" }));
    expect(onPageChange).toHaveBeenCalledWith(2);
  });

  it("pagination_steps_back_when_the_page_is_past_the_end", () => {
    const onPageChange = vi.fn();
    render(<Pagination page={2} pageSize={50} total={50} onPageChange={onPageChange} />);
    expect(onPageChange).toHaveBeenCalledTimes(1);
    expect(onPageChange).toHaveBeenCalledWith(1);
    expect(screen.queryByText(/51–50/)).not.toBeInTheDocument();
  });

  it("dialog_that_is_not_dismissible_ignores_escape_and_outside_clicks", async () => {
    function Wrapper(): React.JSX.Element {
      const [open, setOpen] = useState(true);
      return (
        <Dialog open={open} onOpenChange={setOpen}>
          <DialogContent dismissible={false}>
            <DialogTitle>One-time secret</DialogTitle>
          </DialogContent>
        </Dialog>
      );
    }
    render(<Wrapper />);
    const user = userEvent.setup();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    const overlay = document.querySelector('[data-slot="dialog-overlay"]');
    expect(overlay).not.toBeNull();
    if (overlay !== null) {
      fireEvent.pointerDown(overlay);
      fireEvent.click(overlay);
      fireEvent.pointerDown(document.body);
      fireEvent.click(document.body);
    }
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });

  it("confirm_dialog_ignores_escape_and_cancel_while_pending", async () => {
    const onOpenChange = vi.fn();
    const { rerender } = render(
      <ConfirmDialog
        open={true}
        onOpenChange={onOpenChange}
        title="Delete team"
        description="This cannot be undone."
        confirmLabel="Delete team"
        pendingLabel="Deleting…"
        pending={true}
        onConfirm={() => undefined}
      />,
    );
    const user = userEvent.setup();
    await user.keyboard("{Escape}");
    expect(onOpenChange).not.toHaveBeenCalled();
    const cancel = screen.getByRole("button", { name: "Cancel" });
    expect(cancel).toBeDisabled();
    fireEvent.click(cancel);
    expect(onOpenChange).not.toHaveBeenCalled();

    rerender(
      <ConfirmDialog
        open={true}
        onOpenChange={onOpenChange}
        title="Delete team"
        description="This cannot be undone."
        confirmLabel="Delete team"
        pendingLabel="Deleting…"
        pending={false}
        onConfirm={() => undefined}
      />,
    );
    await user.keyboard("{Escape}");
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
  });

  it("page_header_and_dialog_titles_wrap_long_names", () => {
    const longTitle = "N".repeat(80);
    const longDescription = "D".repeat(80);
    const header = render(<PageHeader title={longTitle} />);
    expect(screen.getByRole("heading", { name: longTitle })).toHaveClass("wrap-anywhere");
    header.unmount();

    const dialog = render(
      <Dialog open={true}>
        <DialogContent>
          <DialogTitle>{longTitle}</DialogTitle>
          <DialogDescription>{longDescription}</DialogDescription>
        </DialogContent>
      </Dialog>,
    );
    expect(screen.getByRole("heading", { name: longTitle })).toHaveClass("wrap-anywhere");
    expect(screen.getByText(longDescription)).toHaveClass("wrap-anywhere");
    dialog.unmount();

    render(
      <ConfirmDialog
        open={true}
        onOpenChange={() => undefined}
        title={longTitle}
        description={longDescription}
        confirmLabel="Delete team"
        pendingLabel="Deleting…"
        onConfirm={() => undefined}
      />,
    );
    expect(screen.getByRole("heading", { name: longTitle })).toHaveClass("wrap-anywhere");
    expect(screen.getByText(longDescription)).toHaveClass("wrap-anywhere");
  });

  it("a_default_dialog_closes_on_escape", async () => {
    function Wrapper(): React.JSX.Element {
      const [open, setOpen] = useState(false);
      return (
        <Dialog open={open} onOpenChange={setOpen}>
          <DialogTrigger asChild>
            <button type="button">Open</button>
          </DialogTrigger>
          <DialogContent>
            <DialogTitle>Details</DialogTitle>
          </DialogContent>
        </Dialog>
      );
    }
    render(<Wrapper />);
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Open" }));
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });

  it("user_status_badge_follows_the_design_system", () => {
    const { rerender } = render(<UserStatusBadge status="active" />);
    expect(screen.getByText("active").parentElement).toHaveTextContent("●");
    rerender(<UserStatusBadge status="pending" />);
    expect(screen.getByText("pending").parentElement).toHaveTextContent("○");
    rerender(<UserStatusBadge status="disabled" />);
    expect(screen.getByText("disabled").parentElement).toHaveTextContent("○");
  });

  function OpenerHarness({ kind }: { kind: "dialog" | "confirm" }): React.JSX.Element {
    const [open, setOpen] = useState(false);
    return (
      <>
        <button type="button" onClick={() => setOpen(true)}>
          Open it
        </button>
        {kind === "dialog" ? (
          <Dialog open={open} onOpenChange={setOpen}>
            <DialogContent>
              <DialogTitle>Details</DialogTitle>
            </DialogContent>
          </Dialog>
        ) : (
          <ConfirmDialog
            open={open}
            onOpenChange={setOpen}
            title="Revoke token"
            description="This cannot be undone."
            confirmLabel="Revoke"
            pendingLabel="Revoking…"
            onConfirm={() => undefined}
          />
        )}
      </>
    );
  }

  it("confirm_dialog_moves_focus_to_cancel_when_it_opens", async () => {
    render(<OpenerHarness kind="confirm" />);
    await userEvent.setup().click(screen.getByRole("button", { name: "Open it" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Cancel" })).toHaveFocus());
  });

  it.each(["dialog", "confirm"] as const)(
    "closing_a_%s_returns_focus_to_the_control_that_opened_it",
    async (kind) => {
      render(<OpenerHarness kind={kind} />);
      const user = userEvent.setup();
      const opener = screen.getByRole("button", { name: "Open it" });
      await user.click(opener);
      await screen.findByRole(kind === "dialog" ? "dialog" : "alertdialog");
      await user.keyboard("{Escape}");
      await waitFor(() => expect(screen.getByRole("button", { name: "Open it" })).toHaveFocus());
    },
  );
});

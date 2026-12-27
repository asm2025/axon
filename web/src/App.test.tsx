import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { http, HttpResponse } from "msw";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "@/App";
import type { OidcUserLike, OidcUserManagerLike } from "@/auth/oidc";
import { API_KEY_STORAGE_KEY } from "@/auth/storage";
import { renderApp } from "@/test/render";
import {
  API_ORIGIN,
  accountDisabledProblem,
  activeAdminMe,
  auditHandler,
  activeMemberMe,
  apiKeyAuthConfig,
  apiKeyBootstrap,
  configJsonHandler,
  meHandler,
  oidcBootstrap,
  ownerlessTeamsHandler,
  pendingCountHandler,
  pendingMe,
  problem,
  problemResponse,
  tokensHandler,
  unauthenticatedProblem,
  userPage,
} from "@/test/msw/handlers";
import { server } from "@/test/msw/server";

const VALID_API_KEY = `axk_${"v".repeat(43)}`;
const BAD_API_KEY = `axk_${"b".repeat(43)}`;

function errorResponseLike(error: string, state: unknown): Error {
  return Object.assign(new Error(error), { name: "ErrorResponse", error, state });
}

function stubRelativeFetch(): void {
  const baseFetch = globalThis.fetch.bind(globalThis);
  vi.spyOn(globalThis, "fetch").mockImplementation((input, init) => {
    if (typeof input === "string" && input.startsWith("/")) {
      return baseFetch(`${window.location.origin}${input}`, init);
    }
    return baseFetch(input, init);
  });
}

function signedInUser(overrides: Partial<OidcUserLike> = {}): OidcUserLike {
  return {
    access_token: "token-1",
    refresh_token: "refresh-1",
    id_token: "id-1",
    expired: false,
    ...overrides,
  };
}

function makeManager(
  options: {
    getUser?: OidcUserManagerLike["getUser"];
    signinRedirect?: OidcUserManagerLike["signinRedirect"];
    signinRedirectCallback?: OidcUserManagerLike["signinRedirectCallback"];
    signinSilent?: OidcUserManagerLike["signinSilent"];
    revokeTokens?: OidcUserManagerLike["revokeTokens"];
    removeUser?: OidcUserManagerLike["removeUser"];
    signoutRedirect?: OidcUserManagerLike["signoutRedirect"];
  } = {},
) {
  return {
    getUser: vi.fn<OidcUserManagerLike["getUser"]>(options.getUser ?? (async () => signedInUser())),
    signinRedirect: vi.fn<OidcUserManagerLike["signinRedirect"]>(
      options.signinRedirect ?? (async () => undefined),
    ),
    signinRedirectCallback: vi.fn<OidcUserManagerLike["signinRedirectCallback"]>(
      options.signinRedirectCallback ??
        (async () => {
          throw new Error("signinRedirectCallback was not configured");
        }),
    ),
    signinSilent: vi.fn<OidcUserManagerLike["signinSilent"]>(
      options.signinSilent ?? (async () => null),
    ),
    revokeTokens: vi.fn<OidcUserManagerLike["revokeTokens"]>(
      options.revokeTokens ?? (async () => undefined),
    ),
    removeUser: vi.fn<OidcUserManagerLike["removeUser"]>(
      options.removeUser ?? (async () => undefined),
    ),
    signoutRedirect: vi.fn<OidcUserManagerLike["signoutRedirect"]>(
      options.signoutRedirect ?? (async () => undefined),
    ),
  };
}

describe("App", () => {
  beforeAll(() => {
    server.listen({ onUnhandledFrame: "error" });
  });

  beforeEach(() => {
    window.sessionStorage.clear();
    window.localStorage.clear();
    window.history.replaceState(null, "", "/");
    document.documentElement.removeAttribute("data-theme");
  });

  afterEach(() => {
    server.resetHandlers();
    window.sessionStorage.clear();
    window.localStorage.clear();
    window.history.replaceState(null, "", "/");
    vi.restoreAllMocks();
  });

  afterAll(() => {
    server.close();
  });

  it("signed_out_oidc_redirects_to_sign_in_and_starts_idp_flow", async () => {
    const manager = makeManager({
      signinRedirectCallback: async () => {
        throw errorResponseLike("login_required", {
          returnTo: "/tokens",
          silentAttempt: true,
        });
      },
    });
    renderApp({
      userManager: manager,
      initialEntries: ["/auth/callback?error=login_required&state=s1"],
    });
    await screen.findByRole("heading", { name: "Sign in to axon" });
    expect(screen.getByRole("img", { name: "axon" })).toBeInTheDocument();
    expect(screen.getByText("development")).toBeInTheDocument();
    expect(screen.getByRole("group", { name: "Theme" })).toBeInTheDocument();
    const signInButtons = screen.getAllByRole("button", { name: "Sign in" });
    expect(signInButtons).toHaveLength(1);
    // A normal first visit is not a failed sign-in.
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    const signInButton = signInButtons[0];
    if (signInButton === undefined) {
      throw new Error("Sign in button is missing.");
    }

    const user = userEvent.setup();
    await user.click(signInButton);
    await waitFor(() =>
      expect(manager.signinRedirect).toHaveBeenCalledWith({
        state: { returnTo: "/tokens" },
      }),
    );
  });

  it("signed_out_api_key_shows_wrong_key_on_401_and_signs_in_with_valid_key", async () => {
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, ({ request }) => {
        if (request.headers.get("authorization") === `Bearer ${VALID_API_KEY}`) {
          return HttpResponse.json(activeMemberMe());
        }
        return problemResponse(unauthenticatedProblem("req-bad-key"));
      }),
    );
    renderApp({ bootstrap: apiKeyBootstrap(), initialEntries: ["/"] });
    await screen.findByRole("heading", { name: "Sign in to axon" });
    const passwordInput = screen.getByLabelText("Local key");
    expect(passwordInput).toHaveAttribute("type", "password");
    expect(passwordInput.parentElement?.querySelector("svg")).not.toBeNull();

    const user = userEvent.setup();
    await user.type(passwordInput, BAD_API_KEY);
    await user.click(screen.getByRole("button", { name: "Show value" }));
    expect(passwordInput).toHaveAttribute("type", "text");
    expect(passwordInput).toHaveValue(BAD_API_KEY);
    await user.click(screen.getByRole("button", { name: "Hide value" }));
    expect(passwordInput).toHaveAttribute("type", "password");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(
      await screen.findByText("That key is not valid. Check the key and try again."),
    ).toBeInTheDocument();
    const monoText = Array.from(document.querySelectorAll(".label-mono"))
      .map((node) => node.textContent)
      .join(" ");
    expect(monoText).toContain("unauthenticated");
    expect(monoText).toContain("req-bad-key");

    await user.clear(passwordInput);
    await user.type(passwordInput, VALID_API_KEY);
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    await screen.findByRole("heading", { name: "Home" });
    expect(window.sessionStorage.getItem(API_KEY_STORAGE_KEY)).toBe(VALID_API_KEY);
    expect(window.localStorage.length).toBe(0);
  });

  it("rejected_key_describes_the_field_and_is_not_echoed", async () => {
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () =>
        problemResponse(unauthenticatedProblem("req-bad-key")),
      ),
    );
    renderApp({ bootstrap: apiKeyBootstrap(), initialEntries: ["/"] });
    const user = userEvent.setup();
    await user.type(await screen.findByLabelText("Local key"), BAD_API_KEY);
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    await screen.findByRole("alert");
    expect(screen.getByLabelText("Local key")).toHaveAccessibleDescription(/That key is not valid/);
    expect(document.body).not.toHaveTextContent(BAD_API_KEY);
  });

  it("profile_error_has_a_heading_and_retry", async () => {
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () =>
        problemResponse(problem("service_unavailable", 503, "req-503")),
      ),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/"] });
    expect(
      await screen.findByRole("heading", { name: "Your account could not be loaded" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
  });

  it("session_check_is_announced", async () => {
    server.use(http.get(`${API_ORIGIN}/api/v1/me`, () => new Promise<never>(() => undefined)));
    renderApp({ userManager: makeManager(), initialEntries: ["/"] });
    expect(await screen.findByRole("status")).toHaveTextContent("Checking your session…");
  });

  it("pending_user_sees_joined_teams_refreshes_and_enters_shell_when_approved", async () => {
    let currentMe = pendingMe();
    let meCalls = 0;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () => {
        meCalls += 1;
        return HttpResponse.json(currentMe);
      }),
    );
    const manager = makeManager();
    renderApp({ userManager: manager, initialEntries: ["/"] });
    await screen.findByRole("heading", { name: "Waiting for approval" });
    expect(screen.getByText("core")).toBeInTheDocument();
    expect(screen.getByText("infra")).toBeInTheDocument();
    expect(meCalls).toBe(1);

    currentMe = activeMemberMe();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Check status" }));
    await screen.findByRole("heading", { name: "Home" });
    expect(meCalls).toBe(2);

    const sidebar = screen.getByTestId("sidebar");
    expect(within(sidebar).getByText("Mia Member")).toBeInTheDocument();
    await user.click(within(sidebar).getByRole("button", { name: "Mia Member, account menu" }));
    await user.click(await screen.findByRole("menuitem", { name: "Sign out" }));
    await waitFor(() => expect(manager.removeUser).toHaveBeenCalledTimes(1));
    expect(manager.signoutRedirect).toHaveBeenCalledTimes(1);
  });

  it("disabled_user_from_403_sees_disabled_screen_and_cannot_enter_shell", async () => {
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () =>
        problemResponse(accountDisabledProblem("req-disabled")),
      ),
    );
    const manager = makeManager();
    const { router } = renderApp({ userManager: manager, initialEntries: ["/"] });
    await screen.findByRole("heading", { name: "Account disabled" });
    expect(
      screen.getByText("Your account has been disabled. Ask an administrator to re-enable it."),
    ).toBeInTheDocument();
    const monoText = Array.from(document.querySelectorAll(".label-mono"))
      .map((node) => node.textContent)
      .join(" ");
    expect(monoText).toContain("account_disabled");
    expect(monoText).toContain("req-disabled");
    expect(screen.getByRole("button", { name: "Sign out" })).toBeInTheDocument();

    await act(async () => {
      await router.navigate("/");
    });
    await waitFor(() => expect(router.state.location.pathname).toBe("/disabled"));
    expect(screen.getByRole("heading", { name: "Account disabled" })).toBeInTheDocument();
  });

  it("active_member_sees_shell_without_admin_nav_and_admin_routes_are_guarded", async () => {
    server.use(meHandler(activeMemberMe()));
    const manager = makeManager();
    const { router, container } = renderApp({ userManager: manager, initialEntries: ["/"] });
    await screen.findByRole("heading", { name: "Home" });
    const sidebar = screen.getByTestId("sidebar");
    expect(within(sidebar).getByRole("link", { name: "Home" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    expect(within(sidebar).getByRole("link", { name: "Tokens" })).toBeInTheDocument();
    expect(within(sidebar).getByRole("link", { name: "Teams" })).toBeInTheDocument();
    expect(within(sidebar).getByText("member · oidc")).toBeInTheDocument();
    expect(within(sidebar).queryByRole("group", { name: "Admin" })).not.toBeInTheDocument();
    expect(within(sidebar).queryByRole("link", { name: "Users" })).not.toBeInTheDocument();
    expect(container.textContent).not.toContain("Admin");
    expect(within(sidebar).queryByRole("group", { name: "Theme" })).not.toBeInTheDocument();
    expect(
      within(screen.getByTestId("workspace-bar")).getByRole("group", { name: "Theme" }),
    ).toBeInTheDocument();
    const user = userEvent.setup();
    await user.hover(within(sidebar).getByRole("link", { name: "Home" }));
    const tooltip = await screen.findByRole("tooltip");
    expect(tooltip).toHaveClass("min-[960px]:hidden");

    await act(async () => {
      await router.navigate("/admin/users");
    });
    await waitFor(() => expect(router.state.location.pathname).toBe("/"));
    await act(async () => {
      await router.navigate("/admin/audit");
    });
    await waitFor(() => expect(router.state.location.pathname).toBe("/"));
  });

  it("active_admin_sees_admin_group_pending_count_and_production_env_chip", async () => {
    let capturedUrl = "";
    server.use(
      meHandler(activeAdminMe()),
      ownerlessTeamsHandler(0),
      auditHandler(),
      http.get(`${API_ORIGIN}/api/v1/admin/users`, ({ request }) => {
        capturedUrl = request.url;
        return HttpResponse.json(userPage(3));
      }),
    );
    const manager = makeManager();
    const { router } = renderApp({
      bootstrap: oidcBootstrap("production"),
      userManager: manager,
      initialEntries: ["/"],
    });
    await screen.findByRole("heading", { name: "Home" });
    const sidebar = screen.getByTestId("sidebar");
    expect(within(sidebar).getByRole("link", { name: "Audit" })).toBeInTheDocument();
    const usersLink = await within(sidebar).findByRole("link", { name: "Users, 3 pending" });
    expect(within(usersLink).getByText("3")).toBeInTheDocument();
    const railMark = within(sidebar).getByRole("img", { name: "production" });
    expect(railMark).toHaveTextContent("▲");
    expect(railMark).toHaveClass("min-[960px]:hidden");
    expect(within(sidebar).getByText("production")).toBeInTheDocument();
    const url = new URL(capturedUrl);
    expect(url.searchParams.get("status")).toBe("pending");
    expect(url.searchParams.get("page_size")).toBe("1");

    await act(async () => {
      await router.navigate("/admin/users");
    });
    await screen.findByRole("heading", { name: "Users" });
    await act(async () => {
      await router.navigate("/admin/audit");
    });
    await screen.findByRole("heading", { name: "Audit" });
  });

  it("mobile_more_sheet_exposes_admin_profile_theme_and_sign_out", async () => {
    server.use(
      meHandler(activeAdminMe()),
      http.get(`${API_ORIGIN}/api/v1/admin/users`, () => HttpResponse.json(userPage(2))),
    );
    const manager = makeManager();
    renderApp({ userManager: manager, initialEntries: ["/"] });
    await screen.findByRole("heading", { name: "Home" });

    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "More" }));
    const dialog = await screen.findByRole("dialog");
    const sheet = within(dialog);
    expect(await sheet.findByRole("link", { name: "Users, 2 pending" })).toBeInTheDocument();
    expect(sheet.getByRole("link", { name: "Audit" })).toBeInTheDocument();
    expect(sheet.getByRole("link", { name: "Profile" })).toBeInTheDocument();
    expect(sheet.getByRole("group", { name: "Theme" })).toBeInTheDocument();
    expect(sheet.getByRole("button", { name: "System" })).toBeInTheDocument();
    expect(sheet.getByRole("button", { name: "Light" })).toBeInTheDocument();
    expect(sheet.getByRole("button", { name: "Dark" })).toBeInTheDocument();
    expect(sheet.getByRole("button", { name: "Sign out" })).toBeInTheDocument();
    expect(sheet.getByRole("button", { name: "Close menu" }).querySelector("svg")).not.toBeNull();
  });

  it("four_digit_pending_count_stays_out_of_the_rail", async () => {
    server.use(meHandler(activeAdminMe()), pendingCountHandler(1234));
    renderApp({ userManager: makeManager(), initialEntries: ["/"] });
    const sidebar = await screen.findByTestId("sidebar");
    const link = await within(sidebar).findByRole("link", { name: "Users, 1234 pending" });
    expect(within(link).getByText("1234")).toHaveClass("hidden", "min-[960px]:inline");
    await userEvent.setup().hover(link);
    expect(await screen.findByRole("tooltip")).toHaveTextContent("Users, 1234 pending");
  });

  it("demoted_admin_loses_admin_navigation", async () => {
    server.use(meHandler(activeAdminMe()), pendingCountHandler(2), ownerlessTeamsHandler(0));
    const { router, getAuth } = renderApp({
      userManager: makeManager(),
      initialEntries: ["/admin/users"],
    });
    await screen.findByRole("heading", { name: "Users" });
    server.use(meHandler(activeMemberMe()));
    await act(() => getAuth().refreshMe());
    await screen.findByRole("heading", { name: "Home" });
    expect(router.state.location.pathname).toBe("/");
    expect(screen.queryByRole("group", { name: "Admin" })).not.toBeInTheDocument();
    expect(screen.queryByRole("link", { name: /^Users/ })).not.toBeInTheDocument();
  });

  it("account_menu_opens_profile_marks_it_and_returns_focus", async () => {
    server.use(meHandler(activeMemberMe()));
    const { router } = renderApp({ userManager: makeManager(), initialEntries: ["/"] });
    await screen.findByRole("heading", { name: "Home" });
    const card = screen.getByRole("button", { name: "Mia Member, account menu" });
    const user = userEvent.setup();
    await user.click(card);
    await user.click(await screen.findByRole("menuitem", { name: "Profile" }));
    await screen.findByRole("heading", { name: "Profile" });
    expect(
      within(screen.getByRole("main")).queryByRole("group", { name: "Theme" }),
    ).not.toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/profile");
    await user.click(card);
    expect(await screen.findByRole("menuitem", { name: "Profile" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("menu")).not.toBeInTheDocument());
    expect(card).toHaveFocus();
  });

  it("sign_in_shows_the_logo_once_as_its_title", async () => {
    renderApp({ bootstrap: apiKeyBootstrap(), initialEntries: ["/"] });
    const title = await screen.findByRole("heading", { name: "Sign in to axon" });
    expect(document.querySelectorAll("svg[role=img]")).toHaveLength(1);
    expect(title.querySelector("svg[role=img]")).not.toBeNull();
  });

  it("more_sheet_closes_on_escape_and_returns_focus", async () => {
    server.use(meHandler(activeMemberMe()));
    renderApp({ userManager: makeManager(), initialEntries: ["/"] });
    const more = await screen.findByRole("button", { name: "More" });
    const user = userEvent.setup();
    await user.click(more);
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("button", { name: "Close menu" })).toHaveClass(
      "inline-flex",
      "items-center",
      "justify-center",
    );
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(more).toHaveFocus();
  });

  it("unknown_route_keeps_the_shell", async () => {
    server.use(meHandler(activeMemberMe()));
    renderApp({ userManager: makeManager(), initialEntries: ["/nope"] });
    await screen.findByRole("heading", { name: "Page not found" });
    expect(screen.getByTestId("sidebar")).toBeInTheDocument();
  });

  it("long_display_name_can_wrap_on_home", async () => {
    const me = activeMemberMe();
    const name = "N".repeat(80);
    server.use(meHandler({ ...me, user: { ...me.user, display_name: name } }));
    renderApp({ userManager: makeManager(), initialEntries: ["/"] });
    await screen.findByRole("heading", { name: "Home" });
    expect(within(screen.getByRole("main")).getByText(name)).toHaveClass("wrap-anywhere");
  });

  it("nav_links_keep_their_classes_inside_radix_slots", async () => {
    server.use(
      meHandler(activeAdminMe()),
      auditHandler(),
      http.get(`${API_ORIGIN}/api/v1/admin/users`, () => HttpResponse.json(userPage(0))),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/admin/audit"] });
    await screen.findByRole("heading", { name: "Audit" });
    const sidebarLinks = within(screen.getByTestId("sidebar")).getAllByRole("link");
    await userEvent.setup().click(screen.getByRole("button", { name: "More" }));
    const sheetLinks = within(await screen.findByRole("dialog")).getAllByRole("link");
    expect(sheetLinks).toHaveLength(3);

    for (const link of [...sidebarLinks, ...sheetLinks]) {
      // Radix Slot joins class names as text, so a className function would end up as source code.
      expect(link.className).not.toContain("=>");
      expect(link).toHaveClass("ax-touch");
    }
    const activeLinks = [...sidebarLinks, ...sheetLinks].filter(
      (link) => link.getAttribute("aria-current") === "page",
    );
    expect(activeLinks).toHaveLength(2);
    for (const link of activeLinks) {
      expect(link).toHaveClass("text-ink-muted", "aria-[current=page]:bg-accent-soft");
      expect(link.querySelector("svg")).toHaveClass("text-accent");
    }
  });

  it("api_key_sign_in_returns_to_the_requested_page", async () => {
    server.use(meHandler(activeMemberMe()), tokensHandler([]));
    const { router } = renderApp({
      bootstrap: apiKeyBootstrap(),
      initialEntries: ["/tokens?page=2"],
    });
    const user = userEvent.setup();
    await user.type(await screen.findByLabelText("Local key"), VALID_API_KEY);
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    await screen.findByRole("heading", { name: "Tokens" });
    expect(router.state.location.pathname).toBe("/tokens");
    expect(router.state.location.search).toBe("?page=2");
    expect(await screen.findByText("No gateway tokens yet.")).toBeInTheDocument();
  });

  it("rejected_stored_key_explains_why_the_session_ended", async () => {
    window.sessionStorage.setItem(API_KEY_STORAGE_KEY, BAD_API_KEY);
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, () =>
        problemResponse(unauthenticatedProblem("req-stored-key")),
      ),
    );
    renderApp({ bootstrap: apiKeyBootstrap(), initialEntries: ["/"] });
    await screen.findByLabelText("Local key");
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Your session is not valid. Sign in again.");
    expect(alert).toHaveTextContent("unauthenticated");
    expect(alert).toHaveTextContent("req-stored-key");
  });

  it("callback_route_in_api_key_mode_leaves_for_the_app", async () => {
    window.sessionStorage.setItem(API_KEY_STORAGE_KEY, VALID_API_KEY);
    server.use(meHandler(activeMemberMe()));
    renderApp({
      bootstrap: apiKeyBootstrap(),
      initialEntries: ["/auth/callback?code=old&state=old"],
    });
    expect(await screen.findByRole("heading", { name: "Home" })).toBeInTheDocument();
  });

  it("expired_session_returns_to_the_page_the_user_was_on", async () => {
    server.use(
      meHandler(activeMemberMe()),
      tokensHandler([]),
      http.get(`${API_ORIGIN}/api/v1/teams`, () => problemResponse(unauthenticatedProblem())),
    );
    const manager = makeManager({
      signinSilent: async () => {
        throw errorResponseLike("invalid_grant", undefined);
      },
    });
    const { router, getAuth } = renderApp({ userManager: manager, initialEntries: ["/tokens"] });
    await screen.findByRole("heading", { name: "Tokens" });
    await act(async () => {
      await router.navigate("/teams#members");
    });
    await act(async () => {
      await getAuth().apiClient.GET("/api/v1/teams");
    });
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Your session is not valid. Sign in again.",
    );
    await userEvent.setup().click(screen.getByRole("button", { name: "Sign in" }));
    await waitFor(() =>
      expect(manager.signinRedirect).toHaveBeenCalledWith({
        state: { returnTo: "/teams#members" },
      }),
    );
    // The real redirect leaves the page, so the assertions above hold only without it.
    expect(manager.signoutRedirect).not.toHaveBeenCalled();
  });

  it("sign_out_in_progress_offers_no_sign_in_button", async () => {
    server.use(meHandler(activeMemberMe()));
    const manager = makeManager({ revokeTokens: () => new Promise<void>(() => undefined) });
    renderApp({ userManager: manager, initialEntries: ["/"] });
    await screen.findByRole("heading", { name: "Home" });
    const sidebar = within(screen.getByTestId("sidebar"));
    const user = userEvent.setup();
    await user.click(sidebar.getByRole("button", { name: "Mia Member, account menu" }));
    await user.click(await screen.findByRole("menuitem", { name: "Sign out" }));
    expect(await screen.findByText("Signing out…")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Sign in" })).not.toBeInTheDocument();
  });

  it("pending_check_keeps_the_page_and_reports_no_change", async () => {
    let meCalls = 0;
    let release: () => void = () => undefined;
    server.use(
      http.get(`${API_ORIGIN}/api/v1/me`, async () => {
        meCalls += 1;
        if (meCalls > 1) {
          await new Promise<void>((resolve) => {
            release = resolve;
          });
        }
        return HttpResponse.json(pendingMe());
      }),
    );
    renderApp({ userManager: makeManager(), initialEntries: ["/"] });
    await userEvent.setup().click(await screen.findByRole("button", { name: "Check status" }));
    await waitFor(() => expect(meCalls).toBe(2));
    expect(screen.getByRole("heading", { name: "Waiting for approval" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Checking status…" })).toBeDisabled();
    expect(screen.queryByText("Your account is still waiting for approval.")).toBeNull();

    release();
    expect(
      await screen.findByText("Your account is still waiting for approval."),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Check status" })).toBeEnabled();
  });

  it("bootstrap_error_screen_shows_problem_and_recovers_on_retry", async () => {
    let authConfigCalls = 0;
    server.use(
      configJsonHandler(),
      http.get(`${API_ORIGIN}/api/v1/auth/config`, () => {
        authConfigCalls += 1;
        if (authConfigCalls === 1) {
          return problemResponse(problem("service_unavailable", 503, "req-boot"));
        }
        return HttpResponse.json(apiKeyAuthConfig());
      }),
    );
    stubRelativeFetch();

    render(<App />);
    const retryButton = await screen.findByRole("button", { name: "Retry" });
    expect(screen.getByText("service_unavailable")).toBeInTheDocument();
    expect(screen.getByText("req-boot")).toBeInTheDocument();

    const user = userEvent.setup();
    await user.click(retryButton);
    await waitFor(() => expect(authConfigCalls).toBe(2));
    await screen.findByLabelText("Local key");
    expect(screen.getByRole("heading", { name: "Sign in to axon" })).toBeInTheDocument();
  });

  it("bootstrap_parse_error_keeps_the_config_detail", async () => {
    server.use(
      http.get("*/config.json", () =>
        HttpResponse.json({ API_BASE_URL: "ftp://bad.example", ENV: "development" }),
      ),
    );
    stubRelativeFetch();

    render(<App />);
    await screen.findByRole("button", { name: "Retry" });
    expect(
      screen.getByText("config.json API_BASE_URL must be an http or https URL."),
    ).toBeInTheDocument();
    const monoText = Array.from(document.querySelectorAll(".label-mono"))
      .map((node) => node.textContent)
      .join(" ");
    expect(monoText).toContain("unknown");
    expect(monoText).not.toContain("network_error");
    expect(screen.queryByText(/axon could not be reached/)).not.toBeInTheDocument();
  });
});

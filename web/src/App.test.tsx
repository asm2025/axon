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
  activeMemberMe,
  apiKeyAuthConfig,
  apiKeyBootstrap,
  configJsonHandler,
  meHandler,
  oidcBootstrap,
  pendingMe,
  problem,
  problemResponse,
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
    expect(screen.getByText("sealed")).toBeInTheDocument();

    const user = userEvent.setup();
    await user.type(passwordInput, BAD_API_KEY);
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
    await user.click(within(sidebar).getByRole("button", { name: "Sign out" }));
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
    const themeGroup = within(sidebar).getByRole("group", { name: "Theme" });
    expect(themeGroup).toHaveClass("flex-col");
    expect(themeGroup).toHaveClass("min-[960px]:flex-row");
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
    const usersLink = within(sidebar).getByRole("link", { name: "Users" });
    await waitFor(() => expect(within(usersLink).getByText("3")).toBeInTheDocument());
    expect(within(sidebar).getByText("▲")).toBeInTheDocument();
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
    expect(sheet.getByRole("link", { name: "Users" })).toBeInTheDocument();
    expect(sheet.getByRole("link", { name: "Audit" })).toBeInTheDocument();
    expect(sheet.getByRole("link", { name: "Profile" })).toBeInTheDocument();
    expect(sheet.getByRole("group", { name: "Theme" })).toBeInTheDocument();
    expect(sheet.getByRole("button", { name: "System" })).toBeInTheDocument();
    expect(sheet.getByRole("button", { name: "Light" })).toBeInTheDocument();
    expect(sheet.getByRole("button", { name: "Dark" })).toBeInTheDocument();
    expect(sheet.getByRole("button", { name: "Sign out" })).toBeInTheDocument();
    expect(sheet.getByRole("button", { name: "Close menu" }).querySelector("svg")).not.toBeNull();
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

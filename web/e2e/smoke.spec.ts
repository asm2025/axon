import { expect, test, type Locator, type Page } from "@playwright/test";

const REQUIRED_ENV = [
  "AXON_E2E_ADMIN_EMAIL",
  "AXON_E2E_ADMIN_PASSWORD",
  "AXON_E2E_MEMBER_EMAIL",
  "AXON_E2E_MEMBER_PASSWORD",
] as const;

/** Fills a Zitadel field and submits it. A value typed before the form is interactive is lost. */
async function fillAndSubmit(field: Locator, value: string, submit: Locator): Promise<void> {
  await expect(async () => {
    await field.clear();
    await field.fill(value);
    await expect(submit).toBeEnabled({ timeout: 1000 });
  }).toPass({ timeout: 30000 });
  await submit.click();
}

async function signInThroughZitadel(
  page: Page,
  appUrl: string,
  email: string,
  password: string,
): Promise<void> {
  await page.goto(appUrl);
  // Without a session, Login V2 may answer axon's `prompt=none` redirect with its own login form
  // instead of `login_required`, so axon's sign-in screen does not always show.
  const signInButton = page.getByRole("button", { name: "Sign in", exact: true });
  const emailField = page.getByLabel("Email");
  await expect(signInButton.or(emailField)).toBeVisible({ timeout: 30000 });
  if (await signInButton.isVisible()) {
    await signInButton.click();
  }
  const submitButton = page.getByRole("button", { name: /^(Next|Continue|Sign in)$/i });
  await fillAndSubmit(emailField, email, submitButton);
  const passwordField = page.getByLabel("Password", { exact: true });
  await fillAndSubmit(passwordField, password, submitButton);
  try {
    await page.getByRole("heading", { name: /^(Home|Waiting for approval)$/ }).waitFor({
      timeout: 15000,
    });
  } catch (error) {
    if (await passwordField.isVisible()) {
      // The failure snapshot that Playwright saves would hold the typed password.
      await passwordField.clear();
      throw new Error(`Zitadel did not accept the password of ${email}.`, { cause: error });
    }
    throw error;
  }
}

test("smoke flow against the development stack with Zitadel", async ({ browser, baseURL }) => {
  const missing = REQUIRED_ENV.filter((name) => !process.env[name]);
  test.skip(
    missing.length > 0,
    `Set ${REQUIRED_ENV.join(", ")} to run the Zitadel smoke flow. Missing: ${missing.join(", ")}.`,
  );
  if (missing.length > 0) {
    return;
  }
  const adminEmail = process.env.AXON_E2E_ADMIN_EMAIL ?? "";
  const adminPassword = process.env.AXON_E2E_ADMIN_PASSWORD ?? "";
  const memberEmail = process.env.AXON_E2E_MEMBER_EMAIL ?? "";
  const memberPassword = process.env.AXON_E2E_MEMBER_PASSWORD ?? "";
  const appUrl = baseURL ?? "https://axongw.local:44415";

  const memberContext = await browser.newContext({ ignoreHTTPSErrors: false });
  const adminContext = await browser.newContext({ ignoreHTTPSErrors: false });
  try {
    const memberPage = await memberContext.newPage();
    const adminPage = await adminContext.newPage();
    const stamp = Date.now();
    const tokenName = `smoke-token-${stamp}`;
    const teamName = `smoke-team-${stamp}`;

    await signInThroughZitadel(memberPage, appUrl, memberEmail, memberPassword);

    if (memberPage.url().includes("/pending")) {
      await signInThroughZitadel(adminPage, appUrl, adminEmail, adminPassword);
      await adminPage.goto(`${appUrl}/admin/users`);
      await expect(adminPage.getByRole("heading", { name: "Users" })).toBeVisible();
      const pendingRow = adminPage.getByRole("row").filter({ hasText: memberEmail });
      await pendingRow.getByRole("button", { name: "Approve" }).click();
      await expect(pendingRow.getByRole("button", { name: "Approve" })).toHaveCount(0);
      await expect(memberPage.getByRole("button", { name: "Check status" })).toBeVisible();
      await memberPage.getByRole("button", { name: "Check status" }).click();
      await expect(memberPage.getByRole("heading", { name: "Home" })).toBeVisible();
    }

    await memberPage.goto(`${appUrl}/tokens`);
    await expect(memberPage.getByRole("heading", { name: "Tokens" })).toBeVisible();
    await memberPage.getByRole("button", { name: "Create token" }).click();
    let dialog = memberPage.getByRole("dialog");
    await dialog.getByLabel("Name").fill(tokenName);
    await dialog.getByRole("button", { name: "Create token" }).click();
    await expect(dialog.getByText("Shown once")).toBeVisible();
    const secret = (await dialog.locator("code").innerText()).trim();
    expect(secret).toMatch(/^axk_/);
    const maskedPrefix = `${secret.slice(0, 12)}••••`;
    await dialog.getByRole("button", { name: "Done" }).click();
    await expect(memberPage.getByRole("dialog")).toHaveCount(0);
    const tokenRow = memberPage.getByRole("row").filter({ hasText: tokenName });
    await expect(tokenRow.getByText(maskedPrefix)).toBeVisible();
    await tokenRow.getByRole("button", { name: "Revoke" }).click();
    const revokeDialog = memberPage.getByRole("alertdialog");
    await revokeDialog.getByRole("button", { name: "Revoke" }).click();
    await expect(tokenRow).toHaveCount(0);

    await memberPage.goto(`${appUrl}/teams`);
    await expect(memberPage.getByRole("heading", { name: "Teams" })).toBeVisible();
    await memberPage.getByRole("button", { name: "Create team" }).click();
    dialog = memberPage.getByRole("dialog");
    await dialog.getByLabel("Team name").fill(teamName);
    await dialog.getByRole("button", { name: "Create team" }).click();
    await expect(memberPage.getByRole("heading", { name: teamName })).toBeVisible();
    const teamId = new URL(memberPage.url()).pathname.split("/").pop() ?? "";
    expect(teamId.length).toBeGreaterThan(0);

    await memberPage.getByRole("button", { name: "Invite member" }).click();
    dialog = memberPage.getByRole("dialog");
    await dialog.getByRole("button", { name: "Create invite" }).click();
    await expect(dialog.getByText("Shown once")).toBeVisible();
    const inviteLink = (await dialog.locator("code").innerText()).trim();
    expect(inviteLink).toContain(`${appUrl.replace(/\/+$/, "")}/invite#`);
    await dialog.getByRole("button", { name: "Done" }).click();

    if (!adminPage.url().startsWith("http")) {
      await signInThroughZitadel(adminPage, appUrl, adminEmail, adminPassword);
    } else if (adminPage.url().includes("/sign-in")) {
      await signInThroughZitadel(adminPage, appUrl, adminEmail, adminPassword);
    }
    await adminPage.goto(inviteLink);
    await expect(adminPage.getByRole("button", { name: "Join team" })).toBeVisible({
      timeout: 30000,
    });
    await expect(adminPage.getByText(teamName)).toBeVisible();
    await adminPage.getByRole("button", { name: "Join team" }).click();
    await expect(adminPage).toHaveURL(new RegExp(`/teams/${teamId}$`));
    await expect(adminPage.getByRole("heading", { name: teamName })).toBeVisible();

    await adminPage.goto(`${appUrl}/admin/audit`);
    await expect(adminPage.getByRole("heading", { name: "Audit" })).toBeVisible();
    await expect(
      adminPage.getByRole("list", { name: "Audit events" }).getByRole("listitem").first(),
    ).toBeVisible();

    await expect(memberPage.getByRole("heading", { name: teamName })).toBeVisible();
    await memberPage.getByRole("button", { name: "Delete team" }).click();
    const deleteDialog = memberPage.getByRole("alertdialog");
    await deleteDialog.getByLabel("Team name").fill(teamName);
    await deleteDialog.getByRole("button", { name: "Delete team" }).click();
    await expect(memberPage.getByRole("heading", { name: "Teams" })).toBeVisible();
    await expect(memberPage.getByText(teamName)).toHaveCount(0);
  } finally {
    await memberContext.close();
    await adminContext.close();
  }
});

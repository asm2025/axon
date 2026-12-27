import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e",
  workers: 1,
  // The smoke flow signs in twice and visits every C3 screen.
  timeout: 120_000,
  // No HTML report: it saves every filled value, passwords included.
  reporter: [["list"]],
  use: {
    baseURL: process.env.AXON_E2E_BASE_URL ?? "https://axongw.local:44415",
    ignoreHTTPSErrors: false,
  },
});

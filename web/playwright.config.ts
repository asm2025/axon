import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e",
  workers: 1,
  reporter: [["html"], ["list"]],
  use: {
    baseURL: process.env.AXON_E2E_BASE_URL ?? "https://axongw.local:44415",
    ignoreHTTPSErrors: false,
  },
});

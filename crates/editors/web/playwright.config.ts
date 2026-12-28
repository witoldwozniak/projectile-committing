import { defineConfig } from "@playwright/test"

export default defineConfig({
  testMatch: /\.test\.[jt]s$/,
  // One sheet after another takes a while on a slow computer. Every single wait is shorter (`until` in test.ts).
  timeout: 60_000,
  forbidOnly: true,
  reporter: "list",
})

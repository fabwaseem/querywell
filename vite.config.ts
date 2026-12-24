// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: { alias: { "@": `${import.meta.dirname}/src` } },
  clearScreen: false,
  server: { port: 1434, strictPort: true, watch: { ignored: ["**/src-tauri/**", "**/.fixtures/**"] } },
  build: { target: "chrome120", chunkSizeWarningLimit: 900 },
  test: { include: ["src/**/*.test.ts"] },
});

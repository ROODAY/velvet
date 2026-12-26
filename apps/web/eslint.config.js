import js from "@eslint/js";
import reactHooks from "eslint-plugin-react-hooks";
import globals from "globals";
import tseslint from "typescript-eslint";

export default tseslint.config(
  { ignores: ["dist", "pkg", "pkg-strength", "test-results", "playwright-report", "src/core/generated"] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  { ...reactHooks.configs.flat.recommended, files: ["src/**/*.{ts,tsx}"] },
  { files: ["src/**/*.{ts,tsx}"], languageOptions: { globals: globals.browser } },
  { files: ["src/engine/worker.ts"], languageOptions: { globals: globals.worker } },
  { files: ["src/offline/sw.js"], languageOptions: { globals: globals.serviceworker } },
  { files: ["*.ts", "e2e/**/*.ts"], languageOptions: { globals: globals.node } },
);

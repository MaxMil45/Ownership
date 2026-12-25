/// <reference types="vitest/config" />
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// The dev server listens on localhost:5173 only. Start the API with
//   oe serve --allow-origin http://127.0.0.1:5173
export default defineConfig({
  plugins: [react()],
  // Keep Vite 6's browser targets across the Vite 7 and 8 baseline changes.
  build: { target: ["es2020", "edge88", "firefox78", "chrome87", "safari14"] },
  server: { host: "127.0.0.1", port: 5173, strictPort: true },
  // styles.css is read as text by contrast.test.ts; Vitest skips CSS otherwise.
  test: { environment: "node", css: { include: [/styles\.css/] } },
});

import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { resolve } from "node:path";

// 前端放在 ui/，四個頁面：panel.html（快速面板）、main.html（主視窗）、pin.html（釘到螢幕的圖）、capture.html（框選截圖）
export default defineConfig({
  root: "ui",
  plugins: [svelte()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    target: "safari15",
    rollupOptions: {
      input: {
        panel: resolve(__dirname, "ui/panel.html"),
        main: resolve(__dirname, "ui/main.html"),
        pin: resolve(__dirname, "ui/pin.html"),
        capture: resolve(__dirname, "ui/capture.html"),
      },
    },
  },
  test: { root: ".", include: ["ui/src/**/*.test.ts"] },
});

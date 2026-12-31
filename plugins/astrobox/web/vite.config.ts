import vue from "@vitejs/plugin-vue";
import { defineConfig } from "vite";
import { viteSingleFile } from "vite-plugin-singlefile";

export default defineConfig({
  base: "./",
  publicDir: false,
  envDir: false,
  plugins: [vue(), viteSingleFile({ removeViteModuleLoader: true })],
  build: { modulePreload: false },
});

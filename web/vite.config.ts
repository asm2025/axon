import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

const certDir = new URL("../docker/shared/nginx/certs/", import.meta.url);
const certPath = fileURLToPath(new URL("axongw.local.crt", certDir));
const keyPath = fileURLToPath(new URL("axongw.local.key", certDir));

function readCert(path: string, label: string): Buffer {
  try {
    return readFileSync(path);
  } catch {
    throw new Error(
      `Missing ${label} at ${path}. Run ./cert.sh setup to create the development certificate.`,
    );
  }
}

export default defineConfig(({ command }) => ({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
    },
  },
  server:
    command === "serve"
      ? {
          host: "axongw.local",
          port: 44415,
          strictPort: true,
          https: {
            cert: readCert(certPath, "development certificate"),
            key: readCert(keyPath, "development key"),
          },
        }
      : undefined,
}));

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@/i18n";
import "@/styles/app.css";
import { ThemeProvider } from "@/theme/theme";

const container = document.getElementById("root");
if (container !== null) {
  createRoot(container).render(
    <StrictMode>
      <ThemeProvider>
        <div className="bg-ground min-h-screen" />
      </ThemeProvider>
    </StrictMode>,
  );
}

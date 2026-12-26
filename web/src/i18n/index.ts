import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import enUS from "@/i18n/locales/en-US.json";

if (!i18n.isInitialized) {
  void i18n.use(initReactI18next).init({
    resources: {
      "en-US": {
        translation: enUS,
      },
    },
    lng: "en-US",
    fallbackLng: "en-US",
    supportedLngs: ["en-US"],
    interpolation: {
      escapeValue: false,
    },
    initAsync: false,
  });
}

export default i18n;

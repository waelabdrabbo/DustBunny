import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import { dirForLocale } from "@/lib/format";
import en from "./locales/en.json";

export interface LocaleOption {
  code: string;
  label: string;
  nativeLabel: string;
  dir: "ltr" | "rtl";
}

export const locales: LocaleOption[] = [
  { code: "en", label: "English", nativeLabel: "English", dir: "ltr" },
  { code: "ar", label: "Arabic", nativeLabel: "العربية", dir: "rtl" },
];

const resources = {
  en: { translation: en },
};

let arabicBundlePromise: Promise<void> | null = null;

function loadArabicAssets(): Promise<void> {
  if (!arabicBundlePromise) {
    arabicBundlePromise = Promise.all([
      import("./locales/ar.json"),
      import("@fontsource/ibm-plex-sans-arabic/arabic-400.css"),
      import("@fontsource/ibm-plex-sans-arabic/arabic-500.css"),
      import("@fontsource/ibm-plex-sans-arabic/arabic-600.css"),
      import("@fontsource/ibm-plex-sans-arabic/arabic-700.css"),
    ]).then(([arModule]) => {
      i18n.addResourceBundle("ar", "translation", arModule.default, true, true);
    });
  }
  return arabicBundlePromise;
}

export function normalizeLocale(input: string | null | undefined): string {
  if (!input) return "en";
  const lower = input.toLowerCase().replace("_", "-");
  const exact = locales.find((locale) => locale.code.toLowerCase() === lower);
  if (exact) return exact.code;
  const prefix = locales.find((locale) =>
    lower.startsWith(locale.code.toLowerCase()),
  );
  return prefix?.code ?? "en";
}

export function detectLocale(): string {
  if (typeof navigator === "undefined") return "en";
  return normalizeLocale(navigator.languages?.[0] ?? navigator.language);
}

const initialLocale = detectLocale();

i18n.use(initReactI18next).init({
  resources,
  lng: initialLocale === "ar" ? "en" : initialLocale,
  fallbackLng: "en",
  interpolation: { escapeValue: false },
  returnNull: false,
  react: { useSuspense: false },
});

export function applyLocaleToDocument(locale: string): void {
  document.documentElement.lang = locale;
  document.documentElement.dir = dirForLocale(locale);
}

export async function setLanguage(locale: string): Promise<void> {
  const normalized = normalizeLocale(locale);
  if (normalized === "ar") {
    await loadArabicAssets();
  }
  await i18n.changeLanguage(normalized);
  applyLocaleToDocument(normalized);
}

if (initialLocale === "ar") {
  void setLanguage("ar");
} else {
  applyLocaleToDocument(initialLocale);
}

export default i18n;

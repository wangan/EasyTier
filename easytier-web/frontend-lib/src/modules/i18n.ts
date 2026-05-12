import { createI18n } from 'vue-i18n'
import type { Locale } from 'vue-i18n'

import EnLocale from '../locales/en.yaml'
import CnLocale from '../locales/cn.yaml'
// Admin onboarding strings live in their own files so the main locale
// files stay close to upstream — this reduces the conflict surface
// every time upstream adds new top-level/nested keys.
import EnAdmin from '../locales/admin.en.yaml'
import CnAdmin from '../locales/admin.cn.yaml'

// Import i18n resources
// https://vitejs.dev/guide/features.html#glob-import
export const i18n = createI18n({
  legacy: false,
  locale: '',
  fallbackLocale: '',
  messages: {},
})

// Recursive deep merge — needed because the auxiliary locale files
// (admin / policy / ...) may add keys *inside* upstream's nested
// namespaces (e.g. `web.main.admin_pending`), not just at the top
// level. A shallow spread would clobber the entire parent.
function deepMerge(target: any, source: any): any {
  if (!source) return target
  for (const key of Object.keys(source)) {
    const srcVal = (source as any)[key]
    if (
      srcVal !== null
      && typeof srcVal === 'object'
      && !Array.isArray(srcVal)
    ) {
      target[key] = deepMerge(target[key] ?? {}, srcVal)
    }
    else {
      target[key] = srcVal
    }
  }
  return target
}

const localesMap = {
  "en": deepMerge(deepMerge({}, EnLocale), EnAdmin),
  "cn": deepMerge(deepMerge({}, CnLocale), CnAdmin),
} as Record<string, any>

export const availableLocales = Object.keys(localesMap)

const loadedLanguages: string[] = []

export function toggleLanguage() {
  const currentLang = localStorage.getItem('lang') || 'en'
  const newLang = currentLang === 'en' ? 'cn' : 'en'
  loadLanguageAsync(newLang)
}

export function getCurrentLanguage() {
  return localStorage.getItem('lang') || 'en'
}

function setI18nLanguage(lang: Locale) {
  i18n.global.locale.value = lang as any
  localStorage.setItem('lang', lang)
  return lang
}

export async function loadLanguageAsync(lang: string): Promise<Locale> {
  // If the same language
  if (i18n.global.locale.value === lang)
    return setI18nLanguage(lang)

  // If the language was already loaded
  if (loadedLanguages.includes(lang))
    return setI18nLanguage(lang)

  // If the language hasn't been loaded yet
  let messages

  try {
    messages = localesMap[lang]
  }
  catch {
    messages = localesMap.en
  }

  i18n.global.setLocaleMessage(lang, messages)
  loadedLanguages.push(lang)
  return setI18nLanguage(lang)
}

export default {
  i18n,
  localesMap,
  loadLanguageAsync,
  toggleLanguage,
  getCurrentLanguage,
}

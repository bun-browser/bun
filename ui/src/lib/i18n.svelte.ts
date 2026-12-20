// Lightweight reactive i18n for Bam (Svelte 5 runes).
//
// * Catalogues live in `src/i18n/locales/<code>.json`; keys are the English
//   UI text for interface strings and semantic ids for the built-in guide.
// * `en` is the source and per-key fallback, so a missing translation never
//   renders empty text.
// * 30 locales, three of them right-to-left (`ar`, `ur`, `fa`).

import en from '../i18n/locales/en.json'
import zhCN from '../i18n/locales/zh-CN.json'
import hi from '../i18n/locales/hi.json'
import es from '../i18n/locales/es.json'
import ar from '../i18n/locales/ar.json'
import fr from '../i18n/locales/fr.json'
import bn from '../i18n/locales/bn.json'
import ru from '../i18n/locales/ru.json'
import ptBR from '../i18n/locales/pt-BR.json'
import ur from '../i18n/locales/ur.json'
import id from '../i18n/locales/id.json'
import de from '../i18n/locales/de.json'
import ja from '../i18n/locales/ja.json'
import sw from '../i18n/locales/sw.json'
import mr from '../i18n/locales/mr.json'
import te from '../i18n/locales/te.json'
import tr from '../i18n/locales/tr.json'
import ta from '../i18n/locales/ta.json'
import ko from '../i18n/locales/ko.json'
import vi from '../i18n/locales/vi.json'
import fa from '../i18n/locales/fa.json'
import it from '../i18n/locales/it.json'
import th from '../i18n/locales/th.json'
import pl from '../i18n/locales/pl.json'
import uk from '../i18n/locales/uk.json'
import nl from '../i18n/locales/nl.json'
import ms from '../i18n/locales/ms.json'
import fil from '../i18n/locales/fil.json'
import gu from '../i18n/locales/gu.json'
import kn from '../i18n/locales/kn.json'

export type LocaleCode =
  | 'en'
  | 'zh-CN'
  | 'hi'
  | 'es'
  | 'ar'
  | 'fr'
  | 'bn'
  | 'ru'
  | 'pt-BR'
  | 'ur'
  | 'id'
  | 'de'
  | 'ja'
  | 'sw'
  | 'mr'
  | 'te'
  | 'tr'
  | 'ta'
  | 'ko'
  | 'vi'
  | 'fa'
  | 'it'
  | 'th'
  | 'pl'
  | 'uk'
  | 'nl'
  | 'ms'
  | 'fil'
  | 'gu'
  | 'kn'

export type LocaleInfo = { code: LocaleCode; name: string; dir: 'ltr' | 'rtl' }

/** The 30 most widely used languages, in the order shown in Settings. */
export const LOCALES: LocaleInfo[] = [
  { code: 'en', name: 'English', dir: 'ltr' },
  { code: 'zh-CN', name: '简体中文', dir: 'ltr' },
  { code: 'hi', name: 'हिन्दी', dir: 'ltr' },
  { code: 'es', name: 'Español', dir: 'ltr' },
  { code: 'ar', name: 'العربية', dir: 'rtl' },
  { code: 'fr', name: 'Français', dir: 'ltr' },
  { code: 'bn', name: 'বাংলা', dir: 'ltr' },
  { code: 'ru', name: 'Русский', dir: 'ltr' },
  { code: 'pt-BR', name: 'Português (Brasil)', dir: 'ltr' },
  { code: 'ur', name: 'اردو', dir: 'rtl' },
  { code: 'id', name: 'Bahasa Indonesia', dir: 'ltr' },
  { code: 'de', name: 'Deutsch', dir: 'ltr' },
  { code: 'ja', name: '日本語', dir: 'ltr' },
  { code: 'sw', name: 'Kiswahili', dir: 'ltr' },
  { code: 'mr', name: 'मराठी', dir: 'ltr' },
  { code: 'te', name: 'తెలుగు', dir: 'ltr' },
  { code: 'tr', name: 'Türkçe', dir: 'ltr' },
  { code: 'ta', name: 'தமிழ்', dir: 'ltr' },
  { code: 'ko', name: '한국어', dir: 'ltr' },
  { code: 'vi', name: 'Tiếng Việt', dir: 'ltr' },
  { code: 'fa', name: 'فارسی', dir: 'rtl' },
  { code: 'it', name: 'Italiano', dir: 'ltr' },
  { code: 'th', name: 'ไทย', dir: 'ltr' },
  { code: 'pl', name: 'Polski', dir: 'ltr' },
  { code: 'uk', name: 'Українська', dir: 'ltr' },
  { code: 'nl', name: 'Nederlands', dir: 'ltr' },
  { code: 'ms', name: 'Bahasa Melayu', dir: 'ltr' },
  { code: 'fil', name: 'Filipino', dir: 'ltr' },
  { code: 'gu', name: 'ગુજરાતી', dir: 'ltr' },
  { code: 'kn', name: 'ಕನ್ನಡ', dir: 'ltr' },
]

const CATALOGS: Record<string, Record<string, string>> = {
  en,
  'zh-CN': zhCN,
  hi,
  es,
  ar,
  fr,
  bn,
  ru,
  'pt-BR': ptBR,
  ur,
  id,
  de,
  ja,
  sw,
  mr,
  te,
  tr,
  ta,
  ko,
  vi,
  fa,
  it,
  th,
  pl,
  uk,
  nl,
  ms,
  fil,
  gu,
  kn,
}

const RTL_CODES = new Set<string>(['ar', 'ur', 'fa'])

/** Reactive current language state (read by `t()`). */
export const i18n = $state({
  /** User preference: `system` or one of the 30 locale codes. */
  preference: 'system',
  /** Resolved locale code used for lookups and `<html lang>`. */
  code: 'en' as LocaleCode,
  dir: 'ltr' as 'ltr' | 'rtl',
})

export function isLocaleCode(value: string): value is LocaleCode {
  return LOCALES.some((locale) => locale.code === value)
}

export function normalizeLanguage(input: string): string {
  const text = (input || '').trim().replace(/_/g, '-')
  if (!text || text.toLowerCase() === 'system') return 'system'
  if (isLocaleCode(text)) return text
  const lower = text.toLowerCase()
  for (const locale of LOCALES) {
    if (locale.code.toLowerCase() === lower) return locale.code
  }
  if (lower === 'zh' || lower.startsWith('zh-')) return 'zh-CN'
  if (lower === 'pt' || lower.startsWith('pt-')) return 'pt-BR'
  if (lower === 'tl' || lower.startsWith('tl-') || lower === 'filipino') return 'fil'
  if (lower === 'in' || lower === 'id-id') return 'id'
  return 'system'
}

/** Maps a BCP-47 system/browser language tag onto one of our 30 locales. */
export function matchSystemLocale(tag: string | undefined | null): LocaleCode {
  const raw = (tag || '').trim().toLowerCase().replace(/_/g, '-')
  if (!raw) return 'en'
  for (const locale of LOCALES) {
    if (locale.code.toLowerCase() === raw) return locale.code
  }
  const base = raw.split('-')[0]
  if (base === 'zh') return 'zh-CN'
  if (base === 'pt') return 'pt-BR'
  if (base === 'tl' || base === 'fil') return 'fil'
  if (base === 'in') return 'id'
  for (const locale of LOCALES) {
    if (locale.code.toLowerCase() === base) return locale.code
  }
  return 'en'
}

export function systemLocale(): LocaleCode {
  if (typeof navigator === 'undefined') return 'en'
  const langs = navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language]
  for (const tag of langs) {
    const matched = matchSystemLocale(tag)
    // Skip unmatched system languages (e.g. Swedish) and keep looking, then fall back to English.
    if (matched !== 'en' || /^en\b/i.test(tag || '')) return matched
  }
  return 'en'
}

export function resolveLocale(preference: string): LocaleCode {
  const normalized = normalizeLanguage(preference)
  if (normalized === 'system') return systemLocale()
  return normalized as LocaleCode
}

export function directionOf(code: string): 'ltr' | 'rtl' {
  return RTL_CODES.has(code) ? 'rtl' : 'ltr'
}

/** Applies a language preference to the reactive state and the document. */
export function applyLanguage(preference: string) {
  const normalized = normalizeLanguage(preference)
  const code = resolveLocale(normalized)
  const dir = directionOf(code)
  i18n.preference = normalized
  i18n.code = code
  i18n.dir = dir
  if (typeof document !== 'undefined') {
    document.documentElement.lang = code
    document.documentElement.dir = dir
  }
  return code
}

/** Reads `?lang=` from the URL (main UI and popup windows). */
export function initI18nFromUrl() {
  let preference = 'system'
  try {
    preference = new URLSearchParams(location.search).get('lang') || 'system'
  } catch {
    preference = 'system'
  }
  return applyLanguage(preference)
}

export function uiLocaleTag(): string {
  return i18n.code || 'en'
}

/** Spec-compliant plural category helper for Intl-aware formatting. */
export function pluralCategory(count: number): Intl.LDMLPluralRule {
  try {
    return new Intl.PluralRules(uiLocaleTag()).select(count)
  } catch {
    return count === 1 ? 'one' : 'other'
  }
}

/** Translates `key` with optional `{name}` placeholder substitution. */
export function t(key: string, params?: Record<string, string | number>): string {
  const code = i18n.code
  const catalog = CATALOGS[code]
  const template = catalog?.[key] ?? en[key as keyof typeof en] ?? key
  if (!params) return template
  return template.replace(/\{(\w+)\}/g, (match, name: string) =>
    params[name] !== undefined ? String(params[name]) : match,
  )
}

/** True when the current locale has a real translation for `key`. */
export function hasTranslation(key: string): boolean {
  const catalog = CATALOGS[i18n.code]
  return !!catalog && Object.prototype.hasOwnProperty.call(catalog, key) && catalog[key] !== ''
}

/** Localises a small set of user-facing backend messages (transfer + extensions). */
export function localizeBackendMessage(message: string): string {
  if (!message) return message
  const exact: Record<string, string> = {
    'extensions are disabled in ephemeral sessions': t('extensions are disabled in ephemeral sessions'),
    'The extension file is too large (limit 64 MB).': t('The extension file is too large (limit 64 MB).'),
    'Wrong password or corrupted snapshot': t('Wrong password or corrupted snapshot'),
    'Full snapshots are disabled in ephemeral mode': t('Full snapshots are disabled in ephemeral mode'),
    'No settings key is waiting to be applied': t('No settings key is waiting to be applied'),
    'Nothing was selected to apply': t('Nothing was selected to apply'),
    'Pick a snapshot first': t('Pick a snapshot first'),
    'Nothing to import': t('Nothing to import'),
    'No settings were changed': t('No settings were changed'),
    'Could not serialise settings': t('Could not serialise settings'),
    'Key saved': t('Key saved'),
    'Snapshot exported': t('Snapshot exported'),
    'Snapshot imported': t('Snapshot imported'),
    'This is a settings key; import it from the Settings key section': t(
      'This is a settings key; import it from the Settings key section',
    ),
    'Enter the snapshot password': t('Enter the snapshot password'),
    'An extension with this ID is already installed from the Web Store or a file. Remove it first.': t(
      'An extension with this ID is already installed from the Web Store or a file. Remove it first.',
    ),
    'manifest.json is too large (limit 4 MB)': t('manifest.json is too large (limit 4 MB)'),
    'not a CRX file (bad magic)': t('not a CRX file (bad magic)'),
    'CRX2 signature verification failed': t('CRX2 signature verification failed'),
    'CRX3 signature verification failed': t('CRX3 signature verification failed'),
    'CRX id does not match the requested extension': t(
      'CRX id does not match the requested extension',
    ),
    'archive too large': t('archive too large'),
    'unsafe path in archive': t('unsafe path in archive'),
    'extension too large': t('extension too large'),
    'too many files': t('too many files'),
    'archive has too many files': t('archive has too many files'),
  }
  if (exact[message]) return exact[message]
  if (message.startsWith('Key applied: ')) {
    const parts = message
      .slice('Key applied: '.length)
      .split(', ')
      .map((part) => localizeBackendPart(part))
    return t('Key applied: {parts}', { parts: parts.join(', ') })
  }
  const patterns: [RegExp, string][] = [
    [/^Cannot read the file: (.*)$/s, 'Cannot read the file: {detail}'],
    [/^Cannot import this key: (.*)$/s, 'Cannot import this key: {detail}'],
    [/^Could not save the key: (.*)$/s, 'Could not save the key: {detail}'],
    [/^Could not build the key: (.*)$/s, 'Could not build the key: {detail}'],
    [/^Cannot read this file: (.*)$/s, 'Cannot read this file: {detail}'],
    [/^Cannot open snapshot: (.*)$/s, 'Cannot open snapshot: {detail}'],
    [/^Snapshot import failed: (.*)$/s, 'Snapshot import failed: {detail}'],
    [/^Snapshot export failed: (.*)$/s, 'Snapshot export failed: {detail}'],
    [/^manifest\.json: (.*)$/s, 'manifest.json: {detail}'],
    [/^unsupported manifest_version (.*)$/s, 'unsupported manifest_version {version}'],
    [/^bad archive: (.*)$/s, 'bad archive: {detail}'],
    [
      /^Settings key saved: (\d+) tabs, (\d+) paused sites, (\d+) bookmarks$/s,
      'Settings key saved: {tabs} tabs, {paused} paused sites, {bookmarks} bookmarks',
    ],
    [
      /^Full snapshot saved: (\d+) cookies, (\d+) storage files \(encrypted\)$/s,
      'Full snapshot saved: {cookies} cookies, {files} storage files (encrypted)',
    ],
    [
      /^Full snapshot saved: (\d+) cookies, (\d+) storage files$/s,
      'Full snapshot saved: {cookies} cookies, {files} storage files',
    ],
    [
      /^Snapshot imported: (\d+) tabs, (\d+) cookies \(backup kept in (.*)\)$/s,
      'Snapshot imported: {tabs} tabs, {cookies} cookies (backup kept in {path})',
    ],
  ]
  for (const [re, key] of patterns) {
    const m = re.exec(message)
    if (!m) continue
    if (key.startsWith('Settings key saved')) {
      return t(key, { tabs: m[1], paused: m[2], bookmarks: m[3] })
    }
    if (key.startsWith('Full snapshot saved')) {
      return t(key, { cookies: m[1], files: m[2] })
    }
    if (key.startsWith('Snapshot imported')) {
      return t(key, { tabs: m[1], cookies: m[2], path: m[3] })
    }
    if (key.startsWith('unsupported manifest_version')) {
      return t(key, { version: m[1] })
    }
    return t(key, { detail: m[1] })
  }
  return message
}

function localizeBackendPart(part: string): string {
  if (part === 'settings applied') return t('settings applied')
  let m = /^(\d+) bookmark imported$/.exec(part)
  if (m) return t('{n} bookmark imported', { n: m[1] })
  m = /^(\d+) bookmarks imported$/.exec(part)
  if (m) return t('{n} bookmarks imported', { n: m[1] })
  m = /^(\d+) tabs restored$/.exec(part)
  if (m) return t('{n} tabs restored', { n: m[1] })
  m = /^(\d+) tabs added$/.exec(part)
  if (m) return t('{n} tabs added', { n: m[1] })
  return part
}

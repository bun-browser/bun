// Structure of the built-in Help & Guide (Settings → Help & Guide).
// Every string is a key in `src/i18n/locales/<code>.json`.

export type HelpBlock =
  | { kind: 'p'; key: string }
  | { kind: 'note'; key: string }
  | { kind: 'h'; key: string }
  | { kind: 'ul'; items: string[] }

export type HelpSection = {
  id: string
  titleKey: string
  blocks: HelpBlock[]
}

const SHORTCUT_KEYS = [
  'docs.shortcuts.k1',
  'docs.shortcuts.k2',
  'docs.shortcuts.k3',
  'docs.shortcuts.k4',
  'docs.shortcuts.k5',
  'docs.shortcuts.k6',
  'docs.shortcuts.k7',
  'docs.shortcuts.k8',
  'docs.shortcuts.k9',
  'docs.shortcuts.k10',
  'docs.shortcuts.k11',
  'docs.shortcuts.k12',
  'docs.shortcuts.k13',
  'docs.shortcuts.k14',
  'docs.shortcuts.k15',
]

export const HELP_SECTIONS: HelpSection[] = [
  {
    id: 'getting-started',
    titleKey: 'docs.gettingStarted.title',
    blocks: [
      { kind: 'p', key: 'docs.gettingStarted.p1' },
      { kind: 'p', key: 'docs.gettingStarted.p2' },
    ],
  },
  {
    id: 'tabs',
    titleKey: 'docs.tabs.title',
    blocks: [
      { kind: 'p', key: 'docs.tabs.p1' },
      { kind: 'p', key: 'docs.tabs.p2' },
      { kind: 'p', key: 'docs.tabs.p3' },
    ],
  },
  {
    id: 'window',
    titleKey: 'docs.window.title',
    blocks: [
      { kind: 'p', key: 'docs.window.p1' },
      { kind: 'p', key: 'docs.window.p2' },
    ],
  },
  {
    id: 'shield',
    titleKey: 'docs.shield.title',
    blocks: [
      { kind: 'p', key: 'docs.shield.p1' },
      { kind: 'p', key: 'docs.shield.p2' },
      { kind: 'note', key: 'docs.shield.p3' },
    ],
  },
  {
    id: 'privacy',
    titleKey: 'docs.privacy.title',
    blocks: [
      { kind: 'p', key: 'docs.privacy.p1' },
      { kind: 'p', key: 'docs.privacy.p2' },
      { kind: 'note', key: 'docs.privacy.p3' },
    ],
  },
  {
    id: 'library',
    titleKey: 'docs.library.title',
    blocks: [
      { kind: 'p', key: 'docs.library.p1' },
      { kind: 'p', key: 'docs.library.p2' },
    ],
  },
  {
    id: 'extensions',
    titleKey: 'docs.extensions.title',
    blocks: [
      { kind: 'p', key: 'docs.extensions.p1' },
      { kind: 'p', key: 'docs.extensions.p2' },
      { kind: 'note', key: 'docs.extensions.p3' },
    ],
  },
  {
    id: 'transfer',
    titleKey: 'docs.transfer.title',
    blocks: [
      { kind: 'p', key: 'docs.transfer.p1' },
      { kind: 'p', key: 'docs.transfer.p2' },
    ],
  },
  {
    id: 'search',
    titleKey: 'docs.search.title',
    blocks: [{ kind: 'p', key: 'docs.search.p1' }],
  },
  {
    id: 'appearance',
    titleKey: 'docs.appearance.title',
    blocks: [
      { kind: 'p', key: 'docs.appearance.p1' },
      { kind: 'p', key: 'docs.appearance.p2' },
    ],
  },
  {
    id: 'support',
    titleKey: 'docs.support.title',
    blocks: [{ kind: 'p', key: 'docs.support.p1' }],
  },
  {
    id: 'language',
    titleKey: 'docs.language.title',
    blocks: [{ kind: 'p', key: 'docs.language.p1' }],
  },
  {
    id: 'shortcuts',
    titleKey: 'docs.shortcuts.title',
    blocks: [
      { kind: 'p', key: 'docs.shortcuts.intro' },
      { kind: 'ul', items: SHORTCUT_KEYS },
    ],
  },
  {
    id: 'faq',
    titleKey: 'docs.faq.title',
    blocks: [
      { kind: 'h', key: 'docs.faq.q1' },
      { kind: 'p', key: 'docs.faq.a1' },
      { kind: 'h', key: 'docs.faq.q2' },
      { kind: 'p', key: 'docs.faq.a2' },
      { kind: 'h', key: 'docs.faq.q3' },
      { kind: 'p', key: 'docs.faq.a3' },
      { kind: 'h', key: 'docs.faq.q4' },
      { kind: 'p', key: 'docs.faq.a4' },
      { kind: 'h', key: 'docs.faq.q5' },
      { kind: 'p', key: 'docs.faq.a5' },
    ],
  },
  {
    id: 'report',
    titleKey: 'docs.report.title',
    blocks: [{ kind: 'p', key: 'docs.report.p1' }],
  },
]

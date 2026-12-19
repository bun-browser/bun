/** Theme application shared by the main UI and the popup documents.
 *
 *  Computes three accent tokens from the user's chosen accent colour:
 *  - `--accent`: fill colour (deepened on the light pastel surface);
 *  - `--accent-ink`: readable text colour on top of an accent fill;
 *  - `--accent-text`: accent colour for text/icons, contrast-corrected
 *    against the current surface so light accents on light themes (and dark
 *    accents on dark themes) still meet WCAG AA.
 */

type Rgb = [number, number, number]

const DARK_BASE: Rgb = [29, 24, 48] // #1d1830
const INK_DARK = '#10121a'
const INK_LIGHT = '#ffffff'
const LIGHT_BG: Rgb = [251, 245, 241] // #fbf5f1 (pastel light --bg)
const PASTEL_DARK_BG: Rgb = [35, 29, 46] // #231d2e (pastel dark --bg)
const DARK_BG: Rgb = [18, 19, 26] // #12131a
const MIN_TEXT_CONTRAST = 4.6

function parseHex(input: string): Rgb | null {
  const match = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(input.trim())
  if (!match) return null
  let hex = match[1]
  if (hex.length === 3) {
    hex = hex
      .split('')
      .map((char) => char + char)
      .join('')
  }
  return [
    parseInt(hex.slice(0, 2), 16),
    parseInt(hex.slice(2, 4), 16),
    parseInt(hex.slice(4, 6), 16),
  ]
}

function toHex(rgb: Rgb): string {
  return (
    '#' +
    rgb
      .map((value) => Math.max(0, Math.min(255, Math.round(value))).toString(16).padStart(2, '0'))
      .join('')
  )
}

/** Mixes `amountA` of `a` with `1 - amountA` of `b`. */
function mix(a: Rgb, b: Rgb, amountA: number): Rgb {
  return [
    a[0] * amountA + b[0] * (1 - amountA),
    a[1] * amountA + b[1] * (1 - amountA),
    a[2] * amountA + b[2] * (1 - amountA),
  ]
}

function channel(value: number): number {
  const c = value / 255
  return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4)
}

function luminance(rgb: Rgb): number {
  return 0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

function contrast(a: Rgb, b: Rgb): number {
  const la = luminance(a)
  const lb = luminance(b)
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05)
}

export function applyTheme(root: HTMLElement, accentInput: string, surface: string, pastel: string) {
  root.dataset.surface = surface
  root.dataset.pastel = pastel
  const accent = parseHex(accentInput) ?? [157, 184, 255] // #9db8ff
  const light = surface === 'pastel' && pastel === 'light'
  // On the light pastel base the fill is slightly deepened so it doesn't glare.
  const fill = light ? mix(accent, DARK_BASE, 0.72) : accent
  root.style.setProperty('--accent', toHex(fill))

  const darkInk: Rgb = [16, 18, 26]
  const lightInk: Rgb = [255, 255, 255]
  const ink = contrast(fill, darkInk) >= contrast(fill, lightInk) ? INK_DARK : INK_LIGHT
  root.style.setProperty('--accent-ink', ink)

  const bg = light
    ? LIGHT_BG
    : surface === 'pastel' && pastel === 'dark'
      ? PASTEL_DARK_BG
      : DARK_BG
  const towards = light ? DARK_BASE : lightInk
  let text = fill
  for (let i = 0; i < 24 && contrast(text, bg) < MIN_TEXT_CONTRAST; i++) {
    text = mix(text, towards, 0.85)
  }
  root.style.setProperty('--accent-text', toHex(text))
}

/** Applies the theme passed to a popup document via `?accent=&style=&pastel=`. */
export function applyThemeFromParams(root: HTMLElement) {
  const params = new URLSearchParams(location.search)
  applyTheme(
    root,
    params.get('accent') || '#9db8ff',
    params.get('style') || 'matte',
    params.get('pastel') || 'light',
  )
}

// Language of the interface: English (default) or French, remembered by the
// browser. Texts are written in place as `t('français', 'english')`; the
// language is read once at startup and changing it reloads the page, so that
// texts defined outside components (menus, lists) follow too.

export type Lang = 'fr' | 'en'

export const LANG_STORAGE_KEY = 'rustnvr.lang'

/** Resolves the active language from a stored preference (defaults to English). */
export function readLang(stored: string | null): Lang {
  return stored === 'fr' ? 'fr' : 'en'
}

function read(): Lang {
  try {
    return readLang(window.localStorage.getItem(LANG_STORAGE_KEY))
  } catch {
    return 'en'
  }
}

const current: Lang = read()

/** The language in use. */
export function lang(): Lang {
  return current
}

/** Locale for dates and numbers. */
export function locale(): string {
  return current === 'en' ? 'en-GB' : 'fr-FR'
}

/** The text in the language in use. */
export function t(fr: string, en: string): string {
  return current === 'en' ? en : fr
}

/** Localizes the built-in local destination name without altering user-defined names. */
export function destinationName(
  dest: { id: string; kind?: string; name: string },
  activeLang: Lang = current,
): string {
  const isBuiltinLocal =
    (dest.id === 'local' || dest.kind === 'local') &&
    (dest.name === 'Disque local' || dest.name === 'Local disk')
  if (isBuiltinLocal) {
    return activeLang === 'en' ? 'Local disk' : 'Disque local'
  }
  return dest.name
}

/** Saves the language and reloads the page in it. */
export function setLang(next: Lang) {
  if (next === current) return
  window.localStorage.setItem(LANG_STORAGE_KEY, next)
  window.location.reload()
}

if (typeof document !== 'undefined') document.documentElement.lang = current

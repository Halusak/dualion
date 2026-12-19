import { cs } from './cs';
import { de } from './de';
import { en, type Key } from './en';
import { es } from './es';
import { fr } from './fr';
import { it } from './it';
import { pl } from './pl';
import { pt } from './pt';
import { sk } from './sk';
import { uk } from './uk';

export type Lang = 'cs' | 'en' | 'sk' | 'pl' | 'de' | 'it' | 'es' | 'fr' | 'pt' | 'uk';

const dicts: Record<Lang, Record<string, string>> = { cs, en, sk, pl, de, it, es, fr, pt, uk };

/** Languages offered in Settings, by their own names. */
export const LANGUAGES: { id: Lang; name: string }[] = [
  { id: 'cs', name: 'Čeština' },
  { id: 'de', name: 'Deutsch' },
  { id: 'en', name: 'English' },
  { id: 'es', name: 'Español' },
  { id: 'fr', name: 'Français' },
  { id: 'it', name: 'Italiano' },
  { id: 'pl', name: 'Polski' },
  { id: 'pt', name: 'Português (Brasil)' },
  { id: 'sk', name: 'Slovenčina' },
  { id: 'uk', name: 'Українська' },
];

const TAGS: Record<Lang, string> = {
  cs: 'cs-CZ',
  en: 'en-US',
  sk: 'sk-SK',
  pl: 'pl-PL',
  de: 'de-DE',
  it: 'it-IT',
  es: 'es-ES',
  fr: 'fr-FR',
  pt: 'pt-BR',
  uk: 'uk-UA',
};

export const i18n = $state<{ lang: Lang }>({ lang: 'en' });

/** The UI language for a system locale ("de-AT" → German); English when not translated. */
export function langFromLocale(locale: string | null | undefined): Lang {
  const code = (locale ?? '').toLowerCase().split(/[-_]/)[0];
  return code in dicts ? (code as Lang) : 'en';
}

/** BCP-47 tag used for number/date formatting. */
export function localeTag(): string {
  return TAGS[i18n.lang] ?? 'en-US';
}

const pluralRules = new Map<Lang, Intl.PluralRules>();

type Params = Record<string, string | number>;

function lookup(lang: Lang, key: string): string | undefined {
  return dicts[lang][key] ?? dicts.en[key];
}

/**
 * Translates `key`, substituting `{param}` placeholders. Keys with a
 * `count` param resolve plural variants (`key_one`, `key_few`, `key_other`…).
 */
export function t(key: Key | (string & {}), params?: Params): string {
  const lang = i18n.lang;
  let s: string | undefined;
  if (params && typeof params.count === 'number') {
    let pr = pluralRules.get(lang);
    if (!pr) {
      pr = new Intl.PluralRules(lang);
      pluralRules.set(lang, pr);
    }
    const form = pr.select(params.count);
    s = dicts[lang][`${key}_${form}`] ?? dicts[lang][`${key}_other`] ?? dicts.en[`${key}_${form}`] ?? dicts.en[`${key}_other`];
  }
  s ??= lookup(lang, key) ?? key;
  if (params) {
    s = s.replace(/\{(\w+)\}/g, (m, p: string) => (p in params ? String(params[p]) : m));
  }
  return s;
}

/** "„report.pdf“" for one item, "3 položky" for more. */
export function what(names: string[]): string {
  if (names.length === 1) return t('what.one', { name: names[0] });
  return t('what.items', { count: names.length });
}

import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { cs } from './cs';
import { de } from './de';
import { en } from './en';
import { es } from './es';
import { fr } from './fr';
import { it as itDict } from './it';
import { pl } from './pl';
import { pt } from './pt';
import { sk } from './sk';
import { uk } from './uk';

const all: Record<string, Record<string, string>> = { cs, sk, pl, de, it: itDict, es, fr, pt, uk };

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((f) => {
    const p = join(dir, f);
    if (statSync(p).isDirectory()) return sources(p);
    return /\.(ts|svelte)$/.test(f) && !f.endsWith('.test.ts') ? [p] : [];
  });
}

const has = (dict: Record<string, string>, key: string) =>
  key in dict || Object.keys(dict).some((k) => k.startsWith(`${key}_`));

describe('translations', () => {
  it('every language covers every English key', () => {
    for (const [lang, dict] of Object.entries(all)) {
      const missing = Object.keys(en).filter((k) => !(k in dict));
      expect(missing, lang).toEqual([]);
    }
  });

  it('no language has keys English does not know', () => {
    const base = (k: string) => k.replace(/_(zero|one|two|few|many|other)$/, '');
    const known = new Set(Object.keys(en).map(base));
    for (const [lang, dict] of Object.entries(all)) {
      expect(Object.keys(dict).filter((k) => !known.has(base(k))), lang).toEqual([]);
    }
  });

  it('every literal key used in the UI exists in both languages', () => {
    const root = join(__dirname, '..', '..');
    const used = new Set<string>();
    for (const file of sources(root)) {
      const text = readFileSync(file, 'utf8');
      for (const m of text.matchAll(/\bt\(\s*'([a-zA-Z0-9_.]+)'/g)) used.add(m[1]);
      for (const m of text.matchAll(/label:\s*'((?:cmd|fkey)\.[a-zA-Z0-9_.]+)'/g)) used.add(m[1]);
    }
    const missing = [...used].filter((k) => !has(en, k) || !has(cs, k));
    expect(missing).toEqual([]);
  });

  it('placeholders match between languages', () => {
    // {count} may be left out of plural forms ("one file").
    const params = (s: string) => [...new Set([...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]))].filter((p) => p !== 'count').sort().join(',');
    const base = (k: string) => k.replace(/_(zero|one|two|few|many|other)$/, '');
    for (const [lang, dict] of Object.entries(all)) {
      const mismatched = Object.keys(dict).filter((k) => {
        const ref = (en as Record<string, string>)[k] ?? (en as Record<string, string>)[`${base(k)}_other`];
        return ref !== undefined && params(ref) !== params(dict[k]);
      });
      expect(mismatched, lang).toEqual([]);
    }
  });
});

// Lists the sentences that the code says and a language lacks (missing), and those a language has and the code no longer says (unused);
// also a plural with the wrong number of forms, and a placeholder that changed. Exits 1 when there is any. `--keys` prints the sentences.
// Where a sentence is said: t('…'), tn(n, '…'), lit('…') (a sentence that is said later), in src/.
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const UI = fileURLToPath(new URL('..', import.meta.url));
const SRC = join(UI, 'src');
export const LANGS = ['de', 'es', 'fr', 'pt', 'el', 'ja', 'zh'];
const LOCALES = { de: 'de', es: 'es', fr: 'fr', pt: 'pt-BR', el: 'el', ja: 'ja', zh: 'zh-Hans' };
const ORDER = ['zero', 'one', 'two', 'few', 'many', 'other'];

function files(dir) {
  return readdirSync(dir).flatMap((f) => {
    const p = join(dir, f);
    return statSync(p).isDirectory() ? files(p) : /\.(tsx?|jsx?)$/.test(p) ? [p] : [];
  });
}

/** Read a string literal ('…' or "…" or `…` without ${}) from `s` starting at i (the quote); returns [value, end] or null. */
function literal(s, i) {
  const q = s[i];
  if (q !== "'" && q !== '"' && q !== '`') return null;
  let out = '';
  for (let j = i + 1; j < s.length; j++) {
    const c = s[j];
    if (c === '\\') {
      const n = s[++j];
      out += n === 'n' ? '\n' : n === 't' ? '\t' : n;
    } else if (c === q) return [out, j + 1];
    else if (q === '`' && c === '$' && s[j + 1] === '{') return null;
    else out += c;
  }
  return null;
}

export function sentences() {
  const found = new Map(); // key -> [{file, line, plural}]
  const bad = [];
  for (const f of files(SRC)) {
    if (f.includes(`${join('src', 'i18n')}`)) continue;
    const s = readFileSync(f, 'utf8');
    // t('…'), tn(n, '…'), lit('…'); the call must not be a method (`.t(`) or part of a longer name.
    const re = /(?<![\w.$])(t|tn|lit)\(\s*/g;
    let m;
    while ((m = re.exec(s))) {
      let i = m.index + m[0].length;
      if (m[1] === 'tn') {
        // skip the first argument: up to the top-level comma
        let depth = 0;
        for (; i < s.length; i++) {
          const c = s[i];
          if ('([{'.includes(c)) depth++;
          else if (')]}'.includes(c)) depth--;
          else if (c === ',' && depth === 0) break;
        }
        i++;
        while (/\s/.test(s[i])) i++;
      }
      const lit = literal(s, i);
      const line = s.slice(0, m.index).split('\n').length;
      if (!lit) {
        // t(variable): allowed only for the one that says a program's reason (see lit() in Programs.tsx)
        if (!/^t\((p\.why|why|key)\b/.test(s.slice(m.index, m.index + 12))) bad.push(`${relative(UI, f)}:${line}: ${m[1]}( is not given a string literal`);
        continue;
      }
      const list = found.get(lit[0]) ?? [];
      list.push({ file: relative(UI, f), line, plural: m[1] === 'tn' });
      found.set(lit[0], list);
    }
  }
  return { found, bad };
}

const placeholders = (s) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort().join(',');

export function check() {
  const { found, bad } = sentences();
  const problems = [...bad];
  const keys = [...found.keys()];
  const report = {};
  for (const lang of LANGS) {
    const dict = JSON.parse(readFileSync(join(SRC, 'i18n', `${lang}.json`), 'utf8'));
    const cats = new Intl.PluralRules(LOCALES[lang]).resolvedOptions().pluralCategories;
    const need = ORDER.filter((c) => cats.includes(c)).length;
    const missing = keys.filter((k) => !(k in dict) || dict[k] === '');
    const unused = Object.keys(dict).filter((k) => !found.has(k));
    const wrong = [];
    for (const k of keys) {
      const v = dict[k];
      if (!v) continue;
      const isPlural = found.get(k).some((x) => x.plural);
      if (isPlural && v.split('|').length !== need) wrong.push(`plural with ${v.split('|').length} forms, ${need} needed: ${k}`);
      const forms = isPlural ? v.split('|') : [v];
      const keyForms = isPlural ? k.split('|') : [k];
      for (const f of forms) if (placeholders(f) !== placeholders(keyForms[0]) && placeholders(f) !== placeholders(keyForms[keyForms.length - 1])) wrong.push(`placeholders differ: ${k} → ${v}`);
      const demo = k.includes('|') && !isPlural;
      if (demo && v.split('|').length !== k.split('|').length) wrong.push(`parts differ: ${k}`);
    }
    report[lang] = { missing, unused, wrong };
    for (const k of missing) problems.push(`${lang}: missing: ${k}`);
    for (const k of unused) problems.push(`${lang}: unused: ${k}`);
    for (const w of wrong) problems.push(`${lang}: ${w}`);
  }
  return { problems, keys, report };
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const { problems, keys } = check();
  if (process.argv.includes('--keys')) {
    console.log(JSON.stringify(keys, null, 2));
  } else {
    for (const p of problems.slice(0, 80)) console.log(p);
    if (problems.length > 80) console.log(`… and ${problems.length - 80} more`);
    console.log(problems.length ? `${problems.length} problems` : `${keys.length} sentences, every language complete`);
    process.exit(problems.length ? 1 : 0);
  }
}

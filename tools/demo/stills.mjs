// The stills and the social picture: node stills.mjs <imagesDir> <brandDir>
// Each is a real grayling/web box with the text typed into it, the engine's answer for that very text waiting in it: nothing is drawn by hand.
// Writes <imagesDir>/{grey,middle,typo,greek,japanese,spanish}-{dark,light}.png (2x, the box and 24 px around it, 1200 px wide)
// and <brandDir>/social.png (1280x640, dark). STILLS_JSON=<file> writes what each one shows, with the engine's confidence.
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { settle, withPage } from './lib.mjs';

const [imagesDir = '.', brandDir = '.'] = process.argv.slice(2);

const STILLS = [
  { name: 'grey', lang: 'en', place: 'other', rows: 2, text: 'Hi Maria, thanks for sending the files. I will take a look this afternoon and let you know if I have any ques', show: 'grey' },
  { name: 'middle', lang: 'en', place: 'other', rows: 2, text: 'Hi Maria, could you send me the schedule when you can? Thanks a lot!', caret: 'Hi Maria, could you send me the ', type: 'upd', show: 'chip' },
  { name: 'typo', lang: 'en', place: 'other', rows: 1, text: 'Hi Maria, I will definately ', show: 'chip' },
  { name: 'greek', lang: 'el', place: 'other', rows: 1, text: 'Σήμερα ο καιρός είναι πολύ ωραίος, οπ', show: 'grey' },
  { name: 'japanese', lang: 'ja', place: 'other', rows: 1, text: 'おはよ', show: 'grey' },
  { name: 'spanish', lang: 'es', place: 'other', rows: 2, text: 'Hola Ana, muchas gracias por tu ayuda con el proyecto. Te envío los ar', show: 'grey' },
];
const SOCIAL_TEXT = 'Thank you so much, I really app';

const info = [];

async function type(page, text) {
  await page.keyboard.type(text, { delay: 22 });
  await settle(page, 420, 8000);
}
/** The engine's answer that made what shows: the request whose text and word are what stands before the caret and the grey word
 *  (the grey word may come from a request for a shorter text: it is shortened as the letters are typed). */
const answerOf = (log, before, grey, chipText) =>
  log
    .filter((l) => l.res && (chipText ? (l.res.fix && l.text === before.slice(-80)) || (l.res.word && l.after != null && (l.text + l.res.word).startsWith(before.slice(-80))) : l.res.word && (l.text + l.res.word).slice(-80) === (before + grey).slice(-80)))
    .at(-1)?.res;

for (const theme of ['dark', 'light']) {
  await withPage({ width: 600, height: 420, theme, mode: 'still' }, async (page) => {
    for (const s of STILLS) {
      await page.evaluate((s) => {
        const d = window.demo;
        d.mount({ id: 'box', kind: 'box', place: s.place, lang: s.lang, height: 28 + 27 * s.rows });
        d.focus('box');
        if (s.caret) d.set('box', s.text, s.caret.length);
      }, s);
      await page.evaluate(() => window.demo.clearLog());
      await type(page, s.type ?? (s.caret ? '' : s.text));
      const seen = await page.evaluate(() => window.demo.seen());
      const value = await page.evaluate(() => window.demo.value('box'));
      if (s.show === 'grey' ? !seen.grey : !seen.chip) throw new Error(`${s.name} (${theme}): nothing shows: ${JSON.stringify(seen)}`);
      await page.evaluate(() => window.demo.caret('box', true));
      const card = await page.evaluate(() => window.demo.rect('.card'));
      const chip = await page.evaluate(() => window.demo.chipRect());
      const top = Math.min(card.y, chip ? chip.y : card.y) - 24;
      const bottom = Math.max(card.y + card.height, chip ? chip.y + chip.height : 0) + 24;
      await page.screenshot({ path: join(imagesDir, `${s.name}-${theme}.png`), clip: { x: 0, y: Math.max(0, top), width: 600, height: bottom - Math.max(0, top) }, animations: 'disabled', caret: 'hide' });
      const log = await page.evaluate(() => window.demo.log());
      const before = await page.evaluate(() => { const t = document.querySelector('.card textarea'); return t.value.slice(0, t.selectionStart); });
      const answer = answerOf(log, before, seen.grey, !!seen.chip);
      info.push({ still: `${s.name}-${theme}`, text: value, grey: seen.grey, next: seen.next, chip: seen.chip, marks: seen.marks, word: answer?.word, conf: answer?.fix?.conf ?? answer?.conf, plan: answer?.plan });
      await page.evaluate(() => window.demo.unmount('box'));
      console.log(s.name, theme, JSON.stringify({ grey: seen.grey, chip: seen.chip, conf: answer?.fix?.conf ?? answer?.conf }));
    }
  });
}

// the social picture: dark, 1280x640, the icon, the name, the line, one real line of typed text with its grey word and a Tab
await withPage({ width: 1280, height: 640, scale: 1, theme: 'dark', mode: 'social' }, async (page) => {
  await page.evaluate(() => {
    document.getElementById('foot').remove();
    const col = document.createElement('div');
    col.className = 'social-col';
    col.innerHTML = '<img src="/brand/icon.svg" alt=""><h1>Grayling</h1><p>Small grey words that swim ahead of your cursor.</p>';
    document.getElementById('stage').append(col);
    window.demo.mount({ id: 'line', kind: 'box', place: 'other', lang: 'en' });
    const cap = Object.assign(document.createElement('span'), { id: 'cap', textContent: 'Tab' });
    document.getElementById('line').append(cap);
    window.demo.focus('line');
  });
  await page.evaluate(() => document.fonts.ready);
  await page.keyboard.type(SOCIAL_TEXT, { delay: 22 });
  await settle(page, 420, 8000);
  const seen = await page.evaluate(() => window.demo.seen());
  if (!seen.grey) throw new Error('social: nothing shows');
  await page.evaluate(() => window.demo.caret('line', true));
  await page.screenshot({ path: join(brandDir, 'social.png'), animations: 'disabled', caret: 'hide' });
  const answer = answerOf(await page.evaluate(() => window.demo.log()), SOCIAL_TEXT, seen.grey, false);
  info.push({ still: 'social', text: SOCIAL_TEXT, grey: seen.grey, conf: answer?.conf, plan: answer?.plan });
  console.log('social', JSON.stringify({ grey: seen.grey, conf: answer?.conf }));
});

if (process.env.STILLS_JSON) writeFileSync(process.env.STILLS_JSON, JSON.stringify(info, null, 1));

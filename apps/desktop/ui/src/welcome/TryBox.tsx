// A box to try it in: the same text-box code other apps use (grayling/web), asking the app's own engine through `try_suggest`.
import { useEffect, useRef } from 'preact/hooks';
import { useSignal } from '@preact/signals';
import { attach } from 'grayling/web';
import { Button } from '../components/ui';
import { t } from '../i18n';
import { appState, ipc } from '../ipc';

type Example = 'word' | 'inside' | 'typo';

const EXAMPLES: Record<Example, { start: () => string; caret?: (v: string) => number; hint: () => string; name: () => string }> = {
  word: {
    name: () => t('A word'),
    start: () => t('Thank you very |mu').split('|')[0],
    hint: () => t('Type “{letters}” after the text. The rest of the word shows in grey, and Tab takes it.', { letters: t('Thank you very |mu').split('|')[1] }),
  },
  inside: {
    name: () => t('Inside a text'),
    start: () => t('I would like to  you tomorrow.'),
    caret: (v) => v.indexOf('  ') + 1,
    hint: () => t('Type a few letters in the gap. A word that fits shows on a small label over the cursor, and Tab takes it.'),
  },
  typo: {
    name: () => t('A typo'),
    start: () => t('I will definately'),
    hint: () => t('Press the space bar after the word. It gets a dotted line, and the right word shows on a label: Tab puts it in.'),
  },
};

export function TryBox({ ready }: { ready: boolean }) {
  const ref = useRef<HTMLTextAreaElement>(null);
  const hint = useSignal<Example | null>(null);

  // The box is made fresh for each example, so that what the last one left (a word kept, a word hidden with Esc) is not carried over.
  const attached = useRef<{ detach(): void } | null>(null);
  const mount = () => {
    const el = ref.current;
    if (!el) return;
    attached.current?.detach();
    attached.current = attach(el, {
      spaceAfter: () => appState.value?.settings.space_after ?? true,
      send: async (req) => {
        try {
          return await ipc.trySuggest(req);
        } catch {
          return null;
        }
      },
      labels: {
        replace: (word) => t('Replace with {word}', { word }),
        keep: () => t('Keep as typed'),
        complete: (word) => t('Complete with {word}', { word }),
        tab: () => t('Tab'),
      },
    });
  };
  useEffect(() => {
    mount();
    return () => attached.current?.detach();
  }, []);

  const pick = (e: Example) => {
    const el = ref.current;
    if (!el) return;
    const spec = EXAMPLES[e];
    mount();
    const v = spec.start();
    el.value = v;
    el.focus();
    const at = spec.caret ? spec.caret(v) : v.length;
    el.setSelectionRange(at, at);
    el.dispatchEvent(new Event('input', { bubbles: true }));
    hint.value = e;
  };

  return (
    <div class="try card">
      <div class="try-head">
        <label class="try-title" for="try-box">
          {t('Try it here')}
        </label>
        <div class="try-chips" role="group" aria-label={t('Things to try')}>
          {(Object.keys(EXAMPLES) as Example[]).map((e) => (
            <Button key={e} small kind={hint.value === e ? 'primary' : 'default'} onClick={() => pick(e)}>
              {EXAMPLES[e].name()}
            </Button>
          ))}
        </div>
      </div>
      <textarea id="try-box" ref={ref} class="try-input" rows={2} spellcheck={false} autocomplete="off" aria-describedby="try-hint" placeholder={t('Type something…')} />
      <p class="try-hint" id="try-hint">
        {hint.value ? EXAMPLES[hint.value].hint() : ready ? t('Pick one of the three above, or just type.') : t('Words show here when the download is done.')}
      </p>
    </div>
  );
}

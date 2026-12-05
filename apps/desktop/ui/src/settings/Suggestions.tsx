import { useEffect, useState } from 'preact/hooks';
import { Button, confirmAction, Group, Kbd, PageTitle, Row, Segmented, Slider, Switch } from '../components/ui';
import { demoParts } from '../demo';
import { fmtPercent } from '../format';
import { t, tn } from '../i18n';
import { appState, ipc } from '../ipc';
import { acceptLabel, chordLabel, chordOfEvent, chordProblem, improveDefault, PRECISION, sureness, type Sureness } from '../logic';
import { quietly, setSetting } from '../store';
import type { Accept, HostStatus, Platform } from '../types';

const SURE_HINT: Record<Sureness, () => string> = {
  more: () => t('Shows a word more often, and is wrong more often: about 2 in 10 shown are right.'),
  balanced: () => t('A good middle: about 4 in 10 shown words are right.'),
  surer: () => t('Shows fewer words, and about 5 in 10 are right.'),
};

/** The grey words as they will look, at the size and opacity chosen. */
function Preview({ size, opacity }: { size: number; opacity: number }) {
  const d = demoParts();
  return (
    <div class="preview" role="img" aria-label={t('A preview of the grey words')}>
      <span class="preview-text">{d.typed}</span>
      <span class="preview-grey" style={{ fontSize: size + 'em', opacity }}>
        {d.rest}
        <span class="preview-next">{d.words[0]}</span>
      </span>
    </div>
  );
}

/** Why whole sentences cannot be switched on now, or undefined when they can. */
function sentencesWhy(status: HostStatus | undefined): string | undefined {
  const c = status?.correct;
  if (c?.state === 'ready') return undefined;
  if (c?.state === 'starting' || status?.state === 'setting-up' || status?.state === 'starting' || status?.state === 'waiting') {
    return t('The language model is getting ready.');
  }
  return t('Needs the larger language model, which is not running on this computer.');
}

/** The shortcut of "Improve the last sentence": shown as keys, changed by pressing the new ones. */
function ImproveShortcut({ chord, platform }: { chord: string; platform: Platform }) {
  const [listening, setListening] = useState(false);
  const [problem, setProblem] = useState<string>();
  const shown = chord || improveDefault(platform);
  useEffect(() => {
    if (!listening) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.code === 'Escape' && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
        e.preventDefault();
        setListening(false);
        setProblem(undefined);
        return;
      }
      const c = chordOfEvent(e);
      if (!c) return;
      e.preventDefault();
      const why = chordProblem(c);
      if (why) {
        setProblem(why === 'altgr' ? t('Ctrl and Alt together is AltGr on many keyboards. Add the Windows, Command or Super key.') : t('Use Ctrl or the Windows, Command or Super key, with a letter, a digit or an F key.'));
        return;
      }
      setListening(false);
      setProblem(undefined);
      void setSetting({ improve_shortcut: c === improveDefault(platform) ? '' : c });
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [listening, platform]);
  return (
    <>
      <Kbd>{listening ? t('Press the keys…') : chordLabel(shown, platform)}</Kbd>
      <Button small onClick={() => (setProblem(undefined), setListening(!listening))}>
        {listening ? t('Cancel') : t('Change')}
      </Button>
      {!listening && chord !== '' && chord !== improveDefault(platform) && (
        <Button small onClick={() => void setSetting({ improve_shortcut: '' })}>
          {t('Reset')}
        </Button>
      )}
      {problem && (
        <div class="row-hint" role="alert">
          {problem}
        </div>
      )}
    </>
  );
}

export function Suggestions() {
  const s = appState.value!;
  const st = s.settings;
  const sure = sureness(st.precision);
  const kept = s.host.status?.kept ?? 0;
  const forget = async () => {
    const yes = await confirmAction({
      title: t('Forget the words you kept?'),
      text: t('They can be marked as typed wrong again. Nothing else changes.'),
      yes: t('Forget'),
      danger: true,
    });
    if (yes) await quietly(ipc.forgetKept());
  };
  const keys: { value: Accept; label: string }[] = [
    { value: 'tab', label: acceptLabel('tab', s.platform) },
    { value: 'right', label: acceptLabel('right', s.platform) },
    { value: 'ctrl+space', label: acceptLabel('ctrl+space', s.platform) },
  ];
  return (
    <>
      <PageTitle>{t('Suggestions')}</PageTitle>
      <Group>
        <Row label={t('How sure before showing')} hint={SURE_HINT[sure]()} stack>
          <Segmented
            value={sure}
            onChange={(v) => void setSetting({ precision: PRECISION[v] })}
            options={[
              { value: 'more', label: t('More') },
              { value: 'balanced', label: t('Balanced') },
              { value: 'surer', label: t('Surer') },
            ]}
          />
        </Row>
      </Group>
      <Group title={t('What it suggests')}>
        <Row label={t('The next word')} hint={t('Shows the word after the one you are typing, dimmer.')}>
          <Switch on={st.next_word} onChange={(next_word) => void setSetting({ next_word })} />
        </Row>
        <Row label={t('Inside a text')} hint={t('A word that fits shows on a small label over the cursor, so your text does not move.')}>
          <Switch on={st.mid_text} onChange={(mid_text) => void setSetting({ mid_text })} />
        </Row>
        <Row label={t('Words typed wrong')} hint={t('They get a dotted line, and the right word shows on a label.')}>
          <Switch on={st.fix_typos} onChange={(fix_typos) => void setSetting({ fix_typos })} />
        </Row>
        <Row
          label={t('Text around the box')}
          hint={t('The text before the box (a message you answer, a question above a field) helps the suggestions, and is learned with what you write. It stays on this computer.')}
        >
          <Switch target="text-around" on={st.text_around} onChange={(text_around) => void setSetting({ text_around })} />
        </Row>
      </Group>
      <Group title={t('Whole sentences')}>
        <Row
          label={t('Fix whole sentences (preview)')}
          hint={sentencesWhy(s.host.status) && !st.fix_sentences ? sentencesWhy(s.host.status) : t('When you finish a sentence, each mistake gets a dotted line and a label shows the corrected sentence. Tab takes every change at once and Esc dismisses it. It runs on this computer.')}
        >
          <Switch
            target="fix-sentences"
            on={st.fix_sentences}
            disabled={!st.fix_sentences && sentencesWhy(s.host.status) !== undefined}
            onChange={(fix_sentences) => void setSetting({ fix_sentences })}
          />
        </Row>
        {st.fix_sentences && (
          <Row
            label={t('Improve the last sentence')}
            hint={t('Press this shortcut, or use the menu of the Grayling icon, to see the sentence you just wrote reworded. Tab puts it in and Esc dismisses it. Only when you ask.')}
          >
            <ImproveShortcut chord={st.improve_shortcut} platform={s.platform} />
          </Row>
        )}
      </Group>
      <Group>
        <Row label={t('Space after a word Tab takes')} hint={t('Adds the space a phone keyboard adds. A comma or period typed next takes it back.')}>
          <Switch on={st.space_after} onChange={(space_after) => void setSetting({ space_after })} />
        </Row>
      </Group>
      <Group note={t('Esc hides a word. The key is only taken while a word shows; every other key goes to your program untouched.')}>
        <Row label={t('The key that takes a word')} stack>
          <Segmented value={st.accept} onChange={(accept) => void setSetting({ accept })} options={keys} />
        </Row>
      </Group>
      <Group title={t('Screen reader')}>
        <Row label={t('Suggest while a screen reader is on')} hint={t('Each word is spoken once, after what the screen reader is saying. Off: Grayling stays quiet and every key is yours.')}>
          <Switch target="screen-reader" on={st.with_screen_reader} onChange={(with_screen_reader) => void setSetting({ with_screen_reader })} />
        </Row>
      </Group>
      <Group title={t('The grey words')}>
        <div class="preview-wrap">
          <Preview size={st.size} opacity={st.opacity} />
        </div>
        <Row label={t('Size')}>
          <Slider value={st.size} min={0.7} max={1.6} step={0.05} onChange={(size) => void setSetting({ size })} format={fmtPercent} />
        </Row>
        <Row label={t('Opacity')}>
          <Slider value={st.opacity} min={0.25} max={1} step={0.05} onChange={(opacity) => void setSetting({ opacity })} format={fmtPercent} />
        </Row>
      </Group>
      <Group title={t('Words I kept')}>
        <Row label={tn(kept, '{n} word kept as typed|{n} words kept as typed')} hint={t('Words you kept with Esc when they were marked as typed wrong. They are not marked again.')}>
          <Button small kind="danger" disabled={kept === 0} onClick={() => void forget()}>
            {t('Forget')}
          </Button>
        </Row>
      </Group>
    </>
  );
}


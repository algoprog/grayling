// A line that types itself: letters, then the grey rest of the word and the next word, then Tab, which takes it. No canvas, just text and
// a few timers; with reduced motion it stands still on its last picture.
import { useEffect, useState } from 'preact/hooks';
import { useReducedMotion } from '../components/motion';
import { Kbd } from '../components/ui';
import { demoParts } from '../demo';
import { t } from '../i18n';

type Phase = 'typing' | 'grey' | 'press' | 'taken' | 'erase';

export function TypingLine() {
  const reduced = useReducedMotion();
  const { typed, rest, next } = demoParts();
  const chars = [...typed];
  const [n, setN] = useState(chars.length);
  const [phase, setPhase] = useState<Phase>('grey');

  useEffect(() => {
    if (reduced) {
      setN(chars.length);
      setPhase('grey');
      return;
    }
    let dead = false;
    const timers: ReturnType<typeof setTimeout>[] = [];
    const at = (ms: number, f: () => void) => timers.push(setTimeout(() => !dead && f(), ms));
    const run = () => {
      setN(0);
      setPhase('typing');
      let i = 0;
      const step = () => {
        i++;
        setN(i);
        if (i < chars.length) at(48 + ((i * 37) % 60), step);
        else {
          at(420, () => setPhase('grey'));
          at(1900, () => setPhase('press'));
          at(2250, () => setPhase('taken'));
          at(4300, () => setPhase('erase'));
          at(4900, run);
        }
      };
      at(600, step);
    };
    run();
    return () => {
      dead = true;
      timers.forEach(clearTimeout);
    };
  }, [reduced, typed]);

  const shown = chars.slice(0, n).join('');
  const taken = phase === 'taken';
  const showGrey = phase === 'grey' || phase === 'press';
  return (
    <div class="typing" role="img" aria-label={t('A line being typed: grey letters show after the cursor, and Tab takes them.')}>
      <div class="typing-box" aria-hidden="true">
        <span class={'typing-text' + (phase === 'erase' ? ' typing-fade' : '')}>
          {shown}
          {taken && <span>{rest}</span>}
          <span class={'typing-caret' + (reduced ? ' typing-caret-still' : '')} />
          {showGrey && (
            <span class="typing-grey">
              {rest}
              <span class="typing-next">{next}</span>
            </span>
          )}
        </span>
      </div>
      <div class={'typing-key' + (phase === 'press' ? ' typing-key-down' : '') + (showGrey ? ' typing-key-on' : '')} aria-hidden="true">
        <Kbd>Tab</Kbd>
      </div>
    </div>
  );
}

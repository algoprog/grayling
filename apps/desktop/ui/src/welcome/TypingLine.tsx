// A line that types itself and takes its suggestions: letters, then the rest of the word in grey and ONE next word dimmer, then Tab takes the
// grey word and the next one comes, a word at a time. No canvas, just text and a few timers; with reduced motion it stands still on its first
// picture (the grey rest of the word and the next word, and Tab).
import { useEffect, useState } from 'preact/hooks';
import { useReducedMotion } from '../components/motion';
import { Kbd } from '../components/ui';
import { demoFrame, demoParts, demoPresses } from '../demo';
import { t } from '../i18n';

export function TypingLine() {
  const reduced = useReducedMotion();
  const { typed } = demoParts();
  const chars = [...typed];
  const presses = demoPresses();
  const [n, setN] = useState(chars.length); // letters typed so far
  const [taken, setTaken] = useState(0); // presses of Tab done
  const [typing, setTyping] = useState(false);
  const [down, setDown] = useState(false); // Tab is pressed just now
  const [fade, setFade] = useState(false);

  useEffect(() => {
    if (reduced) {
      setN(chars.length);
      setTaken(0);
      setTyping(false);
      setDown(false);
      setFade(false);
      return;
    }
    let dead = false;
    const timers: ReturnType<typeof setTimeout>[] = [];
    const at = (ms: number, f: () => void) => timers.push(setTimeout(() => !dead && f(), ms));
    const press = (k: number) => {
      // The grey word shows for a while, Tab is pressed, and what it took is typed text now.
      at(k === 0 ? 1700 : 1150, () => setDown(true));
      at(k === 0 ? 2050 : 1500, () => {
        setDown(false);
        setTaken(k + 1);
        if (k + 1 < presses) press(k + 1);
        else {
          // Everything is taken: a moment of rest, then it goes and the line starts again.
          at(1700, () => setFade(true));
          at(2300, run);
        }
      });
    };
    const run = () => {
      setFade(false);
      setTaken(0);
      setN(0);
      setTyping(true);
      let i = 0;
      const step = () => {
        i++;
        setN(i);
        if (i < chars.length) at(48 + ((i * 37) % 60), step);
        else {
          at(420, () => {
            setTyping(false);
            press(0);
          });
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

  const f = demoFrame(typing ? 0 : taken);
  const shown = typing ? chars.slice(0, n).join('') : f.text;
  const showGrey = !typing && taken < presses;
  return (
    <div class="typing" role="img" aria-label={t('A line being typed: grey letters show after the cursor, and Tab takes them, one word at a time.')}>
      <div class="typing-box" aria-hidden="true">
        <span class={'typing-text' + (fade ? ' typing-fade' : '')}>
          {shown}
          <span class={'typing-caret' + (reduced ? ' typing-caret-still' : '')} />
          {showGrey && (
            <span class="typing-grey">
              {f.grey}
              {f.next && <span class="typing-next">{f.next}</span>}
            </span>
          )}
        </span>
      </div>
      <div class={'typing-key' + (down ? ' typing-key-down' : '') + (showGrey ? ' typing-key-on' : '')} aria-hidden="true">
        <Kbd>Tab</Kbd>
      </div>
    </div>
  );
}

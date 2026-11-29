import { useEffect, useRef } from 'preact/hooks';
import { useSignal } from '@preact/signals';
import { Logo } from '../components/icons';
import { Button } from '../components/ui';
import { t } from '../i18n';
import { appState, ipc } from '../ipc';
import { welcomeSteps, type WelcomeStep } from '../logic';
import { quietly } from '../store';
import { Allow } from './Allow';
import { Hello } from './Hello';
import { Ready } from './Ready';
import { Words } from './Words';

const STEP_NAMES: Record<WelcomeStep, () => string> = {
  hello: () => t('Hello'),
  words: () => t('Your words stay yours'),
  allow: () => t('Allow it to help'),
  ready: () => t('Getting ready'),
};

function Finished() {
  const s = appState.value!;
  const where = s.platform === 'macos' ? t('Grayling stays in your menu bar. Click the fish there to pause it, or to open the settings.') : s.platform === 'windows' ? t('Grayling stays in your notification area. Click the fish there to open the settings, or right-click to pause it.') : t('Grayling stays in your top bar or panel. Click the fish there to pause it, or to open the settings.');
  return (
    <div class="welcome">
      <main class="welcome-main finished" id="main">
        <Logo size={64} />
        <h1 class="step-title" tabIndex={-1} ref={(el) => el?.focus()}>
          {t('You are all set')}
        </h1>
        <p class="step-lead">{where}</p>
      </main>
    </div>
  );
}

export function Welcome() {
  const s = appState.value!;
  const steps = welcomeSteps(s);
  const i = useSignal(0);
  const finished = useSignal(false);
  const main = useRef<HTMLElement>(null);
  const first = useRef(true);
  const step = steps[Math.min(i.value, steps.length - 1)];
  const last = i.value >= steps.length - 1;

  useEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    main.current?.querySelector<HTMLElement>('h1')?.focus();
  }, [step]);

  if (finished.value) return <Finished />;

  const granted = s.platform === 'macos' ? s.permission.granted : s.input.installed && s.input.active;
  const next = () => {
    if (last) {
      void quietly(ipc.finishWelcome()).then(() => (finished.value = true));
    } else i.value = i.value + 1;
  };
  const label = last ? t('Done') : step === 'allow' && !granted ? t('Skip for now') : t('Next');
  const primary = !(step === 'allow' && !granted);

  return (
    <div class="welcome">
      <header class="welcome-top">
        <ol class="dots" aria-label={t('Step {n} of {total}', { n: i.value + 1, total: steps.length })}>
          {steps.map((x, k) => (
            <li key={x} class={k === i.value ? 'dot-now' : k < i.value ? 'dot-past' : ''} aria-current={k === i.value ? 'step' : undefined}>
              <span class="sr-only">{STEP_NAMES[x]()}</span>
            </li>
          ))}
        </ol>
      </header>
      <main class="welcome-main" id="main" tabIndex={-1} ref={main}>
        <div class="welcome-inner" key={step}>
          {step === 'hello' && <Hello />}
          {step === 'words' && <Words />}
          {step === 'allow' && <Allow />}
          {step === 'ready' && <Ready />}
        </div>
      </main>
      <footer class="welcome-foot">
        <div>
          {i.value > 0 && (
            <Button kind="quiet" icon="back" onClick={() => (i.value = i.value - 1)}>
              {t('Back')}
            </Button>
          )}
        </div>
        <Button kind={primary ? 'primary' : 'default'} onClick={next}>
          {label}
        </Button>
      </footer>
    </div>
  );
}

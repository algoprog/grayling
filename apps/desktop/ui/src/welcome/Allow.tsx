import { useSignal } from '@preact/signals';
import { Icon } from '../components/icons';
import { Button, Dot, Row } from '../components/ui';
import { Logo } from '../components/icons';
import { t } from '../i18n';
import { appState, ipc } from '../ipc';
import { quietly } from '../store';

/** What the switch in System Settings looks like: a row with the app and a switch that turns on (and stays on with reduced motion). */
function SwitchPicture({ on }: { on: boolean }) {
  return (
    <div class={'pic' + (on ? ' pic-on' : '')} aria-hidden="true">
      <div class="pic-bar">
        <span /> <span /> <span />
      </div>
      <div class="pic-body">
        <div class="pic-title">{t('Accessibility')}</div>
        <div class="pic-row">
          <Logo size={26} />
          <span class="pic-name">Grayling</span>
          <span class="pic-switch">
            <span class="pic-knob" />
          </span>
        </div>
      </div>
    </div>
  );
}

/**
 * macOS shows grey words of its own (docs/desktop-ui.md, `system_predictions`): two sets in one box get in each other's way, so the person is
 * asked once. Shown only once the permission is given (the page is then short: the steps and the buttons are gone) and while macOS' are on;
 * after the choice the card says what was done (it stays, though the state changed).
 */
function SystemPredictions() {
  const s = appState.value!;
  const chose = useSignal<'off' | 'both' | null>(null);
  if (chose.value === 'both' || !s.permission.granted) return null;
  if (chose.value === null && s.system_predictions !== true) return null;
  const turnOff = async () => {
    const done = await quietly(ipc.setSystemPredictions(false));
    if (done) chose.value = 'off';
  };
  return (
    <div class="card predictions" role="group" aria-label={t('macOS’s own grey words')}>
      {chose.value === 'off' ? (
        <p class="predictions-text" role="status">
          <Icon name="check" class="ok" size={18} /> <span>{t('Off. Programs that are open follow when you start them again.')}</span>
        </p>
      ) : (
        <>
          <p class="predictions-text">{t('macOS shows grey words of its own. Two sets get in each other’s way.')}</p>
          <div class="allow-actions">
            <Button kind="primary" onClick={() => void turnOff()}>
              {t('Turn macOS’s off')}
            </Button>
            <Button onClick={() => (chose.value = 'both')}>{t('Keep both')}</Button>
          </div>
        </>
      )}
    </div>
  );
}

export function Allow() {
  const s = appState.value!;
  if (s.platform === 'macos') {
    const granted = s.permission.granted;
    return (
      <div class="step step-allow">
        <h1 class="step-title" tabIndex={-1}>
          {t('Allow it to help')}
        </h1>
        <p class="step-lead">{t('To show a word after your cursor, Grayling has to read the text box you are in. macOS calls that Accessibility, and asks you once.')}</p>
        <SwitchPicture on={granted} />
        {!granted && (
          <>
            <ol class="how">
              <li>{t('Press Allow, then Open System Settings.')}</li>
              <li>{t('Under Privacy & Security → Accessibility, switch Grayling on.')}</li>
            </ol>
            <div class="allow-actions">
              <Button kind="primary" onClick={() => void quietly(ipc.askPermission())}>
                {t('Allow…')}
              </Button>
              <Button onClick={() => void quietly(ipc.openPermissionSettings())}>{t('Open System Settings')}</Button>
            </div>
          </>
        )}
        <div class="allow-state" role="status">
          {granted ? (
            <>
              <Icon name="check" class="ok" size={18} />
              <span>{t('Allowed. Thank you.')}</span>
            </>
          ) : (
            <>
              <Dot tone="busy" />
              <span>{t('Waiting for the switch…')}</span>
            </>
          )}
        </div>
        <p class="step-note">{t('That is the only permission it asks for: no Input Monitoring, no Screen Recording.')}</p>
        <SystemPredictions />
      </div>
    );
  }
  // Linux: the input source.
  const { installed, active, detail } = s.input;
  return (
    <div class="step step-allow">
      <h1 class="step-title" tabIndex={-1}>
        {t('Add the input source')}
      </h1>
      <p class="step-lead">{t('On Linux, the way to help with typing is an input source. Grayling adds one: every key passes through it to your program, and it knows only the text of the box you are in, until you leave it.')}</p>
      <div class="card">
        <Row label={t('The Grayling input source')} hint={detail}>
          {installed ? (
            <span class="value value-dot">
              <Icon name={active ? 'check' : 'info'} class={active ? 'ok' : 'quiet-icon'} size={18} />
              <span>{active ? t('Ready') : t('Added')}</span>
            </span>
          ) : (
            <Button kind="primary" onClick={() => void quietly(ipc.setUpInputSource())}>
              {t('Set it up')}
            </Button>
          )}
        </Row>
      </div>
      <div class="allow-state" role="status">
        {active ? (
          <>
            <Icon name="check" class="ok" size={18} />
            <span>{t('It is on. Thank you.')}</span>
          </>
        ) : installed ? (
          <>
            <Dot tone="busy" />
            <span>{t('Choose Grayling in your input sources: it shows up in the keyboard menu of the top bar.')}</span>
          </>
        ) : null}
      </div>
    </div>
  );
}

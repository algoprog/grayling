import { WhatIsKept } from '../components/Kept';
import { Icon, type IconName } from '../components/icons';
import { Row, Switch } from '../components/ui';
import { t } from '../i18n';
import { appState } from '../ipc';
import { setSetting } from '../store';

const LINES: { icon: IconName; text: (linux: boolean) => string }[] = [
  // On Linux the program is the input method: every key passes through it, so it is not "the box, never the keyboard".
  { icon: 'reads', text: (linux) => (linux ? t('It is your input method: keys pass straight through, and none is kept.') : t('It reads the box you are typing in, never the keyboard.')) },
  { icon: 'lock', text: () => t('Never in password fields, terminals or password managers.') },
  { icon: 'offline', text: () => t('Nothing you type leaves this computer.') },
  { icon: 'switch', text: () => t('One switch leaves out any program.') },
];

export function Words() {
  const s = appState.value!;
  return (
    <div class="step step-words">
      <h1 class="step-title" tabIndex={-1}>
        {t('Your words stay yours')}
      </h1>
      <ul class="promises">
        {LINES.map((l) => (
          <li key={l.icon}>
            <span class="promise-icon">
              <Icon name={l.icon} size={18} />
            </span>
            <span>{l.text(s.platform === 'linux')}</span>
          </li>
        ))}
      </ul>
      <div class={'card learn-switch' + (s.settings.learn ? ' learn-on' : '')}>
        <Row label={t('Learn how I write')} hint={t('Grayling keeps sentences you finish, encrypted and shuffled, on this computer, and learns your words from them at night. You can read and delete them any time.')}>
          <Switch on={s.settings.learn} onChange={(learn) => void setSetting({ learn })} />
        </Row>
        <div class="row row-plain">
          <WhatIsKept />
        </div>
      </div>
    </div>
  );
}

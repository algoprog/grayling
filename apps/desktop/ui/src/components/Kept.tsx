// What exactly is kept: said the same in the welcome and in the settings.
import { Disclosure, Link } from './ui';
import { t } from '../i18n';
import { ipc } from '../ipc';
import { PRIVACY_URL } from '../links';

export function WhatIsKept() {
  return (
    <Disclosure summary={t('What exactly is kept')}>
      <ul class="plain-list">
        <li>{t('Sentences of three words or more that you typed and finished: not what was already in the box, and not what you pasted.')}</li>
        <li>{t('Shuffled, with no time, program or window, and encrypted with a key in your system’s keychain (a file only you can read where there is none).')}</li>
        <li>{t('With “Text around the box” on, the text shown before the box (a message you answer) is kept with each sentence, encrypted the same way, and deleted with it.')}</li>
        <li>{t('Left out: anything with a run of four digits, a mail address, a link, a word that mixes letters and digits, or a very long word.')}</li>
        <li>{t('Never from password fields, terminals, password managers, private browser windows or programs you leave out.')}</li>
        <li>{t('At night, or when you press Learn now, a personal copy of the small model is trained on them, on this computer. Nothing leaves it.')}</li>
        <li>{t('Settings → Learning shows every sentence, and deletes one, a month or all of them.')}</li>
      </ul>
      <p>
        <Link onClick={() => void ipc.openUrl(PRIVACY_URL).catch(() => {})}>{t('Read the privacy page')}</Link>
      </p>
    </Disclosure>
  );
}

import { Logo } from '../components/icons';
import { Banner, Button, confirmAction, Disclosure, Group, Link, PageTitle, Row } from '../components/ui';
import { t } from '../i18n';
import { appState, ipc } from '../ipc';
import { LICENCE_URL, PRIVACY_URL, RELEASES_URL, SITE_URL } from '../links';
import { quietly } from '../store';

const open = (url: string) => void ipc.openUrl(url).catch(() => {});

export function About() {
  const s = appState.value!;
  const reset = async () => {
    const yes = await confirmAction({
      title: t('Reset the numbers?'),
      text: t('The numbers of every period and the totals start again from zero. Nothing else changes.'),
      yes: t('Reset'),
      danger: true,
    });
    if (yes) await quietly(ipc.resetCounts());
  };
  return (
    <>
      <PageTitle>{t('About')}</PageTitle>
      <div class="about-head">
        <Logo size={72} />
        <div>
          <div class="about-name">Grayling</div>
          <div class="about-version">{t('Version {version}', { version: s.version })}</div>
          <div class="about-tag">{t('Small grey words that swim ahead of your cursor.')}</div>
        </div>
      </div>
      <Group title={t('What is new')}>
        {s.update ? (
          <div class="row row-plain">
            <Banner tone="good" title={t('Version {version} is ready', { version: s.update.version })}>
              {s.update.notes}
            </Banner>
          </div>
        ) : null}
        <Row label={t('Release notes')} hint={t('What changed in each version.')}>
          <Link onClick={() => open(RELEASES_URL)}>{t('Open on GitHub')}</Link>
        </Row>
      </Group>
      <Group title={t('Privacy and licences')}>
        <Row label={t('Privacy')} hint={t('What Grayling reads, what it keeps, and what leaves this computer (nothing you type).')}>
          <Button small icon="external" onClick={() => open(PRIVACY_URL)}>
            {t('Read it')}
          </Button>
        </Row>
        <Row label={t('Website')} hint="github.com/algoprog/grayling">
          <Button small icon="external" onClick={() => open(SITE_URL)}>
            {t('Open')}
          </Button>
        </Row>
        <div class="row row-plain">
          <Disclosure summary={t('Licences')}>
            <ul class="plain-list">
              <li>{t('Grayling and its small model: AGPL-3.0-only.')}</li>
              <li>{t('The tokenizer and the language model, Qwen3.5: Apache-2.0.')}</li>
              <li>{t('llama.cpp, which runs the language model: MIT.')}</li>
            </ul>
            <p>
              <Link onClick={() => open(LICENCE_URL)}>{t('Read the licence')}</Link>
            </p>
          </Disclosure>
        </div>
      </Group>
      <Group title={t('The numbers')}>
        <Row label={t('Reset the numbers')} hint={t('Suggestions shown, taken and right, and keystrokes saved. They are only numbers.')}>
          <Button small kind="danger" onClick={() => void reset()}>
            {t('Reset')}
          </Button>
        </Row>
      </Group>
      <div class="actions">
        <Button icon="power" onClick={() => void ipc.quit().catch(() => {})}>
          {t('Quit Grayling')}
        </Button>
      </div>
    </>
  );
}

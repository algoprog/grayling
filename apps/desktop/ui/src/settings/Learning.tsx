import { useSignal } from '@preact/signals';
import { WhatIsKept } from '../components/Kept';
import { Banner, Button, confirmAction, Group, PageTitle, Progress, Row, Select, Switch } from '../components/ui';
import { plain } from '../hostwords';
import { fmtPercent, fmtSpan, fmtWhen } from '../format';
import { t, tn } from '../i18n';
import { appState, ipc } from '../ipc';
import { trainingEta } from '../logic';
import { quietly, setSetting } from '../store';
import type { HostSettings } from '../types';
import { deleteAllSentences, Sentences } from './Sentences';

export function Learning() {
  const s = appState.value!;
  const view = useSignal<'main' | 'sentences'>('main');
  if (view.value === 'sentences') return <Sentences onBack={() => (view.value = 'main')} />;

  const st = s.settings;
  const host = s.host.settings;
  const tr = s.host.status?.training;
  const running = tr?.state === 'running';
  const paused = tr?.state === 'paused';
  const eta = trainingEta(tr);
  const pct = tr?.progress && tr.progress.total > 0 ? tr.progress.done / tr.progress.total : null;
  const deviceName = tr?.device?.name;
  const device =
    tr?.device?.kind === 'cuda' ? t('the graphics card {name}', { name: deviceName ?? 'NVIDIA' }) : tr?.device?.kind === 'mps' ? t('the graphics of this Mac') : t('the processor');
  const setHost = (patch: Partial<HostSettings>) => void quietly(ipc.setHostSettings(patch));

  const keyLine =
    s.bag.key === 'keychain'
      ? t('Encrypted with a key that your system’s keychain keeps.')
      : s.bag.key === 'file'
        ? t('Encrypted with a key in a file only you can read: this computer has no keychain Grayling can use.')
        : t('There is no key to encrypt with, so nothing is kept.');

  const forget = async () => {
    const yes = await confirmAction({
      title: t('Forget what it learned?'),
      text: t('Grayling goes back to how it came. Your sentences stay, and it learns from them again the next time.'),
      yes: t('Forget'),
      danger: true,
    });
    if (yes) await quietly(ipc.learn('forget'));
  };

  return (
    <>
      <PageTitle>{t('Learning')}</PageTitle>
      <section class="group">
        <div class="card learn-card">
          <Row label={t('Learn how I write')} hint={t('Grayling keeps sentences you finish, encrypted and shuffled, on this computer, and learns your words from them at night. You can read and delete them any time.')}>
            <Switch on={st.learn} onChange={(learn) => void setSetting({ learn })} />
          </Row>
          <div class="row row-plain">
            <WhatIsKept />
          </div>
        </div>
      </section>
      <Group title={t('What is kept')}>
        <Row label={tn(s.bag.sentences, '{n} sentence kept|{n} sentences kept')} hint={keyLine}>
          <Button disabled={s.bag.sentences === 0} onClick={() => (view.value = 'sentences')}>
            {t('Show the sentences')}
          </Button>
        </Row>
        {s.bag.key === 'none' && (
          <div class="row row-plain">
            <Banner tone="warn" title={t('Nothing can be kept safely here')} />
          </div>
        )}
        <Row label={t('Delete all the sentences')} hint={t('They are gone for good. What was learned from them stays until you forget it.')}>
          <Button kind="danger" small disabled={s.bag.sentences === 0} onClick={() => void deleteAllSentences(s.bag.sentences)}>
            {t('Delete all')}
          </Button>
        </Row>
      </Group>
      <Group title={t('Learning from them')}>
        {(running || paused) && (
          <Row label={running ? t('Learning now') : t('Learning is paused')} hint={plain(tr?.detail)} stack>
            <div class="learn-progress">
              <Progress value={pct} label={t('Learning now')} />
              <div class="status-meta">
                <span>{pct !== null ? fmtPercent(pct) : ''}</span>
                {eta !== undefined && <span>{t('About {time} left', { time: fmtSpan(eta) })}</span>}
              </div>
            </div>
            <div class="btn-row">
              {running ? (
                <Button small icon="pause" onClick={() => void quietly(ipc.learn('pause'))}>
                  {t('Pause')}
                </Button>
              ) : (
                <Button small icon="play" onClick={() => void quietly(ipc.learn('now'))}>
                  {t('Go on')}
                </Button>
              )}
              <Button small icon="stop" onClick={() => void quietly(ipc.learn('stop'))}>
                {t('Stop')}
              </Button>
            </div>
          </Row>
        )}
        <Row label={t('Last learned')}>
          <span class="value">{tr?.last_at ? fmtWhen(tr.last_at) : t('Not yet')}</span>
        </Row>
        <Row label={t('Next time')}>
          <span class="value">{!st.learn ? t('Learning is off') : host?.schedule === 'manual' ? t('When you press Learn now') : tr?.next ? fmtWhen(tr.next) : t('Not planned yet')}</span>
        </Row>
        {host && (
          <Row label={t('When it learns')}>
            <Select
              value={host.schedule}
              onChange={(schedule) => setHost({ schedule })}
              options={[
                { value: 'nightly', label: t('Every night') },
                { value: 'weekly', label: t('Every week') },
                { value: 'manual', label: t('Only when I press Learn now') },
              ]}
            />
          </Row>
        )}
        <Row label={t('Learn now')}>
          <Button kind="primary" small icon="play" disabled={!s.host.connected || running || s.bag.sentences === 0} onClick={() => void quietly(ipc.learn('now'))}>
            {t('Learn now')}
          </Button>
        </Row>
        {host && (
          <Row label={t('Use the graphics card')} hint={tr?.no_gpu ? t('No graphics card Grayling can use was found, so it learns on the processor.') : t('It learns on {device} now.', { device })}>
            <Switch on={host.train_gpu} onChange={(train_gpu) => setHost({ train_gpu })} />
          </Row>
        )}
      </Group>
      <Group title={t('What it learned')}>
        <Row
          label={s.host.status?.model?.kind === 'personal' ? t('Grayling has learned from you') : t('Grayling as it came')}
          hint={s.host.status?.model?.kind === 'personal' ? (s.host.status.model.trained_at ? t('Last trained {when}.', { when: fmtWhen(s.host.status.model.trained_at) }) : undefined) : t('It has not learned from you yet.')}
        >
          <Button kind="danger" small disabled={s.host.status?.model?.kind !== 'personal'} onClick={() => void forget()}>
            {t('Forget what it learned')}
          </Button>
        </Row>
      </Group>
    </>
  );
}

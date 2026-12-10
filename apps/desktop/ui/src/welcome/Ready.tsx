import { Icon } from '../components/icons';
import { Announce, Banner, Button, Check, Progress } from '../components/ui';
import { downloading, plain } from '../hostwords';
import { fmtGB, fmtMB, fmtPercent, fmtSpan } from '../format';
import { t } from '../i18n';
import { appState, ipc } from '../ipc';
import { DOWNLOAD_GB, activityOf } from '../logic';
import { quietly, setupEta } from '../store';
import { useSignal } from '@preact/signals';
import { TryBox } from './TryBox';

export function Ready() {
  const s = appState.value!;
  const small = useSignal(false);
  const st = s.host.status?.state;
  const a = activityOf(s, Date.now(), { setupEta: setupEta.value });
  const working = st === 'setting-up' || st === 'starting';
  const done = st === 'ready';
  const failed = st === 'failed';
  const gone = !s.host.connected;
  const pct = typeof a.progress === 'number' ? Math.round(a.progress * 100) : null;
  const start = () => void quietly(ipc.setUpModels(small.value));

  return (
    <div class="step step-ready">
      <h1 class="step-title" tabIndex={-1}>
        {t('Getting ready')}
      </h1>
      <div class="card get">
        {gone ? (
          <Banner tone="bad" title={t("Grayling's engine is not running")} actions={<Button small icon="refresh" onClick={() => void quietly(ipc.appState())}>{t('Try again')}</Button>}>
            {plain(s.host.error)}
          </Banner>
        ) : failed ? (
          <Banner tone="bad" title={t('Getting ready did not work')} actions={<Button small icon="refresh" onClick={start}>{t('Try again')}</Button>}>
            {plain(s.host.status?.detail)}
            <span class="row-hint-more">{t('Grayling also tries again by itself later, and the download continues from where it stopped.')}</span>
          </Banner>
        ) : done ? (
          <div class="get-done">
            <Icon name="check" class="ok" size={20} />
            <div>
              <div class="get-title">{t('Everything is ready.')}</div>
              <div class="get-sub">{t('Grey words now show in the text boxes you type in.')}</div>
            </div>
          </div>
        ) : working ? (
          <div class="get-work">
            <div class="get-title">{a.what ? downloading(a.what) : (plain(a.detail) ?? t('Downloading what it needs'))}</div>
            <Progress value={typeof a.progress === 'number' ? a.progress : null} label={t('Getting ready')} />
            <div class="status-meta">
              <span>{a.what && a.total ? t('{done} of {total}', { done: fmtMB((a.done ?? 0) / 1e6), total: fmtMB(a.total / 1e6) }) : pct !== null ? fmtPercent(pct / 100) : ''}</span>
              {a.eta !== undefined && <span>{t('About {time} left', { time: fmtSpan(a.eta) })}</span>}
            </div>
            <div class="get-sub">{t('You can finish now: the download goes on in the background.')}</div>
          </div>
        ) : (
          <div class="get-ask">
            <div class="get-title">{t('What is downloaded, once')}</div>
            <ul class="downloads">
              <li>
                <span>{t('The small model: the words themselves')}</span>
                <span class="size">{fmtGB(DOWNLOAD_GB.small)}</span>
              </li>
              <li class={small.value ? 'skipped' : ''}>
                <span>{t('A language model beside it: better guesses, if this computer has the memory')}</span>
                <span class="size">{fmtGB(DOWNLOAD_GB.full - DOWNLOAD_GB.small)}</span>
              </li>
            </ul>
            <div class="get-actions">
              <Check checked={small.value} onChange={(v) => (small.value = v)}>
                {t('Smaller download ({size}): the small model alone', { size: fmtGB(DOWNLOAD_GB.small) })}
              </Check>
              <Button kind="primary" icon="download" onClick={start}>
                {t('Download {size}', { size: fmtGB(small.value ? DOWNLOAD_GB.small : DOWNLOAD_GB.full) })}
              </Button>
            </div>
          </div>
        )}
        <Announce text={working && pct !== null ? `${t('Getting ready')}: ${Math.floor(pct / 10) * 10}%` : done ? t('Everything is ready.') : ''} />
      </div>
      <TryBox ready={done} />
    </div>
  );
}

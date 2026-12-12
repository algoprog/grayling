import { signal, useSignal } from '@preact/signals';
import { useEffect } from 'preact/hooks';
import { Announce, Banner, Button, Dot, Group, PageTitle, Progress, Row, Segmented, Select, Switch } from '../components/ui';
import { downloading, plain, problemText, visibleProblems } from '../hostwords';
import { fmtDate, fmtMB, fmtNum, fmtPercent, fmtSpan, fmtUntil } from '../format';
import { LANGUAGES, LANGUAGE_NAMES, t } from '../i18n';
import { appState, ipc } from '../ipc';
import { PAUSE, activityOf, pausedForEver, periodCounts, periodShown, periodsOf, todayNumbers, toneOf, isPaused, type Activity, type Period } from '../logic';
import { choosePeriod, quietly, setSetting, setupEta, showPage, usagePeriod } from '../store';
import type { AppState } from '../types';

export function activityText(a: Activity): { line: string; sub?: string } {
  switch (a.kind) {
    case 'host-gone':
      return { line: t("Grayling's engine is not running"), sub: plain(a.detail) };
    case 'permission':
      return { line: t('Waiting for your permission'), sub: t('Grayling cannot read the text box you are typing in until you allow it.') };
    case 'input':
      return { line: t('The input source is not set up'), sub: a.detail };
    case 'failed':
      return { line: t('Getting ready did not work'), sub: plain(a.detail) };
    case 'off':
      return { line: t('Suggestions are off'), sub: t('Nothing is shown and nothing is read.') };
    case 'paused':
      return { line: pausedForEver(a.until ?? 0) ? t('Paused until you turn it on again') : t('Paused until {time}', { time: fmtUntil(a.until ?? 0) }), sub: t('Nothing is shown and nothing is read.') };
    case 'quiet':
      return { line: t('Quiet while a screen reader is on'), sub: t('Nothing is shown and nothing is read, and every key goes to your program.') };
    case 'waiting':
      return { line: t('Not set up yet'), sub: t('It downloads what it needs the first time you type somewhere, or now.') };
    case 'setting-up':
      return { line: t('Getting ready'), sub: a.what ? downloading(a.what) : plain(a.detail) };
    case 'starting':
      return { line: t('Starting') };
    case 'learning':
      return { line: t('Learning from your sentences'), sub: plain(a.detail) };
    case 'learning-paused':
      return { line: t('Learning is paused'), sub: t('It goes on when you press Learn now.') };
    default:
      return { line: t('Suggestions are on'), sub: t('Grey words show in the text boxes you type in.') };
  }
}

/** The line, and the bar under it where something is under way; the time left only where it is known. */
export function StatusCard({ s }: { s: AppState }) {
  const a = activityOf(s, Date.now(), { setupEta: setupEta.value });
  const { line, sub } = activityText(a);
  const pct = typeof a.progress === 'number' ? Math.round(a.progress * 100) : null;
  const step = pct === null ? '' : `${Math.floor(pct / 10) * 10}`;
  return (
    <div class="card status">
      <div class="status-line">
        <Dot tone={toneOf(a)} />
        <div class="status-text">
          <div class="status-title">{line}</div>
          {sub && <div class="status-sub">{sub}</div>}
        </div>
        {a.kind === 'waiting' && (
          <Button small onClick={() => void quietly(ipc.setUpModels(false))}>
            {t('Get ready now')}
          </Button>
        )}
        {a.kind === 'quiet' && (
          <Button small onClick={() => showPage('suggestions', 'screen-reader')}>
            {t('Open the switch')}
          </Button>
        )}
      </div>
      {a.progress !== undefined && (
        <div class="status-bar">
          <Progress value={a.progress} label={line} />
          <div class="status-meta">
            <span>{a.what && a.total ? t('{done} of {total}', { done: fmtMB((a.done ?? 0) / 1e6), total: fmtMB(a.total / 1e6) }) : pct !== null ? fmtPercent(pct / 100) : ''}</span>
            {a.eta !== undefined && <span>{t('About {time} left', { time: fmtSpan(a.eta) })}</span>}
          </div>
        </div>
      )}
      <Announce text={step ? `${line}: ${step}%` : line} />
    </div>
  );
}

/** What the app's own update did, once: kept here when the page first sees it (the app is told at once, so that no later window shows it again). */
const updatedBanner = signal<{ version: string; notes?: string } | null>(null);

/** What a notice above already says, with a button: the state card would only say it again. */
const NOTICED = ['host-gone', 'permission', 'input', 'failed'];

function Notices({ s }: { s: AppState }) {
  const out = [];
  if (!s.host.connected)
    out.push(
      <Banner key="host" tone="bad" title={t("Grayling's engine is not running")} actions={<Button small icon="refresh" onClick={() => void quietly(ipc.appState())}>{t('Try again')}</Button>}>
        {plain(s.host.error) ?? t('Suggestions work again as soon as it is back.')}
      </Banner>,
    );
  if (s.permission.needed && !s.permission.granted)
    out.push(
      <Banner
        key="perm"
        tone="warn"
        title={t('Allow Grayling to help')}
        actions={
          <>
            <Button small kind="primary" onClick={() => void quietly(ipc.askPermission())}>
              {t('Allow…')}
            </Button>
            <Button small onClick={() => void quietly(ipc.openPermissionSettings())}>
              {t('Open System Settings')}
            </Button>
          </>
        }
      >
        {t('It reads the text box you are typing in through Accessibility. Switch Grayling on under Privacy & Security → Accessibility.')}
      </Banner>,
    );
  if (s.input.needed && !(s.input.installed && s.input.active))
    out.push(
      <Banner
        key="input"
        tone="warn"
        title={s.input.installed ? t('Choose Grayling as an input source') : t('Add the Grayling input source')}
        actions={
          !s.input.installed && (
            <Button small kind="primary" onClick={() => void quietly(ipc.setUpInputSource())}>
              {t('Set it up')}
            </Button>
          )
        }
      >
        {s.input.detail ?? t('On Linux, Grayling works as an input source: every key still passes through to the program.')}
      </Banner>,
    );
  if (s.host.connected && s.host.status?.state === 'failed')
    out.push(
      <Banner key="failed" tone="bad" title={t('Getting ready did not work')} actions={<Button small icon="refresh" onClick={() => void quietly(ipc.retry())}>{t('Try again')}</Button>}>
        {plain(s.host.status.detail)}
        <span class="row-hint-more">{t('Grayling also tries again by itself later, and the download continues from where it stopped.')}</span>
      </Banner>,
    );
  for (const p of visibleProblems(s.problems))
    out.push(
      <Banner key={p.kind + (p.name ?? '')} tone="warn" title={t('Something is in the way')}>
        {problemText(p)}
      </Banner>,
    );
  if (updatedBanner.value)
    out.push(
      <Banner key="updated" tone="good" title={t('Updated to {version}', { version: updatedBanner.value.version })}>
        {updatedBanner.value.notes}
      </Banner>,
    );
  if (s.update && s.update.progress === undefined)
    out.push(
      <Banner key="update" tone="good" title={t('Version {version} is ready', { version: s.update.version })} actions={<Button small kind="primary" icon="download" onClick={() => void quietly(ipc.installUpdate())}>{t('Install and restart')}</Button>}>
        {s.update.notes}
      </Banner>,
    );
  return out.length ? <div class="notices">{out}</div> : null;
}

function Numbers({ s }: { s: AppState }) {
  const usage = s.host.status?.usage;
  const period = periodShown(usagePeriod.value, usage);
  const n = todayNumbers(periodCounts(usage, period));
  const labels: Record<Period, string> = { today: t('Today'), week: t('7 days'), month: t('30 days'), year: t('12 months'), all: t('All time') };
  return (
    <section class="group" aria-label={t('Your numbers')}>
      <div class="period-bar">
        <Segmented label={t('Period')} value={period} options={periodsOf(usage).map((p) => ({ value: p, label: labels[p] }))} onChange={choosePeriod} />
        {period === 'all' && usage?.since ? <span class="period-since">{t('Since {date}', { date: fmtDate(usage.since) })}</span> : null}
      </div>
      <div class="stats" aria-live="polite">
        <Stat value={fmtNum(n.taken)} label={t('Words taken')} />
        <Stat value={fmtNum(n.saved)} label={t('Keystrokes saved')} />
        <Stat value={n.right === null ? '–' : fmtPercent(n.right)} label={t('Right of shown')} sr={n.right === null ? t('Not enough yet') : undefined} />
      </div>
    </section>
  );
}

function Stat({ value, label, sr }: { value: string; label: string; sr?: string }) {
  return (
    <div class="stat">
      <div class="stat-value">
        <span aria-hidden={sr ? true : undefined}>{value}</span>
        {sr && <span class="sr-only">{sr}</span>}
      </div>
      <div class="stat-label">{label}</div>
    </div>
  );
}

export function General() {
  const s = appState.value!;
  const checked = useSignal(false);
  const checking = useSignal(false);
  const paused = isPaused(s.settings);
  const check = async () => {
    checking.value = true;
    await quietly(ipc.checkUpdate());
    checking.value = false;
    checked.value = true;
  };
  const up = s.update;
  const by = s.update_by ?? 'app';
  useEffect(() => {
    if (s.updated && !updatedBanner.value) {
      updatedBanner.value = s.updated;
      void quietly(ipc.updatedSeen());
    }
  }, [s.updated]);
  return (
    <>
      <PageTitle>{t('General')}</PageTitle>
      <Notices s={s} />
      {!NOTICED.includes(activityOf(s).kind) && <StatusCard s={s} />}
      <Group>
        <Row label={t('Suggestions')} hint={t('Grey words in the text boxes of your programs.')}>
          <Switch on={s.settings.enabled} onChange={(enabled) => void setSetting({ enabled })} />
        </Row>
        <Row label={t('Pause')} hint={paused ? (pausedForEver(s.settings.paused_until) ? t('Paused until you turn it on again') : t('Paused until {time}', { time: fmtUntil(s.settings.paused_until) })) : t('Nothing is shown and nothing is read while it is paused.')} stack>
          {paused ? (
            <Button small icon="play" onClick={() => void quietly(ipc.pause(0))}>
              {t('Turn on again')}
            </Button>
          ) : (
            <div class="btn-row" role="group" aria-label={t('Pause')}>
              <Button small icon="pause" onClick={() => void quietly(ipc.pause(PAUSE.hour))}>
                {t('For an hour')}
              </Button>
              <Button small onClick={() => void quietly(ipc.pause(PAUSE.tomorrow))}>
                {t('Until tomorrow')}
              </Button>
              <Button small onClick={() => void quietly(ipc.pause(PAUSE.forever))}>
                {t('Until I turn it on')}
              </Button>
            </div>
          )}
        </Row>
        <Row label={t('Start when I sign in')}>
          <Switch on={s.autostart} onChange={(on) => void quietly(ipc.setAutostart(on))} />
        </Row>
        {s.system_predictions !== null && s.system_predictions !== undefined && (
          <Row
            label={t('macOS’s own grey words')}
            hint={t('Two sets get in each other’s way. In System Settings → Keyboard → Text Input → Edit: “Show inline predictive text”.')}
          >
            <Switch on={s.system_predictions} onChange={(on) => void quietly(ipc.setSystemPredictions(on))} />
          </Row>
        )}
      </Group>
      <Numbers s={s} />
      <Group title={t('Updates')}>
        {up && up.progress !== undefined ? (
          <Row label={t('Installing version {version}', { version: up.version })} hint={t('Grayling restarts when it is done.')} stack>
            <Progress value={up.progress} label={t('Installing version {version}', { version: up.version })} />
          </Row>
        ) : (
          <Row
            label={t('Grayling {version}', { version: s.version })}
            hint={
              up
                ? t('Version {version} is ready', { version: up.version })
                : by === 'store'
                  ? t('The Microsoft Store brings new versions.')
                  : by === 'package'
                    ? t('Your package manager brings new versions.')
                    : by === 'none'
                      ? t('This copy does not update itself.')
                      : checked.value
                        ? t('You have the newest version.')
                        : undefined
            }
          >
            {by !== 'app' && !up ? null : up ? (
              <Button small kind="primary" icon="download" onClick={() => void quietly(ipc.installUpdate())}>
                {t('Install and restart')}
              </Button>
            ) : (
              <Button small icon="refresh" busy={checking.value} onClick={() => void check()}>
                {t('Check for updates')}
              </Button>
            )}
          </Row>
        )}
        {by === 'app' && (
          <Row label={t('Update automatically')} hint={t('Looks a few times a day on github.com and installs new versions while you are not typing.')}>
            <Switch on={s.settings.check_updates} onChange={(check_updates) => void setSetting({ check_updates })} />
          </Row>
        )}
      </Group>
      <Group title={t('Language')}>
        <Row label={t('Language')} hint={t('Grayling suggests in the language you write in; this is the language of these windows.')}>
          <Select
            value={s.settings.language}
            onChange={(language) => void setSetting({ language })}
            options={[{ value: '', label: t('Same as the system') }, ...LANGUAGES.map((l) => ({ value: l as string, label: LANGUAGE_NAMES[l] }))]}
          />
        </Row>
      </Group>
    </>
  );
}


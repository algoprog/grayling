import { Button, Dot, Group, Link, PageTitle, Row, Segmented, Slider, TextField } from '../components/ui';
import { plain } from '../hostwords';
import { fmtMB, fmtMs, fmtNum } from '../format';
import { t } from '../i18n';
import { appState, ipc } from '../ipc';
import { quietly } from '../store';
import type { HostSettings, HostStatus } from '../types';

function llmLine(llm: HostStatus['llm'] | undefined, mode: HostSettings['llm']): { tone: 'on' | 'busy' | 'quiet' | 'warn' | 'bad'; text: string; why?: string } {
  if (mode === 'off') return { tone: 'quiet', text: t('Not running: you switched it off.') };
  switch (llm?.state) {
    case 'ready':
      return { tone: 'on', text: t('Running') };
    case 'starting':
      return { tone: 'busy', text: t('Starting'), why: plain(llm.detail) };
    case 'memory':
      return {
        tone: 'warn',
        text: t('Not running: not enough free memory.'),
        why:
          llm.need_mb && llm.free_mb !== undefined
            ? t('It needs about {need}, and {free} is free right now. The small model alone still works.', { need: fmtMB(llm.need_mb), free: fmtMB(llm.free_mb) })
            : plain(llm.detail),
      };
    case 'failed':
      return { tone: 'bad', text: t('Not running: it did not start.'), why: llm.detail };
    default:
      return { tone: 'quiet', text: t('Not running yet.'), why: plain(llm?.detail) ?? t('It starts after the first download.') };
  }
}

/** The download address as the engine takes it: empty, or an https:// address without spaces, at most 200 characters. */
export function mirrorError(v: string): string | null {
  return v === '' || (v.length <= 200 && /^https:\/\/(?![.:@/?#])[\x21-\x7e]+$/.test(v)) ? null : t('Use an https:// address without spaces, at most 200 characters.');
}

export function Model() {
  const s = appState.value!;
  const host = s.host.settings;
  const status = s.host.status;
  const set = (patch: Partial<HostSettings>) => void quietly(ipc.setHostSettings(patch));
  if (!host) {
    return (
      <>
        <PageTitle>{t('Model')}</PageTitle>
        <Group>
          <Row label={t("Grayling's engine is not running")} hint={s.host.error ?? t('These settings come back when it does.')} />
        </Group>
      </>
    );
  }
  const l = llmLine(status?.llm, host.llm);
  const failed = host.llm !== 'off' && status?.llm?.state === 'failed';
  const mem = status?.memory;
  const stats = status?.stats;
  return (
    <>
      <PageTitle>{t('Model')}</PageTitle>
      <p class="lead">{t('Two models read what you have typed: a small one that is always there, and a language model beside it that makes the guesses better.')}</p>
      <Group title={t('Language model')}>
        <Row label={t('Language model')} stack hint={t('Automatic runs it when this computer has the memory for it.')}>
          <Segmented
            value={host.llm}
            onChange={(llm) => set({ llm })}
            options={[
              { value: 'auto', label: t('Automatic') },
              { value: 'on', label: t('On') },
              { value: 'off', label: t('Off') },
            ]}
          />
        </Row>
        <Row
          label={
            <span class="value-dot">
              <Dot tone={l.tone} />
              <span>{l.text}</span>
            </span>
          }
          hint={
            failed ? (
              <>
                {l.why}
                <span class="row-hint-more">{t('Grayling also tries again by itself later, and the download continues from where it stopped.')}</span>
              </>
            ) : (
              l.why
            )
          }
          stack={failed}
        >
          {failed && (
            <div class="btn-row">
              <Button small icon="refresh" onClick={() => void quietly(ipc.retry())}>
                {t('Try again')}
              </Button>
              <Link onClick={() => void quietly(ipc.openModelsFolder())}>{t('Open the models folder')}</Link>
            </div>
          )}
        </Row>
        <Row label={t('Size')} hint={t('8-bit guesses a little better; 4-bit is smaller and quicker to load.')} stack>
          <Segmented value={host.quant} onChange={(quant) => set({ quant })} options={[{ value: 'q8', label: t('8-bit') }, { value: 'q4', label: t('4-bit') }]} />
        </Row>
        <Row label={t('Threads')} hint={t('How many processor threads it may use. Automatic picks from the computer’s cores.')}>
          <Slider value={host.threads} min={0} max={32} step={1} onChange={(threads) => set({ threads })} format={(n) => (n === 0 ? t('Automatic') : fmtNum(n))} />
        </Row>
      </Group>
      <Group title={t('Downloads')}>
        <Row label={t('Download from')} stack hint={t('A mirror of Hugging Face, such as https://hf-mirror.com, if huggingface.co is slow or blocked where you are. Files are checked against their checksums either way.')}>
          <TextField value={host.mirror ?? ''} placeholder="https://huggingface.co" check={mirrorError} onCommit={(mirror) => set({ mirror })} />
        </Row>
      </Group>
      <Group title={t('In use')}>
        {mem && (mem.host_mb || mem.llm_mb) ? (
          <Row label={t('Memory')} hint={mem.llm_mb ? t('The engine {engine}, the language model {llm}.', { engine: fmtMB(mem.host_mb), llm: fmtMB(mem.llm_mb) }) : t('The engine {engine}.', { engine: fmtMB(mem.host_mb) })}>
            <span class="value">{fmtMB(mem.host_mb + mem.llm_mb)}</span>
          </Row>
        ) : (
          <Row label={t('Memory')}>
            <span class="value">{t('Nothing loaded')}</span>
          </Row>
        )}
        {stats?.p50_ms !== undefined && (
          <Row label={t('Time for a suggestion')} hint={stats.p90_ms !== undefined ? t('Nine in ten take {ms} or less.', { ms: fmtMs(stats.p90_ms) }) : undefined}>
            <span class="value">{fmtMs(stats.p50_ms)}</span>
          </Row>
        )}
      </Group>
    </>
  );
}


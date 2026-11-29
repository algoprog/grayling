import { useEffect } from 'preact/hooks';
import { useSignal } from '@preact/signals';
import { Icon } from '../components/icons';
import { Button, Disclosure, Group, PageTitle, Row, Switch } from '../components/ui';
import { turnOffThere, whyOff } from '../hostwords';
import { t } from '../i18n';
import { appState, ipc } from '../ipc';
import { programPatch } from '../logic';
import { quietly, setSetting } from '../store';
import type { Program } from '../types';

function Avatar({ name }: { name: string }) {
  return (
    <span class="avatar" aria-hidden="true">
      {[...name][0]?.toLocaleUpperCase()}
    </span>
  );
}

function ProgramRow({ p }: { p: Program }) {
  const s = appState.value!;
  const never = p.state === 'never';
  return (
    <Row
      lead={<Avatar name={p.name} />}
      label={p.name}
      hint={
        p.state !== 'on' && p.why ? (
          <>
            {whyOff(p.why)}
            {p.why === 'own_suggestions' &&
              turnOffThere(p.id).map((line) => (
                <span class="row-hint-more" key={line}>
                  {line}
                </span>
              ))}
          </>
        ) : undefined
      }
    >
      {never ? (
        <span class="locked">
          <Icon name="lock" size={16} />
          <span>{t('Always left alone')}</span>
        </span>
      ) : (
        <Switch on={p.state === 'on'} onChange={(on) => void setSetting(programPatch(s.settings, p.id, on))} />
      )}
    </Row>
  );
}

export function Programs() {
  const s = appState.value!;
  const list = useSignal<Program[] | null>(null);
  const key = JSON.stringify([s.settings.left_out, s.settings.let_in]);
  useEffect(() => {
    let live = true;
    const load = () => void ipc.programs().then((p) => live && (list.value = p), () => {});
    load();
    const id = setInterval(load, 5000);
    return () => {
      live = false;
      clearInterval(id);
    };
  }, [key]);
  const add = async () => {
    const p = await quietly(ipc.pickProgram());
    if (p) await setSetting(programPatch(s.settings, p.id, false));
  };
  const all = list.value ?? [];
  const running = all.filter((p) => p.running);
  const others = all.filter((p) => !p.running);
  return (
    <>
      <PageTitle>{t('Programs')}</PageTitle>
      <p class="lead">{t('Grayling helps in every program except the ones that are off here. Switch one off and it is left completely alone.')}</p>
      {list.value === null ? null : all.length === 0 ? (
        <Group>
          <Row label={t('No programs to show yet')} hint={t('Programs show here while they are running.')} />
        </Group>
      ) : (
        <>
          {running.length > 0 && (
            <Group title={t('Running now')}>
              {running.map((p) => (
                <ProgramRow key={p.id} p={p} />
              ))}
            </Group>
          )}
          {others.length > 0 && (
            <Group title={t('Other programs')}>
              {others.map((p) => (
                <ProgramRow key={p.id} p={p} />
              ))}
            </Group>
          )}
        </>
      )}
      <div class="actions">
        <Button icon="plus" onClick={() => void add()}>
          {t('Add a program…')}
        </Button>
        <span class="actions-note">{t('Pick a program to leave out.')}</span>
      </div>
      <Disclosure summary={t('What is always left alone')}>
        <ul class="plain-list">
          <li>{t('Password fields, and anything while the system says input is secure.')}</li>
          <li>{t('Password managers, the lock screen and the system’s password prompts.')}</li>
          <li>{t('Programs that show suggestions of their own, such as Hydor.')}</li>
          <li>{t('Terminals, remote desktops, virtual machines and code editors, unless you switch them on above.')}</li>
          <li>{t('Programs and web pages that have grey words of their own, such as Edge, Word, Outlook and Google Docs, and spreadsheets, where Tab moves to the next cell.')}</li>
          <li>{t('Private browser windows keep nothing: suggestions work there, but nothing you type is learned from.')}</li>
        </ul>
      </Disclosure>
    </>
  );
}

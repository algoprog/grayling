// The sentences the bag holds, word for word: a search, a month, and a button to delete each, a month or all.
import { useEffect } from 'preact/hooks';
import { useSignal } from '@preact/signals';
import { Button, confirmAction, IconButton, PageTitle, Select } from '../components/ui';
import { Icon } from '../components/icons';
import { fmtMonth, fmtNum } from '../format';
import { t, tn } from '../i18n';
import { appState, ipc } from '../ipc';
import { monthsDescending } from '../logic';
import { quietly } from '../store';
import type { BagItem } from '../types';

const PAGE = 50;

/** Ask, then delete every sentence. */
export async function deleteAllSentences(n: number) {
  const yes = await confirmAction({
    title: t('Delete all the sentences?'),
    text: tn(n, 'This deletes {n} sentence for good. What Grayling already learned from them stays until you forget it.|This deletes {n} sentences for good. What Grayling already learned from them stays until you forget it.'),
    yes: t('Delete all'),
    danger: true,
  });
  if (yes) await quietly(ipc.bagDelete({ all: true }));
}

export function Sentences({ onBack }: { onBack: () => void }) {
  const s = appState.value!;
  const query = useSignal('');
  const month = useSignal('');
  const items = useSignal<BagItem[]>([]);
  const total = useSignal(0);
  const loaded = useSignal(false);
  const kept = s.bag.sentences;

  // Load again when the search or the month changes (after a short rest of the typing), and when the number of sentences does.
  useEffect(() => {
    let live = true;
    const id = setTimeout(
      () => {
        void ipc.bagList({ query: query.value, month: month.value || undefined, offset: 0, limit: Math.max(PAGE, items.value.length) }).then(
          (r) => {
            if (!live) return;
            items.value = r.items;
            total.value = r.total;
            loaded.value = true;
          },
          () => {},
        );
      },
      loaded.value ? 180 : 0,
    );
    return () => {
      live = false;
      clearTimeout(id);
    };
  }, [query.value, month.value, kept]);

  const more = async () => {
    const r = await quietly(ipc.bagList({ query: query.value, month: month.value || undefined, offset: items.value.length, limit: PAGE }));
    if (r) {
      items.value = [...items.value, ...r.items];
      total.value = r.total;
    }
  };
  const removeOne = async (id: string) => {
    await quietly(ipc.bagDelete({ ids: [id] }));
  };
  const removeMonth = async () => {
    const m = month.value;
    const n = s.bag.months.find((x) => x.month === m)?.sentences ?? 0;
    const yes = await confirmAction({
      title: t('Delete the sentences of {month}?', { month: fmtMonth(m) }),
      text: tn(n, 'This deletes {n} sentence for good.|This deletes {n} sentences for good.'),
      yes: t('Delete'),
      danger: true,
    });
    if (yes) {
      month.value = '';
      await quietly(ipc.bagDelete({ month: m }));
    }
  };
  const removeAll = () => deleteAllSentences(s.bag.sentences);

  return (
    <>
      <div class="crumb">
        <Button small kind="quiet" icon="back" onClick={onBack}>
          {t('Learning')}
        </Button>
      </div>
      <PageTitle>{t('Your sentences')}</PageTitle>
      <p class="lead">{t('These are the sentences Grayling keeps, in no order and with no time. Delete any of them.')}</p>
      <div class="filters">
        <label class="search">
          <span class="sr-only">{t('Search the sentences')}</span>
          <Icon name="search" size={16} class="search-icon" />
          <input type="search" value={query.value} placeholder={t('Search')} onInput={(e) => (query.value = e.currentTarget.value)} />
        </label>
        <label class="filter-month">
          <span class="sr-only">{t('Month')}</span>
          <Select
            label={t('Month')}
            value={month.value}
            onChange={(v) => (month.value = v)}
            options={[{ value: '', label: t('All months') }, ...monthsDescending(s.bag.months).map((m) => ({ value: m.month, label: `${fmtMonth(m.month)} (${fmtNum(m.sentences)})` }))]}
          />
        </label>
      </div>
      <p class="count" aria-live="polite">
        {kept === 0 ? t('Nothing is kept right now.') : loaded.value ? tn(total.value, '{n} sentence|{n} sentences') : ''}
      </p>
      {items.value.length > 0 && (
        <ul class="sentences card">
          {items.value.map((it) => (
            <li key={it.id}>
              <span class="sentence-text" lang="">
                {it.text}
                {it.around && (
                  <span class="sentence-around">
                    <span class="sr-only">{t('Answering')}: </span>
                    {it.around}
                  </span>
                )}
              </span>
              <span class="sentence-month">{fmtMonth(it.month)}</span>
              <IconButton icon="trash" label={t('Delete this sentence')} danger onClick={() => void removeOne(it.id)} />
            </li>
          ))}
        </ul>
      )}
      {kept > 0 && <p class="sentences-note">{t('Each sentence is kept with the text it answered, when “Text around the box” is on. Deleting a sentence deletes that text too.')}</p>}
      {items.value.length < total.value && (
        <div class="actions">
          <Button onClick={() => void more()}>{t('Show more')}</Button>
        </div>
      )}
      {loaded.value && items.value.length === 0 && kept > 0 && <p class="empty">{t('No sentence matches.')}</p>}
      <div class="actions actions-end">
        {month.value && (
          <Button kind="danger" icon="trash" onClick={() => void removeMonth()}>
            {t('Delete {month}', { month: fmtMonth(month.value) })}
          </Button>
        )}
        <Button kind="danger" icon="trash" disabled={kept === 0} onClick={() => void removeAll()}>
          {t('Delete all')}
        </Button>
      </div>
    </>
  );
}

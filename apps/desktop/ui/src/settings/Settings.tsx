import { useEffect, useRef } from 'preact/hooks';
import { Icon, Mark, type IconName } from '../components/icons';
import { visibleProblems } from '../hostwords';
import { appState } from '../ipc';
import { t } from '../i18n';
import { activityOf } from '../logic';
import { page, pageFocus, pageTarget, showPage } from '../store';
import { PAGES, type PageId } from '../types';
import { General } from './General';
import { Suggestions } from './Suggestions';
import { Programs } from './Programs';
import { Learning } from './Learning';
import { Model } from './Model';
import { About } from './About';

const NAMES: Record<PageId, () => string> = {
  general: () => t('General'),
  suggestions: () => t('Suggestions'),
  programs: () => t('Programs'),
  learning: () => t('Learning'),
  model: () => t('Model'),
  about: () => t('About'),
};

/** Whether a page has something that wants the person: a dot beside its name. */
function attention(id: PageId): boolean {
  const s = appState.value;
  if (!s || id !== 'general') return false;
  const k = activityOf(s).kind;
  return k === 'host-gone' || k === 'permission' || k === 'input' || k === 'failed' || visibleProblems(s.problems).length > 0 || (!!s.update && s.update.progress === undefined);
}

export function Settings() {
  const s = appState.value;
  const main = useRef<HTMLElement>(null);
  const first = useRef(true);
  // A page asked for (the tray, a click): the heading is focused, so that a screen reader says where it is. Not at the first draw.
  useEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    const want = pageTarget.value ? main.current?.querySelector<HTMLElement>(`[data-target="${pageTarget.value}"]`) : null;
    (want ?? main.current?.querySelector<HTMLElement>('h1'))?.focus();
  }, [pageFocus.value]);
  if (!s) return null;
  const Page = { general: General, suggestions: Suggestions, programs: Programs, learning: Learning, model: Model, about: About }[page.value];
  return (
    <div class="settings">
      <a class="skip" href="#main" onClick={(e) => (e.preventDefault(), main.current?.focus())}>
        {t('Skip to the page')}
      </a>
      <nav class="side" aria-label={t('Settings pages')}>
        <div class="side-brand" aria-hidden="true">
          <Mark size={26} />
          <span>Grayling</span>
        </div>
        <ul>
          {PAGES.map((id) => (
            <li key={id}>
              <button type="button" class="side-item" aria-current={page.value === id ? 'page' : undefined} onClick={() => showPage(id)}>
                <Icon name={id as IconName} size={18} />
                <span>{NAMES[id]()}</span>
                {attention(id) && (
                  <span class="side-dot" role="img" aria-label={t('needs your attention')} />
                )}
              </button>
            </li>
          ))}
        </ul>
      </nav>
      <main class="main" id="main" tabIndex={-1} ref={main}>
        <div class="main-inner">
          <Page />
        </div>
      </main>
    </div>
  );
}

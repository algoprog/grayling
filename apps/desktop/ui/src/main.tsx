import { render } from 'preact';
import { effect } from '@preact/signals';
import 'grayling/web/style.css';
import './styles/base.css';
import './styles/components.css';
import './styles/welcome.css';
import './styles/settings.css';
import { App } from './app';
import { appState, connect, inTauri, ipc, listenAll } from './ipc';
import { language, direction, setLanguage, t } from './i18n';
import { showPage } from './store';

type WindowKind = 'welcome' | 'settings';

async function windowKind(params: URLSearchParams): Promise<WindowKind> {
  const w = params.get('window');
  if (w === 'welcome' || w === 'settings') return w;
  if (inTauri()) {
    try {
      const { getCurrentWindow } = await import('@tauri-apps/api/window');
      return getCurrentWindow().label === 'welcome' ? 'welcome' : 'settings';
    } catch {
      /* the label is not known: the settings are the safer window */
    }
  }
  return appState.value && !appState.value.settings.welcomed ? 'welcome' : 'settings';
}

/** The theme is the system's unless the address says one (for screenshots): dark when the system says nothing. */
function watchTheme(params: URLSearchParams) {
  const root = document.documentElement;
  const forced = params.get('theme');
  const mq = matchMedia('(prefers-color-scheme: light)');
  const apply = () => {
    const theme = forced === 'light' || forced === 'dark' ? forced : mq.matches ? 'light' : 'dark';
    root.dataset.theme = theme;
    root.dataset.graylingTheme = theme;
  };
  apply();
  mq.addEventListener('change', apply);
}

/** How wide the window is in text sizes: what the layout follows (so that a larger text makes the narrow layout come sooner). */
function watchLayout() {
  const root = document.documentElement;
  const apply = () => {
    const em = root.clientWidth / parseFloat(getComputedStyle(root).fontSize);
    root.toggleAttribute('data-narrow', em < 44);
    root.toggleAttribute('data-tiny', em < 34);
  };
  apply();
  new ResizeObserver(apply).observe(root);
}

/** A page that cannot be drawn says so (an error before anything shows would leave the window blank). */
function showFailure() {
  const say = (m: string) => {
    const root = document.getElementById('app');
    if (root && !root.hasChildNodes()) root.textContent = `${t('Grayling could not draw this window.')} ${m}`;
  };
  window.addEventListener('error', (e) => say(String(e.message)));
  window.addEventListener('unhandledrejection', (e) => say(String((e.reason as Error)?.message ?? e.reason)));
}

async function boot() {
  showFailure();
  const params = new URLSearchParams(location.search);
  watchTheme(params);
  const scale0 = Number(params.get('scale'));
  if (!inTauri() && scale0 > 0) document.documentElement.style.setProperty('--text-scale', String(scale0));
  watchLayout();

  const root = document.getElementById('app')!;
  try {
    await connect();
    if (!inTauri() && !params.get('mock')) {
      /* the browser with no mock named: the ready one */
    }
    await ipc.appState();
  } catch {
    // Nothing answers: say so in plain words, in the system's language.
    setLanguage('');
    root.textContent = t('Grayling could not reach its own program. Close this window and open it again.');
    return;
  }
  const lang = params.get('lang');
  effect(() => {
    const s = appState.value;
    setLanguage(lang ?? s?.settings.language ?? '');
  });
  effect(() => {
    document.documentElement.lang = language.value;
    document.documentElement.dir = direction.value;
  });
  const kind = await windowKind(params);
  if (params.get('page')) showPage(params.get('page')!);
  await listenAll(showPage);
  document.title = kind === 'welcome' ? t('Welcome to Grayling') : t('Grayling settings');
  effect(() => {
    document.title = kind === 'welcome' ? t('Welcome to Grayling') : t('Grayling settings');
  });
  render(<App kind={kind} />, root);
  document.documentElement.dataset.ready = '1';
}

void boot();

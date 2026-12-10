// Every command and event of docs/desktop-ui.md, typed, over Tauri's own invoke and listen. Outside the app (a browser, a test) the same
// calls go to a mock of the whole contract (`?mock=<scenario>`, see mock.ts).
import { signal } from '@preact/signals';
import type { AppState, BagPage, DesktopSettings, HostSettings, LearnAction, PageId, Program, SuggestRequest, SuggestResponse } from './types';

/** What a transport is: Tauri's, or the mock's. */
export interface Backend {
  invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown>;
  listen(event: string, cb: (payload: unknown) => void): Promise<() => void>;
}

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
    __TAURI__?: unknown;
  }
}

export const inTauri = () => typeof window !== 'undefined' && !!(window.__TAURI_INTERNALS__ || window.__TAURI__);

/** The state as last told: by the answer of a command, or by the `state` event. */
export const appState = signal<AppState | null>(null);
/** The last error of a command, shown once (see Toasts). */
export const lastError = signal<{ text: string; at: number } | null>(null);

let backend: Backend | null = null;

async function tauriBackend(): Promise<Backend> {
  const [{ invoke }, { listen }] = await Promise.all([import('@tauri-apps/api/core'), import('@tauri-apps/api/event')]);
  return {
    invoke: (cmd, args) => invoke(cmd, args),
    listen: async (event, cb) => {
      const un = await listen(event, (e) => cb(e.payload));
      return un;
    },
  };
}

/** Pick the transport once: Tauri's when this is the app, else the mock named in the address. */
export async function connect(): Promise<Backend> {
  if (backend) return backend;
  if (inTauri()) backend = await tauriBackend();
  else {
    const { mockBackend } = await import('./mock');
    backend = mockBackend(new URLSearchParams(location.search).get('mock') ?? 'ready');
  }
  return backend;
}

/** For tests: use this transport. */
export function useBackend(b: Backend) {
  backend = b;
}

function messageOf(e: unknown): string {
  if (typeof e === 'string') return e;
  if (e && typeof e === 'object' && 'message' in e) return String((e as { message: unknown }).message);
  return String(e);
}

async function call<T>(cmd: string, args?: Record<string, unknown>, quiet = false): Promise<T> {
  const b = await connect();
  try {
    return (await b.invoke(cmd, args)) as T;
  } catch (e) {
    if (!quiet) lastError.value = { text: messageOf(e), at: Date.now() };
    throw e;
  }
}

/** A command that answers the new state: it is kept. */
async function act(cmd: string, args?: Record<string, unknown>): Promise<AppState> {
  const s = await call<AppState>(cmd, args);
  if (s && typeof s === 'object' && 'settings' in s) appState.value = s;
  return s;
}

export const ipc = {
  appState: () => act('app_state'),
  setSettings: (patch: Partial<DesktopSettings>) => act('set_settings', { patch }),
  setHostSettings: (patch: Partial<HostSettings>) => act('set_host_settings', { patch }),
  /** 0 goes on, -1 until turned on again. */
  pause: (minutes: number) => act('pause', { minutes }),
  askPermission: () => act('ask_permission'),
  openPermissionSettings: () => act('open_permission_settings'),
  setUpInputSource: (remove = false) => act('set_up_input_source', { remove }),
  setUpModels: (smallOnly: boolean) => act('set_up_models', { small_only: smallOnly }),
  bagList: (a: { query?: string; month?: string; offset: number; limit: number }) => call<BagPage>('bag_list', a),
  bagDelete: (a: { ids?: string[]; month?: string; all?: boolean }) => act('bag_delete', a),
  learn: (action: LearnAction) => act('learn', { action }),
  forgetKept: () => act('forget_kept'),
  resetCounts: () => act('reset_counts'),
  /** Forgets the failures the engine is waiting out and starts again now; a download goes on from where it stopped. */
  retry: () => act('retry'),
  /** Opens the folder where the language model's file is kept (it is made when it is not there). */
  openModelsFolder: () => call<void>('open_models_folder'),
  setAutostart: (on: boolean) => act('set_autostart', { on }),
  /** Turns macOS' own grey words (inline predictive text) on or off. */
  setSystemPredictions: (on: boolean) => act('set_system_predictions', { on }),
  programs: () => call<Program[]>('programs'),
  pickProgram: () => call<{ id: string; name: string } | null>('pick_program'),
  checkUpdate: () => act('check_update'),
  installUpdate: () => act('install_update'),
  /** General showed what the update did ("Updated to …"): it is not shown again. */
  updatedSeen: () => act('updated_seen'),
  openUrl: (url: string) => call<void>('open_url', { url }),
  finishWelcome: () => act('finish_welcome'),
  quit: () => call<void>('quit'),
  /** The try-it box: the JSON of grayling/web's `send`. null: nothing to show. A failure is not shown to the person: the box just has no word. */
  trySuggest(request: SuggestRequest) {
    return call<SuggestResponse | null>('try_suggest', { request }, true);
  },
};

export const EVENT_STATE = 'state';
export const EVENT_SHOW = 'show';

/** Listen to `state` (kept in `appState`) and `show` (a page asked for by the tray). Returns what stops both. */
export async function listenAll(onShow: (page: PageId) => void): Promise<() => void> {
  const b = await connect();
  const a = await b.listen(EVENT_STATE, (p) => {
    if (p && typeof p === 'object') appState.value = p as AppState;
  });
  const c = await b.listen(EVENT_SHOW, (p) => {
    const page = (p as { page?: string } | null)?.page;
    if (page) onShow(page as PageId);
  });
  return () => (a(), c());
}

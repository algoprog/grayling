import { beforeEach, describe, expect, it } from 'vitest';
import { appState, ipc, lastError, listenAll, useBackend } from '../src/ipc';
import { mockBackend } from '../src/mock';

beforeEach(() => {
  appState.value = null;
  lastError.value = null;
  useBackend(mockBackend('ready', ''));
});

describe('ipc', () => {
  it('keeps the state that a command answers', async () => {
    await ipc.appState();
    expect(appState.value?.settings.enabled).toBe(true);
    const s = await ipc.setSettings({ enabled: false });
    expect(s.settings.enabled).toBe(false);
    expect(appState.value?.settings.enabled).toBe(false);
  });
  it('keeps the state of the event', async () => {
    await ipc.appState();
    const shown: string[] = [];
    const stop = await listenAll((p) => shown.push(p));
    await ipc.pause(-1);
    await new Promise((r) => setTimeout(r, 80));
    expect(appState.value?.settings.paused_until).toBe(9_007_199_254_740_991);
    (globalThis as any).__graylingMock.emit('show', { page: 'learning' });
    expect(shown).toEqual(['learning']);
    stop();
  });
  it('says what went wrong, once', async () => {
    await expect(ipc.programs.call(null)).resolves.toBeInstanceOf(Array);
    useBackend({ invoke: async () => Promise.reject(new Error('the engine said no')), listen: async () => () => {} });
    await expect(ipc.setSettings({})).rejects.toThrow();
    expect(lastError.value?.text).toBe('the engine said no');
  });
  it('asks the try-it box without telling the person when it fails', async () => {
    useBackend({ invoke: async () => Promise.reject('no engine'), listen: async () => () => {} });
    await expect(ipc.trySuggest({ surface: 'text', text: 'mu' })).rejects.toBeDefined();
    expect(lastError.value).toBeNull();
  });
  it('sends the arguments of the contract', async () => {
    const calls: [string, unknown][] = [];
    useBackend({ invoke: async (c, a) => (calls.push([c, a]), c === 'programs' ? [] : { settings: {} }), listen: async () => () => {} });
    await ipc.setSettings({ learn: false });
    await ipc.setHostSettings({ llm: 'off' });
    await ipc.pause(60);
    await ipc.setUpModels(true);
    await ipc.setUpInputSource(true);
    await ipc.bagList({ query: 'a', month: '2026-11', offset: 0, limit: 5 }).catch(() => {});
    await ipc.bagDelete({ all: true });
    await ipc.learn('now');
    await ipc.setAutostart(false);
    await ipc.openUrl('https://github.com/algoprog/grayling').catch(() => {});
    await ipc.trySuggest({ surface: 'text', text: 'x' }).catch(() => {});
    expect(calls).toEqual([
      ['set_settings', { patch: { learn: false } }],
      ['set_host_settings', { patch: { llm: 'off' } }],
      ['pause', { minutes: 60 }],
      ['set_up_models', { small_only: true }],
      ['set_up_input_source', { remove: true }],
      ['bag_list', { query: 'a', month: '2026-11', offset: 0, limit: 5 }],
      ['bag_delete', { all: true }],
      ['learn', { action: 'now' }],
      ['set_autostart', { on: false }],
      ['open_url', { url: 'https://github.com/algoprog/grayling' }],
      ['try_suggest', { request: { surface: 'text', text: 'x' } }],
    ]);
  });
});

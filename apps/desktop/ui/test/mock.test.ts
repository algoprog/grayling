import { afterEach, describe, expect, it } from 'vitest';
import { SCENARIOS, makeBag, mockBackend, scenarioState, trySuggestion } from '../src/mock';
import type { AppState, Program } from '../src/types';

const ask = (b: ReturnType<typeof mockBackend>, cmd: string, args?: Record<string, unknown>) => b.invoke(cmd, args) as Promise<any>;

afterEach(() => {
  delete (globalThis as any).__graylingMock;
});

describe('the mock of the contract', () => {
  it('has every scenario the brief names', () => {
    for (const s of ['first-mac', 'first-windows', 'first-linux', 'setting-up', 'ready', 'paused', 'learning', 'failed', 'host-gone', 'no-llm', 'bag', 'update']) expect(SCENARIOS).toContain(s);
  });
  it('tells a whole AppState in each', () => {
    for (const s of SCENARIOS) {
      const { state } = scenarioState(s);
      expect(state.settings.precision).toBeGreaterThan(0);
      expect(['macos', 'windows', 'linux']).toContain(state.platform);
      expect(state.bag.months.reduce((a, m) => a + m.sentences, 0)).toBe(state.bag.sentences);
    }
    expect(scenarioState('first-mac').state.permission).toEqual({ needed: true, granted: false });
    expect(scenarioState('first-windows').state.platform).toBe('windows');
    expect(scenarioState('first-windows').state.permission.needed).toBe(false);
    expect(scenarioState('first-linux').state.input).toMatchObject({ needed: true, installed: false });
    expect(scenarioState('setting-up').state.host.status?.setup).toEqual({ what: 'small', done: 132_000_000, total: 329_000_000 });
    expect(scenarioState('learning').state.host.status?.training?.progress).toEqual({ done: 3, total: 10 });
    expect(scenarioState('bag').state.bag.sentences).toBe(1240);
    expect(scenarioState('update').state.update?.version).toBe('0.2.0');
    expect(scenarioState('updated').state.updated?.version).toBe('0.2.0');
    expect(scenarioState('ready').state.updated ?? null).toBeNull();
    expect(scenarioState('host-gone').state.host.connected).toBe(false);
    expect(scenarioState('no-llm').state.host.status?.llm?.state).toBe('memory');
    expect(scenarioState('paused').state.settings.paused_until).toBeGreaterThan(Date.now());
    expect(scenarioState('failed').state.host.status?.state).toBe('failed');
    expect(scenarioState('screen-reader').state.screen_reader).toEqual({ running: true, quiet: true });
    expect(scenarioState('ready').state.screen_reader).toEqual({ running: false, quiet: false });
    expect(scenarioState('ready').state.settings.with_screen_reader).toBe(false);
    expect(scenarioState('ready').state.settings.text_around).toBe(true);
  });
  it('answers every command of docs/desktop-ui.md', async () => {
    const b = mockBackend('ready', '');
    const state: AppState = await ask(b, 'app_state');
    expect(state.version).toBe('0.1.0');
    expect((await ask(b, 'set_settings', { patch: { precision: 0.4 } })).settings.precision).toBe(0.4);
    expect((await ask(b, 'set_host_settings', { patch: { llm: 'off' } })).host.settings.llm).toBe('off');
    expect((await ask(b, 'set_settings', { patch: { text_around: false } })).settings.text_around).toBe(false);
    expect((await ask(b, 'set_settings', { patch: { text_around: true } })).settings.text_around).toBe(true);
    // The sentences come with the text they answered, which a search finds, and a deletion takes with the sentence.
    const kept = await ask(mockBackend('bag', ''), 'bag_list', { query: '', month: '', offset: 0, limit: 500 });
    expect(kept.items.filter((i: any) => i.around).length).toBeGreaterThan(kept.items.length / 2);
    expect(kept.items.some((i: any) => !i.around)).toBe(true);
    // A screen reader is quiet exactly while it runs and `with_screen_reader` is off.
    const sr = mockBackend('screen-reader', '');
    expect((await ask(sr, 'app_state')).screen_reader).toEqual({ running: true, quiet: true });
    expect((await ask(sr, 'set_settings', { patch: { with_screen_reader: true } })).screen_reader).toEqual({ running: true, quiet: false });
    expect((await ask(sr, 'set_settings', { patch: { with_screen_reader: false } })).screen_reader).toEqual({ running: true, quiet: true });
    expect((await ask(b, 'pause', { minutes: -1 })).settings.paused_until).toBe(9_007_199_254_740_991);
    const tomorrow = (await ask(b, 'pause', { minutes: -2 })).settings.paused_until;
    expect(tomorrow).toBeGreaterThan(Date.now());
    expect(tomorrow).toBeLessThanOrEqual(Date.now() + 31 * 3600_000);
    expect((await ask(b, 'pause', { minutes: 0 })).settings.paused_until).toBe(0);
    expect((await ask(b, 'pause', { minutes: 60 })).settings.paused_until).toBeGreaterThan(Date.now());
    for (const c of ['ask_permission', 'open_permission_settings', 'set_up_input_source', 'set_up_models', 'forget_kept', 'reset_counts', 'check_update', 'install_update', 'updated_seen', 'finish_welcome']) {
      const s = await ask(b, c, c === 'set_up_models' ? { small_only: true } : {});
      expect(s.settings).toBeDefined();
    }
    expect((await ask(b, 'set_autostart', { on: false })).autostart).toBe(false);
    // macOS' own grey words: on until turned off; where there are none (null) nothing changes.
    expect(scenarioState('ready', 'macos').state.system_predictions).toBe(true);
    expect(scenarioState('first-mac').state.system_predictions).toBe(true);
    expect(scenarioState('ready', 'windows').state.system_predictions).toBeNull();
    expect(scenarioState('first-linux').state.system_predictions).toBeNull();
    const mac = mockBackend('ready', '');
    expect((await ask(mac, 'set_system_predictions', { on: false })).system_predictions).toBe(false);
    expect((await ask(mac, 'set_system_predictions', { on: true })).system_predictions).toBe(true);
    const win = mockBackend('ready', '?platform=windows');
    expect((await ask(win, 'set_system_predictions', { on: false })).system_predictions).toBeNull();
    expect((await ask(b, 'learn', { action: 'pause' })).host.status.training.state).toBe('paused');
    expect((await ask(b, 'learn', { action: 'stop' })).host.status.training.state).toBe('idle');
    expect((await ask(b, 'learn', { action: 'forget' })).host.status.model.kind).toBe('base');
    expect(await ask(b, 'open_url', { url: 'https://github.com/algoprog/grayling' })).toBeUndefined();
    expect(await ask(b, 'quit')).toBeUndefined();
    await expect(ask(b, 'no_such_command')).rejects.toThrow();
  });
  it('lists, searches and deletes the bag', async () => {
    const b = mockBackend('bag', '');
    const all = await ask(b, 'bag_list', { offset: 0, limit: 50 });
    expect(all.total).toBe(1240);
    expect(all.items).toHaveLength(50);
    const month = (await ask(b, 'app_state')).bag.months[0].month;
    const inMonth = await ask(b, 'bag_list', { month, offset: 0, limit: 5 });
    expect(inMonth.items.every((i: any) => i.month === month)).toBe(true);
    const found = await ask(b, 'bag_list', { query: 'COFFEE', offset: 0, limit: 5 });
    expect(found.total).toBeGreaterThan(0);
    expect(found.items.every((i: any) => /coffee/i.test(i.text))).toBe(true);
    let s = await ask(b, 'bag_delete', { ids: [all.items[0].id] });
    expect(s.bag.sentences).toBe(1239);
    s = await ask(b, 'bag_delete', { month });
    expect(s.bag.months.find((m: any) => m.month === month)).toBeUndefined();
    s = await ask(b, 'bag_delete', { all: true });
    expect(s.bag).toMatchObject({ sentences: 0, months: [] });
  });
  it('lists programs by platform, and follows left_out and let_in', async () => {
    const b = mockBackend('ready', '');
    let list: Program[] = await ask(b, 'programs');
    expect(list.find((p) => p.name === 'Terminal')).toMatchObject({ state: 'off', why: 'terminal' });
    expect(list.find((p) => p.name === '1Password')?.state).toBe('never');
    await ask(b, 'set_settings', { patch: { let_in: ['com.apple.Terminal'] } });
    list = await ask(b, 'programs');
    expect(list.find((p) => p.name === 'Terminal')?.state).toBe('on');
    await ask(b, 'set_settings', { patch: { left_out: ['com.apple.Safari'] } });
    expect((await ask(b, 'programs')).find((p: Program) => p.name === 'Safari')).toMatchObject({ state: 'off', why: 'left_out' });
    const picked = await ask(b, 'pick_program');
    expect(picked).toMatchObject({ name: expect.any(String) });
    const win = mockBackend('ready', '?platform=windows');
    expect((await ask(win, 'programs')).some((p: Program) => p.name === 'Notepad')).toBe(true);
  });
  it('tells state events and the tray’s show', async () => {
    const b = mockBackend('ready', '');
    const seen: unknown[] = [];
    await b.listen('state', (p) => seen.push(p));
    const shows: unknown[] = [];
    await b.listen('show', (p) => shows.push(p));
    await ask(b, 'set_settings', { patch: { enabled: false } });
    await new Promise((r) => setTimeout(r, 80));
    expect(seen.length).toBeGreaterThan(0);
    expect((seen.at(-1) as AppState).settings.enabled).toBe(false);
    (globalThis as any).__graylingMock.emit('show', { page: 'about' });
    expect(shows).toEqual([{ page: 'about' }]);
  });
  it('moves set-up and learning on only when asked to', async () => {
    const b = mockBackend('first-windows', '');
    const s = await ask(b, 'set_up_models', { small_only: false });
    expect(s.host.status.state).toBe('setting-up');
    expect(s.host.status.setup).toMatchObject({ what: 'small', total: 329_000_000 });
    expect(s.host.status.setup.done).toBeLessThan(33_000_000);
  });
  it('makes a bag that adds up', () => {
    const bag = makeBag(1240);
    expect(bag).toHaveLength(1240);
    expect(new Set(bag.map((b) => b.id)).size).toBe(1240);
  });
});

describe('the try-it box in the mock: a few words', () => {
  const req = (text: string, after = '') => ({ surface: 'text' as const, text, after: after || undefined });
  it('finishes a word, and offers the next', () => {
    const r = trySuggestion(req('Thank you very mu'));
    expect(r).toMatchObject({ word: 'ch', next: ' for', show: true });
    expect(trySuggestion(req('He said tha'))?.word).toBe('nk');
  });
  it('fixes a word typed wrong', () => {
    const r = trySuggestion(req('I will definately '));
    expect(r?.fix).toMatchObject({ typed: 'definately', word: 'definitely', back: 11 });
    expect(trySuggestion(req('I will definately'))?.fix?.back).toBe(10);
  });
  it('suggests inside a text', () => {
    expect(trySuggestion(req('I would like to ', ' you tomorrow.'))?.word).toBe('see');
  });
  it('has nothing for what it does not know', () => {
    expect(trySuggestion(req('qzx'))).toBeNull();
    expect(trySuggestion(req(''))).toBeNull();
  });
});

import { describe, expect, it } from 'vitest';
import { chordLabel, chordOfEvent, chordProblem, improveDefault, PAUSE, PAUSED_FOR_EVER, PRECISION, RateMeter, acceptLabel, activityOf, isPaused, pausedForEver, programPatch, isPeriod, periodCounts, periodShown, periodsOf, sureness, todayNumbers, toneOf, trainingEta, welcomeSteps } from '../src/logic';
import { scenarioState } from '../src/mock';

const NOW = Date.UTC(2026, 10, 29, 12, 0, 0);

describe('how sure', () => {
  it('maps the three choices to the precisions the engine has thresholds for, and back', () => {
    expect(PRECISION).toEqual({ more: 0.2, balanced: 0.4, surer: 0.5 });
    for (const k of ['more', 'balanced', 'surer'] as const) expect(sureness(PRECISION[k])).toBe(k);
    expect(sureness(0.2)).toBe('more');
    expect(sureness(0.6)).toBe('surer');
    expect(sureness(0.35)).toBe('balanced');
  });
});

describe('pausing', () => {
  it('knows when it is paused', () => {
    expect(isPaused({ paused_until: 0 }, NOW)).toBe(false);
    expect(isPaused({ paused_until: -1 }, NOW)).toBe(true);
    expect(isPaused({ paused_until: NOW + 1000 }, NOW)).toBe(true);
    expect(isPaused({ paused_until: NOW - 1000 }, NOW)).toBe(false);
  });
  it('knows a pause with no end: the command says -1, the app writes a very large number', () => {
    expect(pausedForEver(-1)).toBe(true);
    expect(pausedForEver(PAUSED_FOR_EVER)).toBe(true);
    expect(pausedForEver(NOW + 3600_000)).toBe(false);
    expect(isPaused({ paused_until: PAUSED_FOR_EVER }, NOW)).toBe(true);
  });
  it('tells the app an hour, until tomorrow (the app knows when: 6 in the morning, as the tray does) and for ever', () => {
    expect(PAUSE).toEqual({ hour: 60, tomorrow: -2, forever: -1 });
  });
});

describe('today', () => {
  it('adds words taken, keystrokes saved and the share right', () => {
    const t = todayNumbers({ shown: 200, taken: 60, typed_through: 20, saved: 900, mid_shown: 20, mid_taken: 4, mid_through: 2, mid_saved: 30, fix_shown: 10, fix_taken: 4 });
    expect(t.taken).toBe(68);
    expect(t.saved).toBe(930);
    expect(t.right).toBeCloseTo((60 + 20 + 4 + 2 + 4) / 230, 5);
  });
  it('says nothing about the share before enough was shown', () => {
    expect(todayNumbers({ shown: 3, taken: 3 }).right).toBeNull();
    expect(todayNumbers(undefined)).toEqual({ taken: 0, saved: 0, right: null });
  });
});

describe('the periods of the numbers', () => {
  const c = (shown: number) => ({ shown });
  const full = { since: 5, total: c(5), today: c(1), week: c(2), month: c(3), year: c(4) };
  it('take each period from its own counts, and All time from the total', () => {
    expect(['today', 'week', 'month', 'year', 'all'].map((p) => periodCounts(full, p as never)?.shown)).toEqual([1, 2, 3, 4, 5]);
    expect(periodCounts(undefined, 'today')).toBeUndefined();
  });
  it('knows a saved choice, and nothing else', () => {
    expect(['today', 'week', 'month', 'year', 'all'].every(isPeriod)).toBe(true);
    expect([isPeriod('decade'), isPeriod(null), isPeriod(7)]).toEqual([false, false, false]);
  });
  it('offers only the periods a host older than month and year has, and falls back to Today for a period it lacks', () => {
    const old = { total: c(5), today: c(1), week: c(2) };
    expect(periodsOf(full)).toEqual(['today', 'week', 'month', 'year', 'all']);
    expect(periodsOf(old)).toEqual(['today', 'week', 'all']);
    expect(periodsOf(undefined)).toEqual(['today', 'week', 'month', 'year', 'all']); // no host: all of them, with zeros
    expect(periodShown('year', full)).toBe('year');
    expect(periodShown('year', old)).toBe('today');
    expect(periodShown('all', old)).toBe('all');
  });
});

describe('time left', () => {
  it('is known only after a minute of work and some progress', () => {
    const base = { state: 'running' as const, progress: { done: 3, total: 10 } };
    expect(trainingEta({ ...base, started_at: NOW - 30_000 }, NOW)).toBeUndefined();
    expect(trainingEta({ ...base, progress: { done: 0, total: 10 }, started_at: NOW - 600_000 }, NOW)).toBeUndefined();
    expect(trainingEta({ ...base, started_at: NOW - 14 * 60_000 }, NOW)).toBeCloseTo(((14 * 60) * 7) / 3, 0);
    expect(trainingEta({ state: 'paused', progress: { done: 3, total: 10 }, started_at: NOW - 600_000 }, NOW)).toBeUndefined();
    expect(trainingEta(undefined, NOW)).toBeUndefined();
  });
});

describe('what it is doing, in every scenario', () => {
  const kind = (name: string, platform?: string) => activityOf(scenarioState(name, platform).state, Date.now()).kind;
  it('says it plainly', () => {
    expect(kind('ready')).toBe('ready');
    expect(kind('paused')).toBe('paused');
    expect(kind('setting-up')).toBe('setting-up');
    expect(kind('learning')).toBe('learning');
    expect(kind('failed')).toBe('failed');
    expect(kind('host-gone')).toBe('host-gone');
    expect(kind('first-mac')).toBe('permission');
    expect(kind('first-linux')).toBe('input');
    expect(kind('first-windows')).toBe('waiting');
    expect(kind('no-llm')).toBe('ready');
    expect(kind('screen-reader')).toBe('quiet');
  });
  it('is quiet while a screen reader runs and the setting is off, and as usual with it on; a pause or the off switch come first', () => {
    const s = scenarioState('screen-reader').state;
    expect(activityOf(s).kind).toBe('quiet');
    expect(toneOf(activityOf(s))).toBe('quiet');
    expect(activityOf({ ...s, screen_reader: { running: true, quiet: false } }).kind).toBe('ready');
    expect(activityOf({ ...s, screen_reader: { running: false, quiet: false } }).kind).toBe('ready');
    expect(activityOf({ ...s, settings: { ...s.settings, enabled: false } }).kind).toBe('off');
    expect(activityOf({ ...s, settings: { ...s.settings, paused_until: Date.now() + 60_000 } }).kind).toBe('paused');
  });
  it('has a bar for set-up and learning, with the time left only where it is given', () => {
    const up = activityOf(scenarioState('setting-up').state, Date.now(), { setupEta: 420 });
    expect(up.progress).toBeCloseTo(132 / 329, 3);
    expect(up).toMatchObject({ what: 'small', done: 132_000_000, total: 329_000_000, eta: 420 });
    expect(activityOf(scenarioState('setting-up').state).eta).toBeUndefined(); // no pace seen yet
    const learn = activityOf(scenarioState('learning').state);
    expect(learn.progress).toBeCloseTo(0.3);
    expect(learn.eta).toBeGreaterThan(0);
    const s = scenarioState('setting-up').state;
    s.host.status!.setup = undefined; // the host gave no numbers
    const unknown = activityOf(s);
    expect(unknown.progress).toBeNull();
    expect(unknown.eta).toBeUndefined();
  });
  it('picks a tone', () => {
    expect(toneOf({ kind: 'ready' })).toBe('on');
    expect(toneOf({ kind: 'failed' })).toBe('bad');
    expect(toneOf({ kind: 'permission' })).toBe('warn');
    expect(toneOf({ kind: 'paused' })).toBe('quiet');
  });
});

describe('the pace of a download', () => {
  it('says the time left only after 8 seconds of the same download, and forgets when it starts again', () => {
    const m = new RateMeter();
    expect(m.sample('small', 0, 1000, 0)).toBeUndefined();
    expect(m.sample('small', 100, 1000, 4000)).toBeUndefined(); // too soon
    expect(m.sample('small', 200, 1000, 8000)).toBe(32); // 800 left at 25 a second
    expect(m.sample('small', 0, 1000, 9000)).toBeUndefined(); // started again
    expect(m.sample('llm', 500, 1000, 20000)).toBeUndefined(); // another file
    expect(m.sample('llm', 500, 1000, 30000)).toBeUndefined(); // no progress: no pace
    expect(m.sample('llm', 1000, 1000, 40000)).toBeUndefined(); // nothing left
  });
});

describe('programs', () => {
  it('leaves out and lets in', () => {
    const s = { left_out: ['a'], let_in: ['b'] };
    expect(programPatch(s, 'c', false)).toEqual({ left_out: ['a', 'c'], let_in: ['b'] });
    expect(programPatch(s, 'a', true)).toEqual({ left_out: [], let_in: ['b', 'a'] });
    expect(programPatch(s, 'b', false)).toEqual({ left_out: ['a', 'b'], let_in: [] });
    expect(programPatch({ left_out: [], let_in: ['x'] }, 'x', true).let_in).toEqual(['x']);
  });
});

describe('keys and steps', () => {
  it('names the key', () => {
    expect(acceptLabel('tab', 'linux')).toBe('Tab');
    expect(acceptLabel('right', 'macos')).toBe('→');
    expect(acceptLabel('ctrl+space', 'windows')).toBe('Ctrl+Space');
    expect(acceptLabel('ctrl+space', 'macos')).toBe('⌃ Space');
  });
  it('has the third step only where the system asks for something', () => {
    expect(welcomeSteps(scenarioState('first-mac').state)).toEqual(['hello', 'words', 'allow', 'ready']);
    expect(welcomeSteps(scenarioState('first-linux').state)).toEqual(['hello', 'words', 'allow', 'ready']);
    expect(welcomeSteps(scenarioState('first-windows').state)).toEqual(['hello', 'words', 'ready']);
  });
});

describe('the shortcut of Improve', () => {
  it('has the default the app has, and reads it as keys the person knows', () => {
    expect(improveDefault('macos')).toBe('ctrl+shift+meta+g');
    expect(improveDefault('windows')).toBe('shift+meta+g');
    expect(improveDefault('linux')).toBe('shift+meta+g');
    expect(chordLabel('ctrl+shift+meta+g', 'macos')).toBe('⌃⇧⌘G');
    expect(chordLabel('shift+meta+g', 'windows')).toBe('Shift+Win+G');
    expect(chordLabel('shift+meta+g', 'linux')).toBe('Shift+Super+G');
    expect(chordLabel('ctrl+f9', 'windows')).toBe('Ctrl+F9');
    expect(chordLabel('ctrl+space', 'macos')).toBe('⌃ Space');
  });
  it('names a key press by the position of the key, and ignores a modifier alone', () => {
    const e = (code: string, o: Partial<{ ctrlKey: boolean; altKey: boolean; shiftKey: boolean; metaKey: boolean }> = {}) => ({ code, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...o });
    expect(chordOfEvent(e('KeyG', { ctrlKey: true, shiftKey: true, metaKey: true }))).toBe('ctrl+shift+meta+g');
    expect(chordOfEvent(e('Digit7', { ctrlKey: true }))).toBe('ctrl+7');
    expect(chordOfEvent(e('F12', { metaKey: true }))).toBe('meta+f12');
    expect(chordOfEvent(e('Space', { ctrlKey: true }))).toBe('ctrl+space');
    expect(chordOfEvent(e('ShiftLeft', { shiftKey: true }))).toBeUndefined();
    expect(chordOfEvent(e('Enter', { ctrlKey: true }))).toBeUndefined();
    expect(chordOfEvent(e('F13', { ctrlKey: true }))).toBeUndefined();
  });
  it('refuses what the app refuses', () => {
    expect(chordProblem('g')).toBe('needs-ctrl-or-meta');
    expect(chordProblem('shift+g')).toBe('needs-ctrl-or-meta');
    expect(chordProblem('alt+g')).toBe('needs-ctrl-or-meta');
    expect(chordProblem('ctrl+alt+g')).toBe('altgr');
    expect(chordProblem('ctrl+alt+meta+g')).toBeUndefined();
    expect(chordProblem('ctrl+g')).toBeUndefined();
    expect(chordProblem('shift+meta+g')).toBeUndefined();
  });
});

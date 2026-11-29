import { describe, expect, it } from 'vitest';
import { PRECISION, acceptLabel, activityOf, isPaused, pauseMinutes, programPatch, sureness, todayNumbers, toneOf, trainingEta, welcomeSteps } from '../src/logic';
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
  it('gives minutes for an hour, until tomorrow, and for ever', () => {
    expect(pauseMinutes('hour')).toBe(60);
    expect(pauseMinutes('forever')).toBe(-1);
    const noon = new Date(2026, 10, 29, 12, 0, 0);
    expect(pauseMinutes('tomorrow', noon)).toBe(18 * 60); // to 6 the next morning
    const night = new Date(2026, 10, 29, 2, 0, 0);
    expect(pauseMinutes('tomorrow', night)).toBe(4 * 60); // 6 this morning
    const nearly = new Date(2026, 10, 29, 5, 30, 0);
    expect(pauseMinutes('tomorrow', nearly)).toBe(24 * 60 + 30); // too near: the 6 of the next morning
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
  });
  it('has a bar for set-up and learning, with the time left only where it is given', () => {
    const up = activityOf(scenarioState('setting-up').state);
    expect(up.progress).toBeCloseTo(0.4);
    expect(up.eta).toBe(420);
    const learn = activityOf(scenarioState('learning').state);
    expect(learn.progress).toBeCloseTo(0.3);
    expect(learn.eta).toBeGreaterThan(0);
    const s = scenarioState('setting-up').state;
    s.setup = null; // the host gave no numbers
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

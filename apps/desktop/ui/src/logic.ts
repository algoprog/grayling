// What the pages decide from the state: nothing here draws, so it is tested on its own.
import type { Accept, AppState, Counts, DesktopSettings, HostStatus, Platform, SetupWhat } from './types';

// ---- how sure a word must be before it shows

export type Sureness = 'more' | 'balanced' | 'surer';
/** The share of shown words meant to be right (docs/suggestions.md: 20%, the app's More; 40%; 50%). */
export const PRECISION: Record<Sureness, number> = { more: 0.2, balanced: 0.4, surer: 0.5 };

export function sureness(precision: number): Sureness {
  if (precision < 0.3) return 'more';
  if (precision < 0.45) return 'balanced';
  return 'surer';
}

// ---- pausing

/** `paused_until` of a pause with no end: the app writes a very large number (the contract's -1 is the command's). */
export const PAUSED_FOR_EVER = 9_007_199_254_740_991;
export const pausedForEver = (until: number) => until === -1 || until >= 8e15;

export const isPaused = (s: Pick<DesktopSettings, 'paused_until'>, now = Date.now()) => pausedForEver(s.paused_until) || s.paused_until > now;

/** What `pause({ minutes })` is told: an hour, until tomorrow morning (the app says when: 6 o'clock, as the tray does), and until turned on again. */
export const PAUSE = { hour: 60, tomorrow: -2, forever: -1 } as const;

// ---- the numbers of a period

export const PERIODS = ['today', 'week', 'month', 'year', 'all'] as const;
/** What the numbers on General are of: today, the last 7 days, the last 30, the last 12 months (365 days), or since the counts began. */
export type Period = (typeof PERIODS)[number];
export const isPeriod = (v: unknown): v is Period => (PERIODS as readonly unknown[]).includes(v);

type Usage = NonNullable<HostStatus['usage']>;
const FIELD = { today: 'today', week: 'week', month: 'month', year: 'year', all: 'total' } as const;

/** The counts of a period (`all` is the total). Undefined when the host did not send them. */
export const periodCounts = (u: Usage | undefined, p: Period): Counts | undefined => u?.[FIELD[p]];

/** The periods the host has the counts of: all of them, or those an older host sends (it leaves `month` and `year` out). */
export const periodsOf = (u: Usage | undefined): Period[] => (u ? PERIODS.filter((p) => periodCounts(u, p)) : [...PERIODS]);

/** The period to show: the one chosen, or Today when the host has no counts for it. */
export const periodShown = (chosen: Period, u: Usage | undefined): Period => (periodsOf(u).includes(chosen) ? chosen : 'today');

// ---- the numbers of a period (words taken, keystrokes saved, right of shown)

export interface Today {
  taken: number;
  saved: number;
  /** Right (taken, or typed through) of those shown, 0..1; null while too few were shown to say. */
  right: number | null;
}

const n = (x: number | undefined) => x ?? 0;

/** Words taken (a word, one inside a text, a fix), keystrokes saved, and how many of the words shown were right. */
export function todayNumbers(c: Counts | undefined): Today {
  if (!c) return { taken: 0, saved: 0, right: null };
  const shown = n(c.shown) + n(c.mid_shown) + n(c.fix_shown);
  const right = n(c.taken) + n(c.typed_through) + n(c.mid_taken) + n(c.mid_through) + n(c.fix_taken);
  return { taken: n(c.taken) + n(c.mid_taken) + n(c.fix_taken), saved: n(c.saved) + n(c.mid_saved), right: shown >= 5 ? Math.min(1, right / shown) : null };
}

// ---- what it is doing now

export type ActivityKind = 'host-gone' | 'permission' | 'input' | 'failed' | 'off' | 'paused' | 'quiet' | 'waiting' | 'setting-up' | 'starting' | 'learning' | 'learning-paused' | 'ready';
export interface Activity {
  kind: ActivityKind;
  /** 0..1, or null for work under way whose size is not known; undefined for no bar. */
  progress?: number | null;
  /** Seconds left, only where it is known. */
  eta?: number;
  /** For a learning or setting-up line: what is done and out of how many (for the words around the bar; bytes for a download). */
  done?: number;
  total?: number;
  /** Which download is under way (`setup` of the host's status). */
  what?: SetupWhat;
  label?: string;
  detail?: string;
  until?: number;
}

export function trainingEta(tr: HostStatus['training'] | undefined, now = Date.now()): number | undefined {
  const p = tr?.progress;
  if (!tr || tr.state !== 'running' || !p || !tr.started_at || p.done <= 0 || p.total <= p.done) return undefined;
  const elapsed = (now - tr.started_at) / 1000;
  // Under a minute of work or under 5% done is too little to say how long is left.
  if (elapsed < 60 || p.done / p.total < 0.05) return undefined;
  return (elapsed * (p.total - p.done)) / p.done;
}

/** `extra.setupEta`: the seconds left of the download, as the pages worked them out from its pace (see `RateMeter`): known only after a while. */
export function activityOf(s: AppState, now = Date.now(), extra: { setupEta?: number } = {}): Activity {
  const st = s.host.status;
  if (!s.host.connected) return { kind: 'host-gone', detail: s.host.error };
  if (s.permission.needed && !s.permission.granted) return { kind: 'permission' };
  if (s.input.needed && !(s.input.installed && s.input.active)) return { kind: 'input', detail: s.input.detail };
  if (st?.state === 'failed') return { kind: 'failed', detail: st.detail };
  if (!s.settings.enabled) return { kind: 'off' };
  if (isPaused(s.settings, now)) return { kind: 'paused', until: s.settings.paused_until };
  // A screen reader runs and the setting is off: as paused (nothing shown, nothing read, no key held).
  if (s.screen_reader?.quiet) return { kind: 'quiet' };
  if (st?.state === 'setting-up') {
    const u = st.setup;
    return {
      kind: 'setting-up',
      progress: u && u.total > 0 ? Math.min(1, u.done / u.total) : null,
      eta: u && u.total > 0 ? extra.setupEta : undefined,
      done: u?.done,
      total: u?.total,
      what: u?.what,
      detail: st.detail,
    };
  }
  if (st?.state === 'waiting') return { kind: 'waiting' };
  if (st?.state === 'starting') return { kind: 'starting' };
  const tr = st?.training;
  if (tr?.state === 'running') {
    const p = tr.progress;
    return { kind: 'learning', progress: p && p.total > 0 ? p.done / p.total : null, eta: trainingEta(tr, now), done: p?.done, total: p?.total, detail: tr.detail };
  }
  if (tr?.state === 'paused') return { kind: 'learning-paused', progress: tr.progress && tr.progress.total > 0 ? tr.progress.done / tr.progress.total : undefined };
  return { kind: 'ready' };
}

/** The tone of the dot beside the line. */
export function toneOf(a: Activity): 'on' | 'busy' | 'quiet' | 'warn' | 'bad' {
  switch (a.kind) {
    case 'ready':
      return 'on';
    case 'setting-up':
    case 'starting':
    case 'learning':
      return 'busy';
    case 'off':
    case 'paused':
    case 'quiet':
    case 'learning-paused':
    case 'waiting':
      return 'quiet';
    case 'permission':
    case 'input':
      return 'warn';
    default:
      return 'bad';
  }
}

// ---- the pace of a download

/**
 * Works out the time left of a download from how fast it went: it says nothing until it has seen at least 8 seconds and some progress of the
 * same download (the host tells no time left). Feed it every state; it forgets when the download changes or starts again.
 */
export class RateMeter {
  private key = '';
  private first: { at: number; done: number } | null = null;

  /** Seconds left, or undefined while it is not known. `key` names the download (which file). */
  sample(key: string, done: number, total: number, now: number): number | undefined {
    if (key !== this.key || !this.first || done < this.first.done) {
      this.key = key;
      this.first = { at: now, done };
      return undefined;
    }
    const secs = (now - this.first.at) / 1000;
    const bytes = done - this.first.done;
    if (secs < 8 || bytes <= 0 || total <= done) return undefined;
    return ((total - done) * secs) / bytes;
  }

  reset() {
    this.key = '';
    this.first = null;
  }
}

// ---- programs

/** The patch of `left_out` and `let_in` that switches a program on or off over the list that comes with the app. */
export function programPatch(s: Pick<DesktopSettings, 'left_out' | 'let_in'>, id: string, on: boolean): Pick<DesktopSettings, 'left_out' | 'let_in'> {
  const without = (list: string[]) => list.filter((x) => x !== id);
  return on ? { left_out: without(s.left_out), let_in: [...without(s.let_in), id] } : { left_out: [...without(s.left_out), id], let_in: without(s.let_in) };
}

// ---- keys

export function acceptLabel(a: Accept, platform: Platform): string {
  if (a === 'tab') return 'Tab';
  if (a === 'right') return '→';
  return platform === 'macos' ? '⌃ Space' : 'Ctrl+Space';
}

// ---- the shortcut of Improve

/** The shortcut a system has when the person chose none (the same as the app's: crates/grayling-app/src/chord.rs). */
export function improveDefault(platform: Platform): string {
  return platform === 'macos' ? 'ctrl+shift+meta+g' : 'shift+meta+g';
}

/** A shortcut as the person reads it: ⌃⇧⌘G on a Mac, Ctrl+Shift+Win+G on Windows, Ctrl+Shift+Super+G on Linux. */
export function chordLabel(chord: string, platform: Platform): string {
  const parts = chord.split('+');
  const key = parts[parts.length - 1] ?? '';
  const mods = new Set(parts.slice(0, -1));
  const k = key === 'space' ? 'Space' : key.toUpperCase();
  if (platform === 'macos') {
    return (mods.has('ctrl') ? '⌃' : '') + (mods.has('alt') ? '⌥' : '') + (mods.has('shift') ? '⇧' : '') + (mods.has('meta') ? '⌘' : '') + (key === 'space' ? ' Space' : k);
  }
  const names = [mods.has('ctrl') && 'Ctrl', mods.has('alt') && 'Alt', mods.has('shift') && 'Shift', mods.has('meta') && (platform === 'windows' ? 'Win' : 'Super')].filter(Boolean) as string[];
  return [...names, k].join('+');
}

/** Why a shortcut is not allowed (what the app refuses too), or undefined when it is fine. */
export function chordProblem(chord: string): 'needs-ctrl-or-meta' | 'altgr' | undefined {
  const parts = chord.split('+');
  const mods = new Set(parts.slice(0, -1));
  if (!mods.has('ctrl') && !mods.has('meta')) return 'needs-ctrl-or-meta';
  if (mods.has('ctrl') && mods.has('alt') && !mods.has('meta')) return 'altgr';
  return undefined;
}

/** The shortcut a key press names (`ctrl+shift+meta+g`), or undefined for a modifier alone or a key a shortcut cannot be (it is the position of the key that counts, not what a layout makes of it). */
export function chordOfEvent(e: { code: string; ctrlKey: boolean; altKey: boolean; shiftKey: boolean; metaKey: boolean }): string | undefined {
  let key: string | undefined;
  const letter = /^Key([A-Z])$/.exec(e.code);
  const digit = /^Digit([0-9])$/.exec(e.code);
  const fn = /^F([1-9]|1[0-2])$/.exec(e.code);
  if (letter) key = letter[1].toLowerCase();
  else if (digit) key = digit[1];
  else if (fn) key = 'f' + fn[1];
  else if (e.code === 'Space') key = 'space';
  if (!key) return undefined;
  return [e.ctrlKey && 'ctrl', e.altKey && 'alt', e.shiftKey && 'shift', e.metaKey && 'meta', key].filter(Boolean).join('+');
}

// ---- the welcome

export type WelcomeStep = 'hello' | 'words' | 'allow' | 'ready';
/** Which steps there are: the third only where the system asks for something. */
export function welcomeSteps(s: Pick<AppState, 'permission' | 'input'>): WelcomeStep[] {
  const steps: WelcomeStep[] = ['hello', 'words'];
  if (s.permission.needed || s.input.needed) steps.push('allow');
  steps.push('ready');
  return steps;
}

/** What is downloaded, in gigabytes (PRIVACY.md: about 0.3 GB, or 1.1 GB with the language model). */
export const DOWNLOAD_GB = { small: 0.3, full: 1.1 };

// ---- where the program is in a list of months

export function monthsDescending<T extends { month: string }>(months: T[]): T[] {
  return [...months].sort((a, b) => (a.month < b.month ? 1 : -1));
}

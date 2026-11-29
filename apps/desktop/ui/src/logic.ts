// What the pages decide from the state: nothing here draws, so it is tested on its own.
import type { Accept, AppState, Counts, DesktopSettings, HostStatus, Platform } from './types';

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

export const isPaused = (s: Pick<DesktopSettings, 'paused_until'>, now = Date.now()) => s.paused_until === -1 || s.paused_until > now;

/** Minutes for `pause({ minutes })`: an hour, until 6 in the morning, or -1 until it is turned on again. */
export function pauseMinutes(kind: 'hour' | 'tomorrow' | 'forever', now = new Date()): number {
  if (kind === 'hour') return 60;
  if (kind === 'forever') return -1;
  const end = new Date(now);
  end.setHours(6, 0, 0, 0);
  if (end.getTime() <= now.getTime() + 60 * 60000) end.setDate(end.getDate() + 1);
  return Math.max(1, Math.round((end.getTime() - now.getTime()) / 60000));
}

// ---- today's numbers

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

export type ActivityKind = 'host-gone' | 'permission' | 'input' | 'failed' | 'off' | 'paused' | 'waiting' | 'setting-up' | 'starting' | 'learning' | 'learning-paused' | 'ready';
export interface Activity {
  kind: ActivityKind;
  /** 0..1, or null for work under way whose size is not known; undefined for no bar. */
  progress?: number | null;
  /** Seconds left, only where it is known. */
  eta?: number;
  /** For a learning or setting-up line: what is done and out of how many (for the words around the bar). */
  done?: number;
  total?: number;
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

export function activityOf(s: AppState, now = Date.now()): Activity {
  const st = s.host.status;
  if (!s.host.connected) return { kind: 'host-gone', detail: s.host.error };
  if (s.permission.needed && !s.permission.granted) return { kind: 'permission' };
  if (s.input.needed && !(s.input.installed && s.input.active)) return { kind: 'input', detail: s.input.detail };
  if (st?.state === 'failed') return { kind: 'failed', detail: st.detail };
  if (!s.settings.enabled) return { kind: 'off' };
  if (isPaused(s.settings, now)) return { kind: 'paused', until: s.settings.paused_until };
  if (st?.state === 'setting-up') {
    const u = s.setup;
    return { kind: 'setting-up', progress: u && u.total > 0 ? Math.min(1, u.done / u.total) : null, eta: u?.eta_seconds, label: u?.label, detail: st.detail };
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

// ---- the welcome

export type WelcomeStep = 'hello' | 'words' | 'allow' | 'ready';
/** Which steps there are: the third only where the system asks for something. */
export function welcomeSteps(s: Pick<AppState, 'permission' | 'input'>): WelcomeStep[] {
  const steps: WelcomeStep[] = ['hello', 'words'];
  if (s.permission.needed || s.input.needed) steps.push('allow');
  steps.push('ready');
  return steps;
}

/** What is downloaded, in megabytes (PRIVACY.md: about 0.3 GB, or 1.1 GB with the language model). */
export const DOWNLOAD_GB = { small: 0.3, full: 1.1 };

// ---- where the program is in a list of months

export function monthsDescending<T extends { month: string }>(months: T[]): T[] {
  return [...months].sort((a, b) => (a.month < b.month ? 1 : -1));
}

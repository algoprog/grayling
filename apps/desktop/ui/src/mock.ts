// A mock of the whole contract (docs/desktop-ui.md), so that every screen can be seen and tested in a browser:
// `?mock=<scenario>` (and `&platform=macos|windows|linux`, `&live=1` to let set-up and learning move on their own).
import type { Backend } from './ipc';
import type { AppState, BagItem, DesktopSettings, HostSettings, HostStatus, Platform, Program, SuggestRequest, SuggestResponse } from './types';

export const SCENARIOS = [
  'first-mac', // first start on macOS, without the permission
  'first-windows',
  'first-linux', // without the input source
  'setting-up', // setting up at 40%
  'ready',
  'paused',
  'learning', // at 30%
  'failed',
  'host-gone',
  'no-llm', // no language model for lack of memory
  'llm-failed', // the language model's download failed
  'bag', // 1,240 sentences in the bag
  'update', // an update waiting
  'updated', // the app updated itself, and General has not said so yet
  'problem', // a hotkey another program holds
  'screen-reader', // a screen reader runs, and the setting is off: quiet
] as const;
export type Scenario = (typeof SCENARIOS)[number];

const DAY = 86400000;
const PAUSED_FOR_EVER = 9_007_199_254_740_991;

/** Until 6 in the morning, local time (the next one when it is less than an hour away): what the app's tray does too. Milliseconds since 1970. */
function tomorrowMs(now = new Date()): number {
  const six = new Date(now);
  six.setHours(6, 0, 0, 0);
  if (six.getTime() <= now.getTime() + 3600000) six.setDate(six.getDate() + 1);
  return six.getTime();
}

const defaults = (): DesktopSettings => ({
  enabled: true,
  paused_until: 0,
  precision: 0.2,
  next_word: true,
  mid_text: true,
  fix_typos: true,
  fix_sentences: false,
  improve_shortcut: '',
  space_after: true,
  learn: true,
  text_around: true,
  with_screen_reader: false,
  accept: 'tab',
  left_out: [],
  let_in: [],
  size: 1,
  opacity: 0.55,
  autostart: true,
  check_updates: true,
  language: '',
  welcomed: false,
});

const hostDefaults = (): HostSettings => ({ llm: 'auto', quant: 'q8', threads: 0, personalise: true, schedule: 'nightly', user_weight: 4, train_threads: 0, train_gpu: true, mirror: '' });

function bagMonths(total: number) {
  if (total === 0) return [];
  const names = ['2026-07', '2026-08', '2026-09', '2026-10', '2026-11'];
  const weights = [0.12, 0.18, 0.22, 0.26, 0.22];
  const counts = weights.map((w) => Math.round(total * w));
  counts[counts.length - 1] += total - counts.reduce((a, b) => a + b, 0);
  return names.map((month, i) => ({ month, sentences: counts[i] }));
}

/** The state of each scenario, as the app would tell it. */
export function scenarioState(name: string, platformParam?: string | null): { state: AppState; welcome: boolean } {
  const now = Date.now();
  const first = name.startsWith('first-');
  const platform: Platform = (first ? (name.slice(6) === 'mac' ? 'macos' : (name.slice(6) as Platform)) : (platformParam as Platform)) || 'macos';
  const status: HostStatus = {
    state: 'ready',
    llm: { state: 'ready', total_mb: 16384, free_mb: 8200, need_mb: 1100 },
    correct: { state: 'ready' },
    model: { kind: 'personal', trained_at: now - 9 * 3600000, tokens: 182000, languages: 193 },
    training: { state: 'idle', last_at: now - 9 * 3600000, next: now + 15 * 3600000, device: { kind: 'cpu', name: 'Apple M2' } },
    stats: { requests: 4210, p50_ms: 31, p90_ms: 118 },
    usage: {
      since: now - 400 * DAY,
      today: { shown: 214, taken: 61, typed_through: 24, wrong: 71, saved: 902, typed_chars: 2310, mid_shown: 18, mid_taken: 4, mid_through: 2, mid_wrong: 7, mid_saved: 31, fix_shown: 6, fix_taken: 4, fix_kept: 1 },
      week: { shown: 1390, taken: 402, typed_through: 150, wrong: 440, saved: 5980, typed_chars: 15200, mid_shown: 96, mid_taken: 21, mid_through: 9, mid_wrong: 30, mid_saved: 160, fix_shown: 41, fix_taken: 27, fix_kept: 8 },
      month: { shown: 5620, taken: 1510, typed_through: 590, wrong: 1800, saved: 22100, typed_chars: 61000, mid_shown: 410, mid_taken: 88, mid_through: 31, mid_wrong: 120, mid_saved: 640, fix_shown: 170, fix_taken: 112, fix_kept: 30 },
      year: { shown: 9120, taken: 2300, typed_through: 940, wrong: 2900, saved: 33800, typed_chars: 98000, mid_shown: 700, mid_taken: 150, mid_through: 60, mid_wrong: 210, mid_saved: 1100, fix_shown: 290, fix_taken: 190, fix_kept: 52 },
      total: { shown: 14400, taken: 3700, typed_through: 1500, wrong: 4600, saved: 52100, typed_chars: 151000, mid_shown: 1100, mid_taken: 240, mid_through: 95, mid_wrong: 330, mid_saved: 1700, fix_shown: 450, fix_taken: 300, fix_kept: 80 },
    },
    kept: 7,
    memory: { host_mb: 168, llm_mb: 940 },
    engine: '0.1.0',
  };
  const state: AppState = {
    version: '0.1.0',
    engine: '0.1.0',
    platform,
    settings: { ...defaults(), welcomed: !first },
    host: { connected: true, settings: hostDefaults(), status },
    permission: { needed: platform === 'macos', granted: true },
    input: { needed: platform === 'linux', installed: true, active: true },
    bag: { sentences: 312, months: bagMonths(312), key: platform === 'linux' ? 'file' : 'keychain' },
    problems: [],
    update: null,
    autostart: true,
    update_by: 'app',
    screen_reader: { running: false, quiet: false },
    // macOS (14 and later) shows grey words of its own unless they were turned off; elsewhere there are none to turn off.
    system_predictions: platform === 'macos' ? true : null,
  };
  switch (name) {
    case 'first-mac':
      state.permission.granted = false;
      status.state = 'waiting';
      status.training = { state: 'idle' };
      status.stats = undefined;
      status.usage = undefined;
      state.bag = { sentences: 0, months: [], key: 'keychain' };
      status.memory = undefined;
      break;
    case 'first-windows':
    case 'first-linux':
      status.state = 'waiting';
      status.training = { state: 'idle' };
      status.stats = undefined;
      status.usage = undefined;
      state.bag = { sentences: 0, months: [], key: name === 'first-linux' ? 'file' : 'keychain' };
      status.memory = undefined;
      if (name === 'first-linux') state.input = { needed: true, installed: false, active: false, detail: 'The input source is not set up yet.' };
      break;
    case 'setting-up':
      status.state = 'setting-up';
      status.detail = 'Downloading the small model: 126 of 314 MB';
      status.llm = { state: 'off' };
      status.correct = { state: 'off' };
      status.setup = { what: 'small', done: 132_000_000, total: 329_000_000 };
      status.memory = undefined;
      break;
    case 'paused':
      state.settings.paused_until = now + 52 * 60000;
      break;
    case 'learning':
      status.training = { state: 'running', progress: { done: 3, total: 10 }, started_at: now - 14 * 60000, last_at: now - DAY, next: now + DAY, device: { kind: 'mps', name: 'Apple M2' } };
      state.bag = { sentences: 1240, months: bagMonths(1240), key: 'keychain' };
      break;
    case 'failed':
      status.state = 'failed';
      status.detail = 'The download of the small model stopped: huggingface.co did not answer (connection timed out).';
      status.llm = { state: 'off' };
      status.correct = { state: 'off' };
      break;
    case 'host-gone':
      state.host = { connected: false, error: 'The engine did not start: another copy of it is closing. Try again in a moment.' };
      break;
    case 'no-llm':
      status.llm = { state: 'memory', total_mb: 4096, free_mb: 410, need_mb: 1100, detail: 'Not enough free memory for the language model.' };
      status.correct = { state: 'memory' };
      status.memory = { host_mb: 151, llm_mb: 0 };
      break;
    case 'llm-failed':
      status.llm = { state: 'failed', detail: 'The download of Qwen3.5-0.8B-Base-Q8_0.gguf.part failed: The connection was cut off: Peer disconnected (after 6 tries)' };
      status.correct = { state: 'off' };
      status.memory = { host_mb: 151, llm_mb: 0 };
      break;
    case 'bag':
      state.bag = { sentences: 1240, months: bagMonths(1240), key: 'keychain' };
      break;
    case 'update':
      state.update = { version: '0.2.0', notes: 'Suggestions inside a text are quicker and ignore more kinds of boxes. Fixes for the Linux input source.' };
      break;
    case 'updated':
      state.updated = { version: '0.2.0', notes: 'Suggestions inside a text are quicker and ignore more kinds of boxes. Fixes for the Linux input source.' };
      break;
    case 'problem':
      state.problems = [{ kind: 'hotkey', name: 'Tab', text: 'Another program is using the Tab key, so Grayling cannot take suggestions with it. Close that program, or choose another key in Settings.' }];
      break;
    case 'screen-reader':
      state.screen_reader = { running: true, quiet: true };
      break;
    default:
      break;
  }
  return { state, welcome: first };
}

const hostStatus = (s: AppState): HostStatus => (s.host.status ??= { state: 'ready' });

// ---- sentences in the bag

const POOL = [
  'Thanks for sending this over, I will read it tonight and get back to you tomorrow.',
  'Could we move the meeting to Thursday afternoon, if that works for everyone?',
  'I think the second option is the safest one, but let me check with Maria first.',
  'The train leaves at nine, so we should be at the station by a quarter past eight.',
  'Please find the updated draft attached, with the changes we talked about on Monday.',
  'We are out of coffee again, can somebody pick some up on the way in?',
  'It was lovely to see you all last weekend, the garden looked wonderful.',
  'I have not had the time to look at it properly yet, but it seems fine so far.',
  'Let me know if you need anything else before the end of the week.',
  'The results look better than we expected, especially on the longer texts.',
  'My flight lands a little after noon, so lunch might be a bit late.',
  'Thank you very much for the invitation, I would love to come.',
  'Can you remind me which folder the invoices are in this month?',
  'We could try a smaller version first and see how it goes from there.',
  'I will be working from home on Friday, but I am free for a call at any time.',
  'The new version feels quicker, though the settings page still needs some work.',
  'Happy birthday! I hope you have a wonderful day with family and friends.',
  'Please do not forget to bring the cables and the second monitor tomorrow.',
  'That sounds like a good plan, let us go ahead and book the rooms.',
  'I am sorry for the late reply, the last few days have been very busy.',
];

/** What was shown before the box when a sentence was typed: a message answered, a question above a field. */
const AROUND = [
  'Are you free on Thursday afternoon for a short call about the new version?',
  'Could you send me the draft when you have a moment? No rush.',
  'What did you think of the results on the longer texts?',
  'Name of the event, as it should appear on the invitation',
];

export function makeBag(total: number): BagItem[] {
  const months = bagMonths(total);
  const items: BagItem[] = [];
  let k = 0;
  for (const m of months) {
    for (let i = 0; i < m.sentences; i++, k++) {
      const base = POOL[(k * 7 + i) % POOL.length];
      // The same sentence returns now and then; a few words differ so that the list reads as people write.
      const text = k >= POOL.length ? base.replace(/\.$/, k % 3 === 0 ? ' again.' : k % 3 === 1 ? ' for now.' : ' as well.') : base;
      // About two in three answered something, and share the few texts that were around the box.
      const around = k % 3 === 2 ? undefined : AROUND[(k * 5 + i) % AROUND.length];
      items.push(around ? { id: `s${k}`, text, month: m.month, around } : { id: `s${k}`, text, month: m.month });
    }
  }
  // Shuffled, as the bags keep them: no order inside a month.
  return items.sort((a, b) => (a.month === b.month ? hash(a.id) - hash(b.id) : a.month < b.month ? 1 : -1));
}
const hash = (s: string) => [...s].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);

// ---- programs

const PROGRAMS: Record<Platform, Program[]> = {
  macos: [
    { id: 'com.apple.Safari', name: 'Safari', state: 'on', running: true },
    { id: 'com.apple.Notes', name: 'Notes', state: 'on', running: true },
    { id: 'com.apple.mail', name: 'Mail', state: 'on', running: true },
    { id: 'com.tinyspeck.slackmacgap', name: 'Slack', state: 'on', running: true },
    { id: 'com.apple.Terminal', name: 'Terminal', state: 'off', why: 'terminal', running: true },
    { id: 'com.microsoft.VSCode', name: 'Visual Studio Code', state: 'off', why: 'editor', running: true },
    { id: 'com.microsoft.edgemac', name: 'Microsoft Edge', state: 'off', why: 'own_suggestions', running: true },
    { id: 'com.microsoft.Excel', name: 'Microsoft Excel', state: 'off', why: 'spreadsheet', running: false },
    { id: 'com.agilebits.onepassword7', name: '1Password', state: 'never', why: 'passwords', running: true },
    { id: 'com.hydor.app', name: 'Hydor', state: 'never', why: 'claimed', running: false },
    { id: 'com.apple.TextEdit', name: 'TextEdit', state: 'on', running: false },
  ],
  windows: [
    { id: 'notepad', name: 'Notepad', state: 'on', running: true },
    { id: 'msedge', name: 'Microsoft Edge', state: 'off', why: 'own_suggestions', running: true },
    { id: 'WINWORD', name: 'Microsoft Word', state: 'off', why: 'own_suggestions', running: true },
    { id: 'OUTLOOK', name: 'Outlook', state: 'off', why: 'own_suggestions', running: false },
    { id: 'EXCEL', name: 'Microsoft Excel', state: 'off', why: 'spreadsheet', running: false },
    { id: 'WindowsTerminal', name: 'Windows Terminal', state: 'off', why: 'terminal', running: true },
    { id: 'Code', name: 'Visual Studio Code', state: 'off', why: 'editor', running: false },
    { id: 'mstsc', name: 'Remote Desktop Connection', state: 'off', why: 'remote', running: false },
    { id: 'KeePass', name: 'KeePass', state: 'never', why: 'passwords', running: true },
  ],
  linux: [
    { id: 'firefox', name: 'Firefox', state: 'on', running: true },
    { id: 'org.gnome.TextEditor', name: 'Text Editor', state: 'on', running: true },
    { id: 'thunderbird', name: 'Thunderbird', state: 'on', running: false },
    { id: 'microsoft-edge', name: 'Microsoft Edge', state: 'off', why: 'own_suggestions', running: false },
    { id: 'gnumeric', name: 'Gnumeric', state: 'off', why: 'spreadsheet', running: false },
    { id: 'gnome-terminal', name: 'Terminal', state: 'off', why: 'terminal', running: true },
    { id: 'code', name: 'Visual Studio Code', state: 'off', why: 'editor', running: true },
    { id: 'virt-manager', name: 'Virtual Machine Manager', state: 'off', why: 'vm', running: false },
    { id: 'keepassxc', name: 'KeePassXC', state: 'never', why: 'passwords', running: true },
  ],
};

function programsOf(s: AppState, extra: Program[]): Program[] {
  return [...PROGRAMS[s.platform], ...extra].map((p) => {
    if (p.state === 'never') return p;
    if (s.settings.left_out.includes(p.id)) return { ...p, state: 'off', why: 'left_out' };
    const defaultOff = PROGRAMS[s.platform].find((q) => q.id === p.id)?.state === 'off';
    if (defaultOff && !s.settings.let_in.includes(p.id)) return { ...p, state: 'off' };
    return { ...p, state: 'on', why: undefined };
  });
}

// ---- suggestions for the try-it box: a few words

/** Words the try-it box knows, each with the word that follows it. */
const WORDS: Record<string, string> = {
  thank: ' you',
  thanks: ' for',
  much: ' for',
  tomorrow: ' morning',
  invitation: ' to',
  wonderful: '',
  love: ' to',
  world: '',
  beautiful: '',
  confirm: ' the',
  meeting: ' on',
  schedule: '',
  party: ' on',
  birthday: ' party',
  definitely: ' come',
  remember: ' to',
  appointment: '',
  hello: ' there',
  please: ' let',
  questions: '',
  morning: '',
  weekend: '',
};

const TYPOS: Record<string, string> = {
  definately: 'definitely',
  definatly: 'definitely',
  recieve: 'receive',
  teh: 'the',
  seperate: 'separate',
  occured: 'occurred',
  untill: 'until',
  wich: 'which',
  adress: 'address',
  becuase: 'because',
  tommorow: 'tomorrow',
  accomodate: 'accommodate',
  thier: 'their',
};

export function trySuggestion(req: SuggestRequest): SuggestResponse | null {
  const text = req.text ?? '';
  const after = req.after ?? '';
  const base = { conf: 0.82, confNext: 0.55, show: true, showNext: true, plan: 'mix' as const };
  // A word typed wrong, right before the caret (and maybe a space).
  const m = /(\p{L}+)(\P{L}{0,1})$/u.exec(text);
  if (m) {
    const fix = TYPOS[m[1].toLowerCase()];
    if (fix && (m[2] !== '' || after === '')) return { word: '', next: '', ...base, showNext: false, fix: { back: m[0].length, typed: m[1], word: fix, conf: 0.94 } };
  }
  // Inside a text: a word that fits before what follows.
  if (after.trim()) {
    const partial = /(\p{L}*)$/u.exec(text)?.[1]?.toLowerCase() ?? '';
    const tail = text.slice(0, text.length - partial.length).trimEnd().toLowerCase();
    if (partial) {
      const full = ['see', 'meet', 'call', 'visit', 'help'].find((w) => w.startsWith(partial) && w.length > partial.length);
      return full ? { word: full.slice(partial.length), next: '', ...base, showNext: false } : null;
    }
    if (tail.endsWith('would like to')) return { word: 'see', next: '', ...base, showNext: false };
    if (tail.endsWith('come to')) return { word: 'the', next: '', ...base, showNext: false };
    if (tail.endsWith('thank')) return { word: 'you', next: '', ...base, showNext: false };
    return { word: 'really', next: '', ...base, conf: 0.5, showNext: false };
  }
  const w = /(\p{L}+)$/u.exec(text)?.[1]?.toLowerCase();
  if (w && w.length >= 2 && !after.trim()) {
    const full = Object.keys(WORDS).find((k) => k.startsWith(w) && k.length > w.length);
    if (full) return { word: full.slice(w.length), next: WORDS[full], ...base, showNext: !!WORDS[full] };
  }
  return null;
}

// ---- the backend

type Listener = (payload: unknown) => void;

export function mockBackend(name: string, search = typeof location !== 'undefined' ? location.search : ''): Backend {
  const params = new URLSearchParams(search);
  const { state: initial } = scenarioState(name, params.get('platform'));
  let state = structuredClone(initial);
  // `&by=package|store|none` says who brings new versions (the app's `update_by`).
  const by = params.get('by');
  if (by === 'package' || by === 'store' || by === 'none' || by === 'app') state.update_by = by;
  // `&status=` puts the engine in another state whatever the scenario (for the welcome, to see its set-up).
  const forced = params.get('status');
  if (forced === 'setting-up') {
    hostStatus(state).state = 'setting-up';
    hostStatus(state).setup = { what: 'small', done: 132_000_000, total: 329_000_000 };
  } else if (forced === 'ready') {
    hostStatus(state).state = 'ready';
    hostStatus(state).setup = undefined;
  } else if (forced === 'failed') {
    hostStatus(state).state = 'failed';
    hostStatus(state).detail = 'The download of the small model stopped: huggingface.co did not answer (connection timed out).';
  }
  let bag = makeBag(state.bag.sentences);
  const live = params.get('live') === '1';
  const extra: Program[] = [];
  const listeners = new Map<string, Set<Listener>>();
  const timers: ReturnType<typeof setInterval>[] = [];
  let pending = false;

  const emit = () => {
    if (pending) return;
    pending = true;
    setTimeout(() => {
      pending = false;
      for (const cb of listeners.get('state') ?? []) cb(structuredClone(state));
    }, 20);
  };
  const reply = () => structuredClone(state);
  const hs = () => (state.host.status ??= { state: 'ready' });
  const syncBag = () => {
    const by = new Map<string, number>();
    for (const b of bag) by.set(b.month, (by.get(b.month) ?? 0) + 1);
    state.bag.sentences = bag.length;
    state.bag.months = [...by.entries()].sort().map(([month, sentences]) => ({ month, sentences }));
  };
  const tick = (fn: () => boolean, ms = 900) => {
    const id = setInterval(() => {
      if (!fn()) clearInterval(id);
      emit();
    }, ms);
    timers.push(id);
  };
  // The download moves on in bytes, the small model first and then the language model, as the host tells it.
  let smallOnly = false;
  const SMALL = 329_000_000;
  const LLM = 810_000_000;
  const startSetup = (from: number) => {
    const s = hs();
    s.state = 'setting-up';
    s.setup = { what: 'small', done: Math.round(SMALL * from), total: SMALL };
    tick(() => {
      const u = s.setup;
      if (!u) return false;
      u.done = Math.min(u.total, u.done + u.total / 20);
      s.detail = `Downloading the ${u.what === 'small' ? 'small' : 'language'} model: ${Math.round(u.done / 1e6)} of ${Math.round(u.total / 1e6)} MB`;
      if (u.done >= u.total) {
        if (u.what === 'small' && !smallOnly) {
          s.setup = { what: 'llm', done: 0, total: LLM };
          return true;
        }
        s.setup = undefined;
        s.detail = undefined;
        s.state = 'ready';
        s.llm = { state: 'ready', total_mb: 16384, free_mb: 8000, need_mb: 1100 };
        return false;
      }
      return true;
    });
  };
  const startLearning = () => {
    const tr = (hs().training ??= { state: 'idle' });
    tr.state = 'running';
    tr.progress = { done: 0, total: 10 };
    tr.started_at = Date.now();
    tick(() => {
      if (tr.state !== 'running') return tr.state === 'paused';
      tr.progress!.done += 1;
      if (tr.progress!.done >= tr.progress!.total) {
        tr.state = 'idle';
        tr.last_at = Date.now();
        tr.next = Date.now() + DAY;
        return false;
      }
      return true;
    }, 3000);
  };
  if (live && state.host.status?.state === 'setting-up') startSetup(0.4);
  if (live && state.host.status?.training?.state === 'running') startLearning();

  const handlers: Record<string, (a: Record<string, any>) => unknown> = {
    app_state: () => reply(),
    set_settings: ({ patch }) => {
      Object.assign(state.settings, patch);
      // Quiet: a screen reader runs and the person has not asked for suggestions then.
      state.screen_reader.quiet = state.screen_reader.running && !state.settings.with_screen_reader;
      return reply();
    },
    set_host_settings: ({ patch }) => {
      if (!state.host.connected) throw new Error('The engine is not running.');
      Object.assign((state.host.settings ??= hostDefaults()), patch);
      return reply();
    },
    pause: ({ minutes }) => {
      // 0 goes on; -1 until turned on again (the app writes a very large number); -2 until tomorrow morning (6 o'clock); else minutes.
      state.settings.paused_until = minutes === 0 ? 0 : minutes === -1 ? PAUSED_FOR_EVER : minutes === -2 ? tomorrowMs() : Date.now() + minutes * 60000;
      return reply();
    },
    ask_permission: () => {
      setTimeout(() => ((state.permission.granted = true), emit()), live ? 2500 : 900);
      return reply();
    },
    open_permission_settings: () => {
      setTimeout(() => ((state.permission.granted = true), emit()), live ? 3500 : 900);
      return reply();
    },
    set_up_input_source: ({ remove }) => {
      state.input.installed = !remove;
      state.input.active = false;
      state.input.detail = remove ? 'Removed.' : 'Added. Choose Grayling in the input sources (the keyboard icon in the top bar), then it is ready.';
      if (!remove) setTimeout(() => ((state.input.active = true), emit()), live ? 4000 : 1200);
      return reply();
    },
    // The engine forgets what failed and starts again: set-up when it is what failed, else the language model.
    retry: () => {
      const st = hs();
      if (st.state === 'failed') startSetup(0.4);
      else if (st.llm?.state === 'failed') st.llm = { state: 'starting', detail: 'Downloading the language model: 318 of 795 MB' };
      return reply();
    },
    open_models_folder: () => null,
    set_up_models: ({ small_only }) => {
      smallOnly = !!small_only;
      startSetup(0.02);
      return reply();
    },
    bag_list: ({ query, month, offset, limit }) => {
      const q = String(query ?? '').toLowerCase();
      const all = bag.filter((b) => (!month || b.month === month) && (!q || b.text.toLowerCase().includes(q) || (b.around ?? '').toLowerCase().includes(q)));
      return { items: all.slice(offset, offset + limit), total: all.length };
    },
    bag_delete: ({ ids, month, all }) => {
      if (all) bag = [];
      else if (month) bag = bag.filter((b) => b.month !== month);
      else if (ids) bag = bag.filter((b) => !(ids as string[]).includes(b.id));
      syncBag();
      return reply();
    },
    learn: ({ action }) => {
      const tr = (hs().training ??= { state: 'idle' });
      if (action === 'now') {
        if (tr.state === 'paused') tr.state = 'running';
        else startLearning();
      } else if (action === 'pause') tr.state = 'paused';
      else if (action === 'stop') (tr.state = 'idle'), (tr.progress = undefined);
      else if (action === 'forget') {
        hs().model = { kind: 'base' };
        tr.last_at = undefined;
      }
      return reply();
    },
    forget_kept: () => ((hs().kept = 0), reply()),
    reset_counts: () => ((hs().usage = { since: Date.now(), today: {}, week: {}, month: {}, year: {}, total: {} }), reply()),
    set_autostart: ({ on }) => ((state.autostart = !!on), (state.settings.autostart = !!on), reply()),
    set_system_predictions: ({ on }) => {
      if (state.system_predictions !== null) state.system_predictions = !!on;
      return reply();
    },
    programs: () => structuredClone(programsOf(state, extra)),
    pick_program: () => {
      const p = { id: 'org.example.Writer', name: 'Writer', state: 'on' as const, running: false };
      if (!extra.some((x) => x.id === p.id)) extra.push(p);
      return { id: p.id, name: p.name };
    },
    check_update: () => {
      if (name === 'update' || state.update) return reply();
      return reply();
    },
    install_update: () => {
      if (state.update) {
        state.update.progress = 0;
        tick(() => {
          state.update!.progress = Math.min(1, (state.update!.progress ?? 0) + 0.2);
          return (state.update!.progress ?? 0) < 1;
        }, 500);
      }
      return reply();
    },
    updated_seen: () => ((state.updated = null), reply()),
    open_url: () => undefined,
    finish_welcome: () => ((state.settings.welcomed = true), reply()),
    quit: () => undefined,
    try_suggest: ({ request }) => trySuggestion(request as SuggestRequest),
  };

  // For tests and for looking at the pages in a browser: what the tray does (`show`) and any other event, by hand.
  (globalThis as { __graylingMock?: unknown }).__graylingMock = {
    emit: (event: string, payload: unknown) => {
      for (const cb of listeners.get(event) ?? []) cb(payload);
    },
    state: () => structuredClone(state),
  };

  return {
    async invoke(cmd, args = {}) {
      const h = handlers[cmd];
      if (!h) throw new Error(`Unknown command: ${cmd}`);
      await new Promise((r) => setTimeout(r, 25));
      const out = h(args);
      if (cmd !== 'app_state' && cmd !== 'try_suggest' && cmd !== 'programs' && cmd !== 'bag_list') emit();
      return out;
    },
    async listen(event, cb) {
      let set = listeners.get(event);
      if (!set) listeners.set(event, (set = new Set()));
      set.add(cb);
      return () => {
        set!.delete(cb);
      };
    },
  };
}

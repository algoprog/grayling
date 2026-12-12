// What the app's Rust side and these pages say to each other: docs/desktop-ui.md, docs/desktop.md ("Settings") and docs/protocol.md.

export type Platform = 'macos' | 'windows' | 'linux';
export type Accept = 'tab' | 'right' | 'ctrl+space';

/** `<data>/desktop.json`: docs/desktop.md "Settings". */
export interface DesktopSettings {
  enabled: boolean;
  /** Milliseconds since 1970; 0: not paused; a very large number: until turned on again. */
  paused_until: number;
  precision: number;
  next_word: boolean;
  mid_text: boolean;
  fix_typos: boolean;
  /** Whole sentences (preview): a finished sentence is corrected, every change at once (needs the language model; off when installed). */
  fix_sentences: boolean;
  /** The shortcut of "Improve the last sentence", as `ctrl+shift+meta+g`; "" is this system's own. */
  improve_shortcut: string;
  /** A space after a word that Tab or → takes, taken back when punctuation is typed next. */
  space_after: boolean;
  learn: boolean;
  /** Read the text shown around the box: the models read it when suggesting and the bag keeps it with the sentences learned from. */
  text_around: boolean;
  /** Suggest while a screen reader is on, and say each suggestion aloud (off: the app stays quiet then). */
  with_screen_reader: boolean;
  accept: Accept;
  left_out: string[];
  let_in: string[];
  size: number;
  opacity: number;
  autostart: boolean;
  /** Update automatically (only where the app updates itself): look a few times a day, download at once, install while the person is not typing. */
  check_updates: boolean;
  language: string;
  welcomed: boolean;
}

/** The engine host's settings (protocol.md "The state"). */
export interface HostSettings {
  llm: 'auto' | 'on' | 'off';
  quant: 'q8' | 'q4';
  threads: number;
  personalise: boolean;
  schedule: 'nightly' | 'weekly' | 'manual';
  user_weight: number;
  train_threads: number;
  train_gpu: boolean;
  /** Where downloads come from: empty (huggingface.co), or the https:// address of a mirror of it. */
  mirror: string;
}

export interface Counts {
  shown?: number;
  taken?: number;
  typed_through?: number;
  wrong?: number;
  saved?: number;
  typed_chars?: number;
  mid_shown?: number;
  mid_taken?: number;
  mid_through?: number;
  mid_wrong?: number;
  mid_saved?: number;
  fix_shown?: number;
  fix_taken?: number;
  fix_kept?: number;
}

export type SetupWhat = 'small' | 'llm' | 'llama';

export interface HostStatus {
  state: 'waiting' | 'setting-up' | 'starting' | 'ready' | 'failed' | 'off';
  detail?: string;
  /** While something is downloaded: which, and how many bytes of how many (the numbers beside `detail`). */
  setup?: { what: SetupWhat; done: number; total: number };
  /** Resident memory of the engine host and of llama-server, in MB. */
  memory?: { host_mb: number; llm_mb: number };
  /** Whole-sentence correction: ready when a correction can be answered now (the language model runs with its adapter). */
  correct?: { state: 'off' | 'starting' | 'ready' | 'memory' | 'failed'; detail?: string };
  llm?: { state: 'off' | 'starting' | 'ready' | 'memory' | 'failed'; detail?: string; free_mb?: number; total_mb?: number; need_mb?: number };
  model?: { kind: 'base' | 'personal'; trained_at?: number; tokens?: number; languages?: number };
  training?: {
    state: 'idle' | 'waiting' | 'running' | 'paused' | 'failed';
    progress?: { done: number; total: number };
    started_at?: number;
    last_at?: number;
    next?: number;
    detail?: string;
    device?: { kind: 'cpu' | 'cuda' | 'mps'; name?: string };
    no_gpu?: boolean;
  };
  stats?: { requests: number; p50_ms?: number; p90_ms?: number };
  /** `since`: when the counts began (ms); `week`, `month` and `year`: the last 7, 30 and 365 days. A host older than `month` and `year` leaves them out. */
  usage?: { since?: number; total?: Counts; today?: Counts; week?: Counts; month?: Counts; year?: Counts };
  kept?: number;
  engine?: string;
}

/** What is wrong: the kind (the pages have the words for each), what it is about, and the app's own sentence for a kind they do not know. */
export interface Problem {
  kind: string;
  name?: string;
  text: string;
}

export interface AppState {
  version: string;
  engine: string;
  platform: Platform;
  settings: DesktopSettings;
  host: { connected: boolean; error?: string; settings?: HostSettings; status?: HostStatus };
  permission: { needed: boolean; granted: boolean };
  input: { needed: boolean; installed: boolean; active: boolean; detail?: string };
  bag: { sentences: number; months: { month: string; sentences: number }[]; key: 'keychain' | 'file' | 'none' };
  problems: Problem[];
  update: { version: string; notes?: string; progress?: number } | null;
  /** This copy was updated by itself to this version (with its notes) and no page has said so yet: General shows it once, then calls `updated_seen`. */
  updated?: { version: string; notes?: string } | null;
  autostart: boolean;
  /** How this copy is brought up to date: the app itself, the Microsoft Store, a package manager, or not at all (a build without the updater's key). */
  update_by?: 'app' | 'store' | 'package' | 'none';
  /** Whether a screen reader runs, and whether Grayling is quiet for that reason (it runs and `with_screen_reader` is off). */
  screen_reader: { running: boolean; quiet: boolean };
  /** macOS shows grey words of its own (true), or not (false); null: this system has none to turn off (not macOS, or before macOS 14). */
  system_predictions: boolean | null;
}

export type ProgramState = 'on' | 'off' | 'never';
/** Why a program is off: terminal, editor, remote, vm, passwords, prompt, lock, own_suggestions, spreadsheet, claimed, left_out, own (the pages say each in words). */
export type Why = 'terminal' | 'editor' | 'remote' | 'vm' | 'passwords' | 'prompt' | 'lock' | 'own_suggestions' | 'spreadsheet' | 'claimed' | 'left_out' | 'own';
export interface Program {
  id: string;
  name: string;
  state: ProgramState;
  why?: Why;
  running: boolean;
}

export interface BagItem {
  id: string;
  text: string;
  month: string;
  /** The text it answered (the text shown before the box), kept with it; deleted with it. */
  around?: string;
}
export interface BagPage {
  items: BagItem[];
  total: number;
}

export type LearnAction = 'now' | 'pause' | 'stop' | 'forget';

export type PageId = 'general' | 'suggestions' | 'programs' | 'learning' | 'model' | 'about';
export const PAGES: PageId[] = ['general', 'suggestions', 'programs', 'learning', 'model', 'about'];

/** grayling/web's `send`: the request and the answer as JSON (packages/grayling/src/index.ts). */
export type { SuggestRequest, SuggestResponse } from 'grayling';

// What the app's Rust side and these pages say to each other: docs/desktop-ui.md, docs/desktop.md ("Settings") and docs/protocol.md.

export type Platform = 'macos' | 'windows' | 'linux';
export type Accept = 'tab' | 'right' | 'ctrl+space';

/** `<data>/desktop.json`: docs/desktop.md "Settings". */
export interface DesktopSettings {
  enabled: boolean;
  /** Milliseconds since 1970; 0: not paused; -1: until turned on again. */
  paused_until: number;
  precision: number;
  next_word: boolean;
  mid_text: boolean;
  fix_typos: boolean;
  learn: boolean;
  accept: Accept;
  left_out: string[];
  let_in: string[];
  size: number;
  opacity: number;
  autostart: boolean;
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

export interface HostStatus {
  state: 'waiting' | 'setting-up' | 'starting' | 'ready' | 'failed' | 'off';
  detail?: string;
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
  usage?: { since?: Counts & { at?: number }; total?: Counts; today?: Counts; week?: Counts };
  kept?: number;
  engine?: string;
}

/** Added to the contract (docs/desktop-ui.md): what the set-up is doing, when the host can say it in numbers. */
export interface Setup {
  done: number;
  total: number;
  /** Which part is under way: the small model, the language model. Said by the host in English; shown as it comes. */
  label?: string;
  eta_seconds?: number;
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
  problems: { kind: string; text: string }[];
  update: { version: string; notes?: string; progress?: number } | null;
  autostart: boolean;
  /** Optional additions (docs/desktop-ui.md): the pages hide what is missing. */
  setup?: Setup | null;
  memory?: { engine_mb?: number; llm_mb?: number } | null;
}

export type ProgramState = 'on' | 'off' | 'never';
export interface Program {
  id: string;
  name: string;
  state: ProgramState;
  why?: string;
  running: boolean;
}

export interface BagItem {
  id: string;
  text: string;
  month: string;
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

import type { SuggestCounts, SuggestJudged, SuggestRequest, SuggestSettings, SuggestStatus, SuggestThresholds, SuggestUsage } from '../index.js';

/**
 * The settings the engine host keeps for everybody (`<data>/settings.json`). They are the fields of `SuggestSettings` that
 * belong to the engine; the rest of `SuggestSettings` (`enabled`, `where`, `precision`, `nextWord`, `midText`, `fixTypos`,
 * `typedWords`, `contextWords`, `switchByLanguage`, `sessionCache`, `sources`) is the app's own and is sent with each request
 * (`GraylingRequestOptions`) or never leaves the app.
 */
export type GraylingSettings = Pick<SuggestSettings, 'llm' | 'quant' | 'threads' | 'personalise' | 'schedule' | 'userWeight' | 'trainThreads' | 'trainGpu'> & {
  /**
   * Where downloads come from: empty (huggingface.co), or the `https://` address of a mirror of Hugging Face (at most 200 characters).
   * It wins over the `HF_ENDPOINT` variable. Every file is checked against its checksum either way. Not part of `SuggestSettings`.
   */
  mirror: string;
};

/** The names of `GraylingSettings`, to pick them out of a patch of the app's whole settings. */
export const GRAYLING_SETTING_KEYS = ['llm', 'quant', 'threads', 'personalise', 'schedule', 'userWeight', 'trainThreads', 'trainGpu'] as const satisfies readonly (keyof GraylingSettings)[];

/** What the host's settings were before anything was changed. */
export const GRAYLING_SETTING_DEFAULTS: GraylingSettings = {
  llm: 'auto',
  quant: 'q8',
  threads: 0,
  personalise: true,
  schedule: 'nightly',
  userWeight: 4,
  trainThreads: 0,
  trainGpu: true,
  mirror: '',
};

/** `SuggestStatus` as the host says it (the same shape), and the engine's version. `usage` and `thresholds` are this client's. */
export type GraylingStatus = SuggestStatus & { engine: string };

/** The settings and the status, as the `state` answer and the `state` event give them. */
export interface GraylingState {
  settings: GraylingSettings;
  status: GraylingStatus;
}

/** A program that shows suggestions of its own (claimed, so that the desktop app leaves it alone). */
export interface ClaimedApp {
  /** macOS: `com.hydor.app` */
  bundle?: string;
  /** Windows and Linux: `Hydor` */
  exe?: string;
  /** Linux: `hydor` */
  wmClass?: string;
}

/** What a request may say besides the text: the app's own settings for this one request. */
export interface GraylingRequestOptions {
  /** Look for a word typed wrong too (default true). */
  fix?: boolean;
  /** How sure a suggestion must be to show: 0.2 (more of them) … 0.6 (surer ones) (default 0.2). */
  precision?: number;
  /** The next word too (default: the host's). */
  next?: boolean;
  /** Use the chat session's earlier text for the cache (see `session`). */
  cache?: boolean;
  /** Choose per language between the language model alone and the mix. */
  switch?: boolean;
  /** `false`: the word is not also chosen among the commonest words of the language that begin with the letters typed (default: the host's, which
   * does when it has its word list). */
  words?: boolean;
  /** Words of the typed text read before the caret. */
  typedWords?: number;
  /** Words of the reply or the document read. */
  contextWords?: number;
}

/** A request to suggest: the `SuggestRequest` a text box sends, and the app's options for it. */
export type GraylingSuggestRequest = SuggestRequest & GraylingRequestOptions;

/** What `correct` does with a sentence: `fix` (every mistake, each change shown only when sure) or `improve` (a rewrite, on request only). */
export type CorrectMode = 'fix' | 'improve';

/** `correct`: the sentence the person has just finished (at most 400 characters). */
export interface CorrectRequest {
  text: string;
  /** The text before the sentence in the box, as context (the model reads the sentence alone for now). */
  before?: string;
  /** `fix` when left out. */
  mode?: CorrectMode;
  /** The sentence's language when known (`en`, `el`, `de-AT`); a language the model was not trained on gets no correction. */
  lang?: string;
}

/**
 * One change to the request's text: the characters `start..end` (counted in characters, as `[...text]` counts them; `end` excluded)
 * become `replacement` (empty: deleted; `start === end`: inserted). In order, not overlapping.
 */
export interface CorrectEdit {
  start: number;
  end: number;
  replacement: string;
  /** `case`, `punct`, `slip_nonword`, `slip_word`, `word_ins`, `word_del` or `other`. */
  kind: string;
}

/** A corrected sentence: the request's text with every edit applied (`fix`), or the rewrite (`improve`), and the edits. */
export interface Correction {
  text: string;
  edits: CorrectEdit[];
  /** Milliseconds it took in the engine. */
  ms?: number;
}

/** Why there was no suggestion (`unavailable`: no connection to the host, `aborted`: the caller gave up). */
export type NoneWhy = 'starting' | 'no language model' | 'nothing to fix' | 'busy' | 'dropped' | 'memory' | 'failed' | 'off' | 'elsewhere' | 'unavailable' | 'aborted' | 'timeout' | (string & {});

/** What `suggestRaw` gives: the response, or null and why. */
export interface SuggestOutcome<R> {
  response: R | null;
  why?: NoneWhy;
}

/** Counts of a report, and what the host made of them. */
export interface UsageAnswer {
  usage: SuggestUsage;
  thresholds: SuggestThresholds;
}

export interface HostClient {
  client: string;
  instance: string;
  version: string;
  since: number;
}

/** `info`: the host's process, folders and clients. */
export interface HostInfo {
  pid: number;
  engine: string;
  data: string;
  cache: string;
  clients: HostClient[];
  workerMb?: number;
  llamaPid?: number;
  log: string;
}

/** What the host said in hello. */
export interface HostHello {
  protocol: number;
  engine: string;
  pid: number;
}

/** What an earlier Hydor kept for itself (`adopt`): usage, judged guesses, kept words and settings as it kept them, and folders. */
export interface AdoptWhat {
  usage?: unknown;
  judged?: unknown;
  kept?: unknown;
  settings?: unknown;
  personal?: string;
  llama?: string;
  venv?: string;
  venvGpu?: string;
  models?: string[];
}

export type LearnAction = 'now' | 'pause' | 'stop' | 'forget';

/** A line of the texts a provider hands over for learning (written as JSON lines). */
export interface TextLine {
  kind: 'user' | 'agent' | 'doc';
  text: string;
  /** Milliseconds since 1970. */
  ts: number;
  session?: string;
  /**
   * Only on `user` lines: the text this one answered, as the client gives it in a request's `reply` when it suggests in that box (the
   * trainer reads its last 100 words, at most 256 tokens). The line is then learnt with the reply before it, as the engine will read it
   * when suggesting; a line without one is learnt as typed text alone. Ignored on `agent` and `doc` lines.
   */
  reply?: string;
}

/** How many texts there are of each kind, and how many of the person's own are newer than `freshSince`. */
export interface TextCounts {
  user: number;
  agent: number;
  doc: number;
  fresh: number;
}

/** What a learning run asks a provider for. */
export interface TextsJob {
  /** An empty private file that exists: the texts go in it as JSON lines (`TextLine`), later than `since`, not later than `until`. */
  file: string;
  since: number;
  until: number;
  freshSince: number;
  /** Aborted after ten minutes, the most a provider has. */
  signal: AbortSignal;
}

/**
 * Hands over the texts for learning. Either write `file` yourself and return the counts, or return the lines (an array, an
 * iterable or an async iterable of `TextLine`) and the client writes them and counts them. Throwing tells the host it failed.
 */
export type TextsProvider = (job: TextsJob) => TextCounts | Iterable<TextLine> | AsyncIterable<TextLine> | Promise<TextCounts | Iterable<TextLine> | AsyncIterable<TextLine>>;

/** The events of a `Grayling`. */
export interface GraylingEvents {
  /** The host's state changed (at most every 150 ms); also sent after a reconnect. */
  state: GraylingState;
  /** The programs claimed by every connected client changed. */
  claims: ClaimedApp[];
  /** Connected (the first time, and after each reconnect). */
  connect: HostHello;
  /** The connection ended; it connects again by itself unless the client was closed. */
  disconnect: { reason: string };
}

export type { SuggestCounts, SuggestJudged };

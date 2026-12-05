/**
 * `grayling/node`: the client of the Grayling engine host for Node servers. `connect()` finds the host (or starts the `grayling`
 * program), keeps the connection, and gives suggestions, the state, settings, counts and learning; `handler()` answers the POSTs
 * of a text box; `findProgram()` and `installProgram()` find and download the program.
 */
export { connect, Grayling, DEFAULT_TIMEOUTS, PROTOCOL, type ConnectOptions, type SuggestCallOptions, type Timeouts } from './client.js';
export { cleanRequest, handler, RequestError, type HandlerOptions, type SuggestSource } from './handler.js';
export { GraylingError, type GraylingErrorCode } from './errors.js';
export { paths, resolvePaths, pipeName, MAX_SOCKET_PATH, type GraylingOs, type GraylingPaths, type GraylingSocket, type PathFacts, type PathsOptions } from './paths.js';
export {
  findProgram,
  installProgram,
  currentTarget,
  programVersion,
  startableProgram,
  readManifest,
  PLATFORM_PACKAGES,
  TARGETS,
  type FindProgramOptions,
  type InstallOptions,
  type InstallProgress,
  type ProgramManifest,
  type Target,
} from './program.js';
export { optionsFor } from './suggest.js';
export { suggestState } from './state.js';
export { versionCmp, packageVersion } from './version.js';
export { GRAYLING_SETTING_DEFAULTS, GRAYLING_SETTING_KEYS } from './types.js';
export type {
  AdoptWhat,
  ClaimedApp,
  CorrectEdit,
  CorrectMode,
  CorrectRequest,
  Correction,
  GraylingEvents,
  GraylingRequestOptions,
  GraylingSettings,
  GraylingState,
  GraylingStatus,
  GraylingSuggestRequest,
  HostHello,
  HostInfo,
  LearnAction,
  NoneWhy,
  SuggestOutcome,
  TextCounts,
  TextLine,
  TextsJob,
  TextsProvider,
  UsageAnswer,
} from './types.js';

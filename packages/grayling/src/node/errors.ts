/** The codes of the errors the engine host answers with (docs/protocol.md), and the ones this client adds. */
export type GraylingErrorCode =
  // From the host.
  | 'op'
  | 'bad'
  | 'protocol'
  | 'replaced'
  | 'busy'
  | 'cannot'
  | 'failed'
  | 'hello'
  // From this client.
  | 'unavailable' // no connection to the host, and it did not come back in time
  | 'closed' // the connection ended while the request was out
  | 'timeout' // no answer in time
  | 'not-running' // `start: false`, or no program to start, and no host answered
  | 'no-program' // the `grayling` program was not found
  | 'start-failed' // the program was started and ended, or could not be started
  | 'unsupported' // no program is published for this system
  | 'no-manifest' // this copy of the package has no program.json for this version
  | 'download' // the download failed
  | 'checksum' // the download is not the file that was published
  | 'unpack' // the archive does not hold the program
  | 'aborted';

/** What goes wrong when talking to the engine host: `code` says what, `message` says it for a person. */
export class GraylingError extends Error {
  override readonly name = 'GraylingError';
  readonly code: GraylingErrorCode | (string & {});
  /** For the error `protocol`: the protocols the host speaks. */
  protocols?: number[];
  constructor(code: GraylingError['code'], message: string, options?: { cause?: unknown }) {
    super(message, options);
    this.code = code;
  }
}

/** The message of anything thrown. */
export const messageOf = (e: unknown): string => (e instanceof Error ? e.message : String(e));

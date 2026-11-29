/**
 * The one place that maps names between this side (camelCase) and the wire (snake_case, docs/protocol.md), both ways. Keys that
 * are data, not field names (a language code such as `eng_Latn`, a plan name), are not renamed: `OPAQUE` lists, for each kind of
 * message, the paths whose children are left as they are.
 */
import type { ClaimedApp, GraylingSettings, GraylingState, HostHello, HostInfo } from './types.js';

export const snake = (k: string): string => k.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`);
export const camel = (k: string): string => k.replace(/_([a-z0-9])/g, (_, c: string) => c.toUpperCase());

/** Paths (from the root of a message) whose children are data: their keys are kept. */
export const OPAQUE = {
  state: ['status.model.languages'],
  usage: ['judged'],
  none: [] as string[],
} as const;

export type Json = null | boolean | number | string | Json[] | { [k: string]: Json };
export type Wire = Record<string, unknown>;

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v);

/** `value` with every object key renamed by `rename`, except the children of the `opaque` paths. */
export function mapKeys(value: unknown, rename: (k: string) => string, opaque: readonly string[] = [], path = ''): unknown {
  if (Array.isArray(value)) return value.map((v) => mapKeys(v, rename, opaque, path));
  if (!isObject(value)) return value;
  const keep = opaque.includes(path);
  const out: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(value)) {
    out[keep ? k : rename(k)] = mapKeys(v, rename, opaque, keep ? `${path}.*` : path ? `${path}.${k}` : k);
  }
  return out;
}

/** From the wire (snake_case) to this side. */
export const fromWire = <T>(value: unknown, opaque: readonly string[] = []): T => mapKeys(value, camel, opaque) as T;
/** From this side to the wire. */
export const toWire = (value: unknown, opaque: readonly string[] = []): Wire => mapKeys(value, snake, opaque) as Wire;

/** The `state` answer and the `state` event's body. */
export function stateFromWire(v: Wire): GraylingState {
  const { settings, status } = v;
  return fromWire<GraylingState>({ settings, status }, OPAQUE.state);
}

export const helloFromWire = (v: Wire): HostHello => ({
  protocol: Number(v.protocol),
  engine: String(v.engine ?? ''),
  pid: Number(v.pid),
});

export const infoFromWire = (v: Wire): HostInfo => {
  const { id: _id, ...rest } = v;
  return fromWire<HostInfo>(rest);
};

export const appsToWire = (apps: readonly ClaimedApp[]): Wire[] => apps.map((a) => toWire(a));
export const appsFromWire = (v: unknown): ClaimedApp[] => (Array.isArray(v) ? v.map((a) => fromWire<ClaimedApp>(a)) : []);

/** A patch of settings, to the wire. */
export const settingsToWire = (patch: Partial<GraylingSettings>): Wire => toWire(patch);

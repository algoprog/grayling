import type { SuggestSettings, SuggestState } from '../index.js';
import { GRAYLING_SETTING_KEYS, type GraylingState } from './types.js';

/**
 * The `SuggestState` an app's settings page shows: the app's own settings with the host's laid over them (the host's are shared by
 * every client), and the host's status (`off` while the app has suggestions turned off).
 */
export function suggestState(host: GraylingState, own: SuggestSettings): SuggestState {
  const settings: SuggestSettings = { ...own, where: { ...own.where }, sources: { ...own.sources } };
  for (const k of GRAYLING_SETTING_KEYS) (settings as unknown as Record<string, unknown>)[k] = host.settings[k];
  const { engine: _engine, ...status } = host.status;
  return { settings, status: own.enabled ? status : { ...status, state: 'off', detail: undefined } };
}

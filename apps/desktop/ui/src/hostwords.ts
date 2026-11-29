// What the app and the engine host say in English (status details, errors, the reasons of a program), put in the window's language where
// the sentence is one that is known: by pattern, with the numbers formatted by the locale. Anything else shows as it comes.
import { fmtGB, fmtMB } from './format';
import { t } from './i18n';
import type { Problem, SetupWhat, Why } from './types';

const mb = (s: string) => fmtMB(Number(s));
const gb = (s: string) => fmtGB(Number(s));

/** A sentence of the engine host (status `detail`, an `llm` detail, the app's `host.error`), or the same sentence when it is not known. */
export function plain(text: string | undefined): string | undefined {
  if (!text) return text;
  let m: RegExpMatchArray | null;
  if ((m = /^Downloading the small model: (\d+) of (\d+) MB$/.exec(text))) return t('Downloading the small model: {a} of {b}', { a: mb(m[1]), b: mb(m[2]) });
  if ((m = /^Downloading the language model: (\d+) of (\d+) MB$/.exec(text))) return t('Downloading the language model: {a} of {b}', { a: mb(m[1]), b: mb(m[2]) });
  if ((m = /^Downloading llama\.cpp: (\d+) of (\d+) MB$/.exec(text))) return t('Downloading llama.cpp: {a} of {b}', { a: mb(m[1]), b: mb(m[2]) });
  if ((m = /^Unpacking (.+)$/.exec(text))) return t('Unpacking {name}', { name: m[1] });
  if ((m = /^Not enough disk space for (the small model|the language model|llama\.cpp) \((\d+) MB\)\.$/.exec(text))) {
    const what = m[1] === 'the small model' ? t('the small model') : m[1] === 'the language model' ? t('the language model') : 'llama.cpp';
    return t('Not enough disk space for {what} ({size}).', { what, size: mb(m[2]) });
  }
  if ((m = /^Sets itself up the first time you type in a text box \(it downloads about (\d+(?:\.\d)?) GB\)$/.exec(text))) return t('Sets itself up the first time you type in a text box (it downloads about {size})', { size: gb(m[1]) });
  if ((m = /^Waiting for memory: (\d+(?:\.\d)?) GB free, it needs (\d+(?:\.\d)?) GB$/.exec(text))) return t('Waiting for memory: {free} free, it needs {need}', { free: gb(m[1]), need: gb(m[2]) });
  switch (text) {
    case 'Checking the small model':
      return t('Checking the small model');
    case 'Checking the language model':
      return t('Checking the language model');
    case 'Looking for what an older small model has':
      return t('Looking for what an older small model has');
    case 'Looking for the language model on this computer':
      return t('Looking for the language model on this computer');
    case 'Taking llama.cpp from an earlier Hydor':
      return t('Taking llama.cpp from an earlier Hydor');
    case 'Getting ready':
      return t('Getting ready');
    case 'Loading the language models':
      return t('Loading the language models');
    case 'Turned off in the settings':
      return t('Turned off in the settings');
    case 'Starts when you type, and stops after half an hour without a suggestion':
    case 'Starts when you type, and stops after a few idle minutes':
      return t('Starts when you type, and stops after a while without a suggestion');
    case 'Word suggestions are off on this computer (GRAYLING=off)':
      return t('Word suggestions are off on this computer (GRAYLING=off)');
    case "Grayling's engine stopped. It will start again.":
      return t("Grayling's engine stopped. It will start again.");
    case "Grayling's engine did not answer in time.":
      return t("Grayling's engine did not answer in time.");
    case "Grayling's engine could not be started.":
      return t("Grayling's engine could not be started.");
    case 'Grayling’s engine said something that was not understood. Update Grayling.':
    case "Grayling's engine said something that was not understood. Update Grayling.":
      return t("Grayling's engine said something that was not understood. Update Grayling.");
    default:
      return text;
  }
}

/** What the download under way is, in words. */
export function downloading(what: SetupWhat | undefined): string {
  switch (what) {
    case 'small':
      return t('Downloading the small model');
    case 'llm':
      return t('Downloading the language model');
    case 'llama':
      return t('Downloading llama.cpp');
    default:
      return t('Downloading what it needs');
  }
}

/** Why a program is off, in words. */
export function whyOff(why: Why | string | undefined): string | undefined {
  switch (why) {
    case 'terminal':
      return t('Terminals are left alone');
    case 'editor':
      return t('Code editors complete code by themselves');
    case 'remote':
      return t('Remote desktops and virtual machines are left alone');
    case 'vm':
      return t('Virtual machines are left alone');
    case 'passwords':
      return t('Password managers are always left alone');
    case 'prompt':
      return t('Password prompts are always left alone');
    case 'lock':
      return t('The lock screen is always left alone');
    case 'own_suggestions':
      return t('Has grey words of its own');
    case 'spreadsheet':
      return t('Tab moves to the next cell in spreadsheets');
    case 'claimed':
      return t('Shows suggestions of its own');
    case 'left_out':
      return t('Left out by you');
    case 'own':
      return t('This is Grayling itself');
    default:
      return why; // a reason the pages do not know: as the app says it
  }
}

/** Whether a program (its id) is Microsoft Edge: the one with grey words of its own whose switch is told in words. */
export const isEdge = (id: string) => /^(com\.microsoft\.edgemac|msedge|microsoft-edge)/i.test(id);

/** What to do about a program that has grey words of its own: turn them off there; for Edge, where (its own names of its menus). */
export function turnOffThere(id: string): string[] {
  const lines = [t('It has grey words of its own. Turn them off there before you let Grayling in.')];
  if (isEdge(id)) lines.push(t('In Edge: Settings → Languages → Use text prediction.'));
  return lines;
}

/** A problem the app found, in words: by its kind, with what it is about; the app's own sentence for a kind not known here. */
export function problemText(p: Problem): string {
  const name = p.name ?? '';
  switch (p.kind) {
    case 'hotkey':
      return t('Another program is using the {name} key, so Grayling cannot take suggestions with it. Close that program, or choose another key in Settings.', { name });
    case 'elevated':
      return t('{name} runs as administrator, so Windows does not let Grayling read it. Leave it out, or run Grayling as administrator too.', { name });
    case 'secure-desktop':
      return t('Grayling cannot read the sign-in, permission and lock screens. That is on purpose.');
    case 'accessibility':
      return t('Windows’ accessibility service did not start, so Grayling cannot read text boxes. Restarting the computer usually fixes it.');
    case 'hung':
      return t('{name} is not answering, so Grayling waits for it.', { name });
    case 'overlay':
      return t('Grayling cannot draw its grey words on this computer.');
    case 'loop':
      return t('Suggestions stopped and could not start again. Quit Grayling and open it again.');
    case 'autostart':
      return t('Grayling could not be set up to start at sign-in.');
    default:
      return p.text;
  }
}

/** The problems the pages show: not those that have a banner of their own (permission, input, host), nor what is by design (the lock screens) or passes (a program that hangs). */
export const visibleProblems = (list: Problem[]) => list.filter((p) => !['permission', 'input', 'host', 'secure-desktop', 'hung'].includes(p.kind));

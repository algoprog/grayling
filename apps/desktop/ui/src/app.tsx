import { Confirmer, Toasts } from './components/ui';
import { Welcome } from './welcome/Welcome';
import { Settings } from './settings/Settings';

export function App({ kind }: { kind: 'welcome' | 'settings' }) {
  return (
    <>
      {kind === 'welcome' ? <Welcome /> : <Settings />}
      <Toasts />
      <Confirmer />
    </>
  );
}

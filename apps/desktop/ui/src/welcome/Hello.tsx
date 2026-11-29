import { Logo } from '../components/icons';
import { t } from '../i18n';
import { TypingLine } from './TypingLine';

export function Hello() {
  return (
    <div class="step step-hello">
      <Logo size={84} />
      <h1 class="hello-title" tabIndex={-1}>
        {t('Small grey words that swim ahead of your cursor.')}
      </h1>
      <TypingLine />
    </div>
  );
}

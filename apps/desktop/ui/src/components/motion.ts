import { useEffect, useState } from 'preact/hooks';

/** Whether the system asks for less motion: what moves then stands still (and shows its last picture). */
export function useReducedMotion(): boolean {
  const mq = typeof matchMedia === 'function' ? matchMedia('(prefers-reduced-motion: reduce)') : null;
  const [reduced, set] = useState(!!mq?.matches);
  useEffect(() => {
    if (!mq) return;
    const f = () => set(mq.matches);
    mq.addEventListener('change', f);
    return () => mq.removeEventListener('change', f);
  }, []);
  return reduced;
}

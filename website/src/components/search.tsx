'use client';

import type { SharedProps } from 'fumadocs-ui/contexts/search';
import { lazy, Suspense, useEffect, useRef } from 'react';

const SearchDialog = lazy(() => import('@/components/search-dialog'));

export default function LazySearchDialog(props: SharedProps) {
  const triggerRef = useRef<HTMLElement | null>(null);
  const wasOpen = useRef(false);

  useEffect(() => {
    if (props.open && !wasOpen.current) {
      const active = document.activeElement;
      triggerRef.current =
        active instanceof HTMLElement && active !== document.body ? active : null;
    } else if (!props.open && wasOpen.current) {
      const trigger = triggerRef.current;
      triggerRef.current = null;
      if (trigger?.isConnected) {
        requestAnimationFrame(() => {
          if (!props.open) trigger.focus({ preventScroll: true });
        });
      }
    }
    wasOpen.current = props.open;
  }, [props.open]);

  if (!props.open) return null;
  return (
    <Suspense fallback={null}>
      <SearchDialog {...props} />
    </Suspense>
  );
}

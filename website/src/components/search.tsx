'use client';

import type { SharedProps } from 'fumadocs-ui/contexts/search';
import { lazy, Suspense } from 'react';

const SearchDialog = lazy(() => import('@/components/search-dialog'));

export default function LazySearchDialog(props: SharedProps) {
  if (!props.open) return null;
  return (
    <Suspense fallback={null}>
      <SearchDialog {...props} />
    </Suspense>
  );
}

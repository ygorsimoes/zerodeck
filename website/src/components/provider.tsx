'use client';

import { navigate } from 'astro:transitions/client';
import { RootProvider } from 'fumadocs-ui/provider/astro';
import { type ReactNode, useEffect } from 'react';
import SearchDialog from '@/components/search';

export interface ProviderProps {
  pathname: string;
  params: Record<string, string | undefined>;
  children?: ReactNode;
}

export function Provider({ pathname, params, children }: ProviderProps) {
  useEffect(() => {
    document.documentElement.dataset.zdHydrated = 'true';
  }, []);

  return (
    <RootProvider
      pathname={pathname}
      params={params}
      navigate={navigate}
      theme={{ defaultTheme: 'dark', enableSystem: false }}
      search={{ SearchDialog }}
    >
      {children}
    </RootProvider>
  );
}

'use client';

import type { MarkdownRendererSerializedOptions } from '@fumadocs/local-md';
import { rendererFromSerialized } from '@fumadocs/local-md/client';
import { type SerializedPageTree, useFumadocsLoader } from 'fumadocs-core/source/client';
import { DocsLayout } from 'fumadocs-ui/layouts/docs';
import { DocsBody, DocsDescription, DocsPage, DocsTitle } from 'fumadocs-ui/layouts/docs/page';
import { useMemo } from 'react';
import { getMDXComponents } from '@/components/mdx';
import { Provider, type ProviderProps } from '@/components/provider';
import { baseOptions } from '@/lib/layout.shared';

export interface DocsProps extends ProviderProps {
  tree: SerializedPageTree;
  title: string;
  description?: string;
  render: MarkdownRendererSerializedOptions;
}

export function Docs({ tree, title, description, render, ...props }: DocsProps) {
  const data = useFumadocsLoader({ tree });
  const renderer = useMemo(() => rendererFromSerialized(render), [render]);
  const { body, toc } = renderer.renderSync(getMDXComponents());

  return (
    <Provider {...props}>
      <DocsLayout {...baseOptions()} tree={data.tree}>
        <DocsPage
          toc={toc}
          breadcrumb={{ className: 'zd-breadcrumb' }}
          footer={{ className: 'zd-pagination' }}
        >
          <DocsTitle className="zd-docs-title">{title}</DocsTitle>
          {description && (
            <DocsDescription className="zd-docs-description">{description}</DocsDescription>
          )}
          <DocsBody className="zd-docs-body">{body}</DocsBody>
        </DocsPage>
      </DocsLayout>
    </Provider>
  );
}

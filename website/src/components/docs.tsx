'use client';

import type { MarkdownRendererSerializedOptions } from '@fumadocs/local-md';
import { rendererFromSerialized } from '@fumadocs/local-md/client';
import { getBreadcrumbItemsFromPath } from 'fumadocs-core/breadcrumb';
import { type SerializedPageTree, useFumadocsLoader } from 'fumadocs-core/source/client';
import { useTreeContext, useTreePath } from 'fumadocs-ui/contexts/tree';
import { DocsLayout } from 'fumadocs-ui/layouts/docs';
import {
  type BreadcrumbProps,
  DocsBody,
  DocsDescription,
  DocsPage,
  DocsTitle,
} from 'fumadocs-ui/layouts/docs/page';
import { Fragment, type ReactNode, useMemo } from 'react';
import { getMDXComponents } from '@/components/mdx';
import { Provider, type ProviderProps } from '@/components/provider';
import { baseOptions } from '@/lib/layout.shared';
import { DOCS_BASE_URL } from '@/lib/urls';

const GITHUB_BLOB_ROOT = 'https://github.com/ygorsimoes/zerodeck/blob/main/';
const DOCS_ROOT_URL = `${DOCS_BASE_URL}/`;

function breadcrumbKey(name: ReactNode): string {
  if (typeof name === 'string' || typeof name === 'number') return String(name);
  if (name && typeof name === 'object' && 'props' in name) {
    const props = (name as { props?: unknown }).props as
      | { children?: unknown; dangerouslySetInnerHTML?: { __html?: unknown } }
      | undefined;
    const html = props?.dangerouslySetInnerHTML?.__html;
    if (typeof html === 'string') return html;
    if (typeof props?.children === 'string') return props.children;
  }
  return 'item';
}

function DocsBreadcrumb({ className }: BreadcrumbProps) {
  const path = useTreePath();
  const { root } = useTreeContext();
  const items = useMemo(
    () => [
      { name: 'Documentation', url: DOCS_ROOT_URL },
      ...getBreadcrumbItemsFromPath(root, path, { includeRoot: false }),
    ],
    [path, root],
  );

  return (
    <nav
      aria-label="Breadcrumb"
      className={`flex items-center gap-1.5 text-sm text-fd-muted-foreground ${className ?? ''}`}
    >
      {items.map((item, index) => {
        const url = typeof item.url === 'string' ? item.url : undefined;
        return (
          <Fragment key={`${url ?? 'section'}:${breadcrumbKey(item.name)}`}>
            {index > 0 && (
              <svg
                xmlns="http://www.w3.org/2000/svg"
                width="24"
                height="24"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
                className="size-3.5 shrink-0"
                aria-hidden="true"
              >
                <path d="m9 18 6-6-6-6" />
              </svg>
            )}
            {url ? (
              <a href={url} className="truncate transition-colors hover:text-fd-foreground">
                {item.name}
              </a>
            ) : (
              <span className="truncate font-medium text-fd-primary">{item.name}</span>
            )}
          </Fragment>
        );
      })}
    </nav>
  );
}

export interface DocsProps extends ProviderProps {
  tree: SerializedPageTree;
  title: string;
  description?: string;
  sourcePath?: string;
  render: MarkdownRendererSerializedOptions;
}

export function Docs({ tree, title, description, sourcePath, render, ...props }: DocsProps) {
  const data = useFumadocsLoader({ tree });
  const renderer = useMemo(() => rendererFromSerialized(render), [render]);
  const { body, toc } = renderer.renderSync(getMDXComponents());
  const sourceUrl = sourcePath ? `${GITHUB_BLOB_ROOT}${sourcePath}` : undefined;

  return (
    <Provider {...props}>
      <DocsLayout {...baseOptions()} tree={data.tree}>
        <DocsPage
          toc={toc}
          slots={{ breadcrumb: DocsBreadcrumb }}
          breadcrumb={{ className: 'zd-breadcrumb' }}
          footer={{ className: 'zd-pagination' }}
        >
          <div className="zd-docs-heading">
            <DocsTitle className="zd-docs-title">{title}</DocsTitle>
            {sourceUrl && (
              <a
                className="zd-docs-source"
                href={sourceUrl}
                target="_blank"
                rel="noreferrer noopener"
              >
                <svg
                  xmlns="http://www.w3.org/2000/svg"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="2"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  aria-hidden="true"
                >
                  <path d="M12 20h9" />
                  <path d="M16.5 3.5a2.121 2.121 0 0 1 3 3L7 19l-4 1 1-4Z" />
                </svg>
                Edit on GitHub
              </a>
            )}
          </div>
          {description && (
            <DocsDescription className="zd-docs-description">{description}</DocsDescription>
          )}
          <DocsBody className="zd-docs-body">{body}</DocsBody>
        </DocsPage>
      </DocsLayout>
    </Provider>
  );
}

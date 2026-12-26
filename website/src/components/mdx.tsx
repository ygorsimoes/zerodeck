'use client';

import { DocsBody } from 'fumadocs-ui/layouts/docs/page';
import defaultMdxComponents from 'fumadocs-ui/mdx';
import type { MDXComponents } from 'mdx/types';
import {
  type ComponentPropsWithoutRef,
  type ElementType,
  useEffect,
  useRef,
  useState,
} from 'react';

type HeadingTag = 'h1' | 'h2' | 'h3' | 'h4' | 'h5' | 'h6';
type AnchorHeadingProps = ComponentPropsWithoutRef<'h2'> & { as: HeadingTag };

function AnchorHeading({ as, id, className, children, ...props }: AnchorHeadingProps) {
  const [copied, setCopied] = useState(false);
  const resetTimer = useRef<number | undefined>(undefined);
  const Component = as as ElementType;

  useEffect(
    () => () => {
      if (resetTimer.current !== undefined) window.clearTimeout(resetTimer.current);
    },
    [],
  );

  async function copyAnchor() {
    if (!id) return;
    const url = new URL(window.location.href);
    url.hash = id;
    let ok = false;
    try {
      await navigator.clipboard.writeText(url.href);
      ok = true;
    } catch {
      ok = false;
    }
    if (!ok) return;
    setCopied(true);
    if (resetTimer.current !== undefined) window.clearTimeout(resetTimer.current);
    resetTimer.current = window.setTimeout(() => {
      resetTimer.current = undefined;
      setCopied(false);
    }, 2000);
  }

  return (
    <div className="zd-anchor-heading" data-heading-anchor={id ?? undefined}>
      <Component id={id} className={className} {...props}>
        {id ? (
          <a data-card href={`#${id}`}>
            {children}
          </a>
        ) : (
          children
        )}
      </Component>
      {id && (
        <button
          type="button"
          className="zd-anchor-button"
          aria-label={copied ? 'Copied anchor link' : 'Copy anchor link'}
          aria-live="polite"
          onClick={() => {
            void copyAnchor();
          }}
        >
          {copied ? (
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
              <path d="M20 6 9 17l-5-5" />
            </svg>
          ) : (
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
              <path d="m11 6 1.5-1.5a5 5 0 0 1 8.415 3.51A5 5 0 0 1 19.5 11.5L18 13" />
              <path d="m13 18-1.5 1.5a5 5 0 0 1-8.415-3.51A5 5 0 0 1 4.5 12.5L6 11" />
              <path d="m9 15 6-6" />
            </svg>
          )}
        </button>
      )}
    </div>
  );
}

const heading = (as: HeadingTag) => (props: ComponentPropsWithoutRef<'h2'>) => (
  <AnchorHeading as={as} {...props} />
);

export function getMDXComponents(components?: MDXComponents) {
  return {
    ...defaultMdxComponents,
    h1: heading('h1'),
    h2: heading('h2'),
    h3: heading('h3'),
    h4: heading('h4'),
    h5: heading('h5'),
    h6: heading('h6'),
    ...components,
  } satisfies MDXComponents;
}

export default getMDXComponents({ wrapper: DocsBody });

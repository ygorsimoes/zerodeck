/**
 * Rewrites links in generated documentation copies without changing the canonical files.
 * Relative `.md` links become site routes; relative assets become public `/docs/assets` URLs.
 */
interface MarkdownNode {
  type?: string;
  url?: string;
  children?: MarkdownNode[];
}

export function rewriteLinks() {
  return (tree: MarkdownNode, file: { path?: string; history?: string[] }) => {
    const filePath = String(file.path ?? file.history?.[0] ?? '').replaceAll('\\', '/');
    const marker = '/.generated/content/docs/';
    const relativeFile = filePath.includes(marker)
      ? filePath.slice(filePath.indexOf(marker) + marker.length)
      : '';
    const base = (process.env.BASE_PATH || '/zerodeck').replace(/\/$/, '');

    const visit = (node: MarkdownNode) => {
      if (!node || typeof node !== 'object') return;
      if ((node.type === 'link' || node.type === 'image') && typeof node.url === 'string') {
        let url = node.url;
        if (!/^(?:[a-z][a-z0-9+.-]*:|#|\/)/i.test(url)) {
          if (url.endsWith('.md') || url.includes('.md#')) {
            const [pathname = '', anchor] = url.split('#');
            const baseDir = relativeFile.includes('/')
              ? relativeFile.slice(0, relativeFile.lastIndexOf('/'))
              : '';
            const parts = [...baseDir.split('/'), ...pathname.split('/')].filter(Boolean);
            const resolved = [];
            for (const part of parts) {
              if (part === '.') continue;
              if (part === '..') resolved.pop();
              else resolved.push(part);
            }
            const route = resolved
              .join('/')
              .replace(/\.md$/, '')
              .replace(/(^|\/)index$/, '');
            url = `${base}/docs/${route ? `${route}/` : ''}${anchor ? `#${anchor}` : ''}`;
          } else if (url.includes('assets/')) {
            const name = url.slice(url.lastIndexOf('/') + 1);
            url = `${base}/docs/assets/${name}`;
          } else {
            url = `https://github.com/ygorsimoes/zerodeck/blob/main/docs/${url.replace(/^(\.\.\/)+/, '')}`;
          }
          node.url = url;
        }
      }
      if (Array.isArray(node.children)) for (const child of node.children) visit(child);
    };
    visit(tree);
  };
}

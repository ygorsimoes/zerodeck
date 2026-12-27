export interface MarkdownOptions {
  skipFirstH1?: boolean;
  resolveLink?: (url: string) => string;
}

function escapeHtml(value: string): string {
  return value
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;');
}

function slugify(value: string): string {
  const plain = value
    .replace(/`([^`]+)`/g, '$1')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/[*_~]/g, '');
  const slug = plain
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s-]/gu, '')
    .trim()
    .replace(/\s+/g, '-')
    .replace(/-+/g, '-');
  return slug || 'section';
}

function isExternalUrl(url: string): boolean {
  return /^(?:[a-z][a-z0-9+.-]*:|\/\/)/i.test(url);
}

function isSafeLinkUrl(url: string): boolean {
  if (/^(?:https?:|mailto:)/i.test(url)) return true;
  if (url.startsWith('#')) return true;
  if (url.startsWith('/')) return !url.startsWith('//');
  return !/^[a-z][a-z0-9+.-]*:/i.test(url);
}

function renderInline(text: string, options: MarkdownOptions): string {
  let result = '';
  let index = 0;
  while (index < text.length) {
    const char = text[index] ?? '';
    if (char === '`') {
      const end = text.indexOf('`', index + 1);
      if (end !== -1) {
        result += `<code>${escapeHtml(text.slice(index + 1, end))}</code>`;
        index = end + 1;
        continue;
      }
    }
    if (char === '[') {
      const match = /^\[([^\]]+)\]\(([^)\s]+)\)/.exec(text.slice(index));
      if (match) {
        const label = renderInline(match[1] ?? '', options);
        const rawUrl = match[2] ?? '';
        const url = options.resolveLink ? options.resolveLink(rawUrl) : rawUrl;
        if (!isSafeLinkUrl(url)) {
          result += label;
          index += match[0].length;
          continue;
        }
        const external = isExternalUrl(url);
        result += `<a href="${escapeHtml(url)}"${external ? ' rel="noopener noreferrer"' : ''}>${label}</a>`;
        index += match[0].length;
        continue;
      }
    }
    if (char === '<') {
      const match = /^<((?:https?|mailto):[^>]+)>/.exec(text.slice(index));
      if (match) {
        const url = match[1] ?? '';
        result += `<a href="${escapeHtml(url)}" rel="noopener noreferrer">${escapeHtml(url)}</a>`;
        index += match[0].length;
        continue;
      }
    }
    if (char === '*' && text[index + 1] === '*') {
      const end = text.indexOf('**', index + 2);
      if (end !== -1) {
        const inner = renderInline(text.slice(index + 2, end), options);
        result += `<strong>${inner}</strong>`;
        index = end + 2;
        continue;
      }
    }
    result += escapeHtml(char);
    index += 1;
  }
  return result;
}

function leadingSpaces(line: string): number {
  return line.length - line.trimStart().length;
}

export function renderMarkdown(markdown: string, options: MarkdownOptions = {}): string {
  const lines = markdown.replace(/\r\n?/g, '\n').split('\n');
  const usedIds = new Map<string, number>();
  let skippedH1 = false;
  let index = 0;

  const uniqueId = (value: string): string => {
    const base = slugify(value);
    const count = usedIds.get(base) ?? 0;
    usedIds.set(base, count + 1);
    return count === 0 ? base : `${base}-${count + 1}`;
  };

  const startsBlock = (line: string): boolean =>
    /^\s*$/.test(line) ||
    /^#{1,6}\s+/.test(line) ||
    /^\s*```/.test(line) ||
    /^\s*(?:[-*+]|\d+\.)\s+/.test(line) ||
    /^\s*>/.test(line) ||
    /^\s*(?:-{3,}|\*{3,}|_{3,})\s*$/.test(line);

  const parseList = (start: number, indent: number): { html: string; next: number } => {
    const first = lines[start] ?? '';
    const ordered = /^\s*\d+\.\s+/.test(first);
    const items: string[] = [];
    let cursor = start;

    while (cursor < lines.length) {
      const line = lines[cursor] ?? '';
      if (!line.trim()) {
        let next = cursor + 1;
        while (next < lines.length && !(lines[next] ?? '').trim()) next += 1;
        const candidate = lines[next] ?? '';
        const match = /^(\s*)(?:[-*+]|\d+\.)\s+/.exec(candidate);
        if (match && match[1]?.length === indent) {
          cursor = next;
          continue;
        }
        break;
      }
      const match = /^(\s*)(?:[-*+]|\d+\.)\s+(.*)$/.exec(line);
      if (!match || match[1]?.length !== indent) break;

      let content = match[2] ?? '';
      cursor += 1;
      while (cursor < lines.length) {
        const nextLine = lines[cursor] ?? '';
        if (!nextLine.trim()) break;
        const nextMatch = /^(\s*)(?:[-*+]|\d+\.)\s+/.exec(nextLine);
        if (nextMatch) break;
        if (leadingSpaces(nextLine) > indent) {
          content += ` ${nextLine.trim()}`;
          cursor += 1;
        } else {
          break;
        }
      }

      let childHtml = '';
      if (cursor < lines.length) {
        const childMatch = /^(\s*)(?:[-*+]|\d+\.)\s+/.exec(lines[cursor] ?? '');
        if (childMatch && (childMatch[1]?.length ?? 0) > indent) {
          const child = parseList(cursor, childMatch[1]?.length ?? indent);
          childHtml = child.html;
          cursor = child.next;
        }
      }
      items.push(`<li>${renderInline(content, options)}${childHtml}</li>`);
    }

    const tag = ordered ? 'ol' : 'ul';
    return { html: `<${tag}>${items.join('')}</${tag}>`, next: cursor };
  };

  const blocks: string[] = [];
  while (index < lines.length) {
    const line = lines[index] ?? '';
    if (!line.trim()) {
      index += 1;
      continue;
    }
    if (/^\s*```/.test(line)) {
      const code: string[] = [];
      index += 1;
      while (index < lines.length && !/^\s*```/.test(lines[index] ?? '')) {
        code.push(lines[index] ?? '');
        index += 1;
      }
      if (index < lines.length) index += 1;
      blocks.push(`<pre tabindex="0"><code>${escapeHtml(code.join('\n'))}</code></pre>`);
      continue;
    }
    const heading = /^(#{1,6})\s+(.*)$/.exec(line);
    if (heading) {
      const level = heading[1]?.length ?? 2;
      const content = heading[2] ?? '';
      index += 1;
      if (level === 1 && options.skipFirstH1 && !skippedH1) {
        skippedH1 = true;
        continue;
      }
      const renderedLevel = level === 1 ? 2 : level;
      const headingText = content.replace(/^\[([^\]]+)\]$/, '$1');
      const id = uniqueId(headingText);
      blocks.push(
        `<h${renderedLevel} id="${id}">${renderInline(headingText, options)}</h${renderedLevel}>`,
      );
      continue;
    }
    if (/^\s*(?:-{3,}|\*{3,}|_{3,})\s*$/.test(line)) {
      blocks.push('<hr />');
      index += 1;
      continue;
    }
    if (/^\s*>/.test(line)) {
      const quote: string[] = [];
      while (index < lines.length && /^\s*>/.test(lines[index] ?? '')) {
        quote.push((lines[index] ?? '').replace(/^\s*>\s?/, ''));
        index += 1;
      }
      blocks.push(`<blockquote><p>${renderInline(quote.join(' '), options)}</p></blockquote>`);
      continue;
    }
    const listMatch = /^(\s*)(?:[-*+]|\d+\.)\s+/.exec(line);
    if (listMatch) {
      const result = parseList(index, listMatch[1]?.length ?? 0);
      blocks.push(result.html);
      index = result.next;
      continue;
    }
    const paragraph: string[] = [line.trim()];
    index += 1;
    while (index < lines.length && !startsBlock(lines[index] ?? '')) {
      paragraph.push((lines[index] ?? '').trim());
      index += 1;
    }
    blocks.push(`<p>${renderInline(paragraph.join(' '), options)}</p>`);
  }
  return blocks.join('\n');
}

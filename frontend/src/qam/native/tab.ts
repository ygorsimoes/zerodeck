/** The single ZeroDeck tab and its visibility contract. */

/** Shape of the ZeroDeck tab injected into Steam's QAM tab list. */
export interface NativeQamTab {
  id: string;
  title: string;
  content: unknown;
  qAMVisibilitySetter?: (visible: boolean) => void;
}

/** Content and visibility callback used to build the ZeroDeck tab. */
export interface ZeroDeckTabOptions {
  content?: unknown;
  onVisibility?: (visible: boolean) => void;
}

/** Creates the single ZeroDeck tab with its stable id and optional visibility setter. */
export function createZeroDeckTab(options: ZeroDeckTabOptions = {}): NativeQamTab {
  const tab: NativeQamTab = {
    id: 'zerodeck-qam',
    title: 'ZeroDeck',
    content: options.content ?? null,
  };
  if (options.onVisibility) {
    tab.qAMVisibilitySetter = options.onVisibility;
  }
  return tab;
}

function idOf(value: unknown): string | undefined {
  if (value === null || typeof value !== 'object') return undefined;
  const id = (value as { id?: unknown }).id;
  return typeof id === 'string' ? id : undefined;
}

/** Appends the tab unless the same id is already present. Never mutates the input. */
export function appendTab(tabs: unknown[], tab: NativeQamTab): unknown[] {
  if (!Array.isArray(tabs)) throw new Error('QAM tabs must be an array');
  const copy = [...tabs];
  if (copy.some((item) => idOf(item) === tab.id)) return copy;
  copy.push(tab);
  return copy;
}

/** Removes only the ZeroDeck tab. */
export function removeTab(tabs: unknown[], id: string): unknown[] {
  if (!Array.isArray(tabs)) return [];
  return tabs.filter((item) => idOf(item) !== id);
}

/** Whether the array contains a tab object with the given id; non-arrays return false. */
export function hasTab(tabs: unknown[], id: string): boolean {
  return Array.isArray(tabs) && tabs.some((item) => idOf(item) === id);
}

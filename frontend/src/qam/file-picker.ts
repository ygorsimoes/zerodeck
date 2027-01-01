/**
 * Clean-room file picker for the public `@decky/api` `openFilePicker` contract.
 *
 * The picker only browses directories through the daemon's path-jailed `utilities/filepicker`
 * route. Filters run locally on the returned entries, and the resolved identity comes from the
 * listing, never from caller input.
 */

import { focusElement } from './focus.ts';
import { surfaceDocument, surfaceWindow } from './surface-context.ts';

/** `@decky/api` `FileSelectionType`: 0 selects a file, 1 a folder. */
export const FILE_SELECTION = 0;
/** `@decky/api` `FileSelectionType` value selecting a folder instead of a file. */
export const FOLDER_SELECTION = 1;

/** One directory entry as returned by the daemon; `realpath` is canonical target identity. */
export interface PickerEntry {
  name: string;
  path: string;
  realpath: string;
  isdir: boolean;
  size: number;
  modified: number;
}

/** One path-jailed directory listing, flagged when the daemon truncated the entries. */
export interface PickerListing {
  path: string;
  realpath: string;
  files: PickerEntry[];
  truncated: boolean;
}

/** Caller options for opening the picker; filters run locally on listed entries. */
export interface FilePickerRequest {
  select: number;
  startPath: string;
  includeFiles?: boolean;
  includeFolders?: boolean;
  filter?: RegExp | ((file: PickerEntry) => boolean);
  extensions?: string[];
  showHiddenFiles?: boolean;
  allowAllFiles?: boolean;
  max?: number;
}

/** Resolved selection identity taken from the daemon listing, never from caller input. */
export interface FilePickerResult {
  path: string;
  realpath: string;
}

/** Host dependencies for the dialog: daemon listing call plus injectable DOM for tests. */
export interface FilePickerDeps {
  /** Calls `utilities/filepicker` on the authenticated WebSocket router. */
  list(query: Record<string, unknown>): Promise<PickerListing>;
  /** Injected in tests; defaults to the page document. */
  document?: Document;
  /** Injected in tests; defaults to `window`. */
  window?: Window;
  /** Instance that opened the dialog; lets teardown cancel only its own dialogs. */
  owner?: object;
}

/** Builds the wire query for one directory, preserving the caller's options. */
export function pickerQuery(
  request: FilePickerRequest,
  currentPath: string,
): Record<string, unknown> {
  return {
    path: currentPath,
    include_files: request.includeFiles ?? true,
    include_folders: request.includeFolders ?? true,
    extensions: request.extensions ?? [],
    show_hidden: request.showHiddenFiles ?? false,
    max_entries: request.max ?? undefined,
  };
}

function extensionOf(name: string): string {
  const index = name.lastIndexOf('.');
  return index <= 0 ? '' : name.slice(index).toLowerCase();
}

/** Applies the caller's JavaScript-side filters; directories always stay navigable. */
export function visibleEntries(request: FilePickerRequest, entries: PickerEntry[]): PickerEntry[] {
  const extensions = (request.extensions ?? []).map((extension) =>
    extension.startsWith('.') ? extension.toLowerCase() : `.${extension.toLowerCase()}`,
  );
  const allowAll = request.allowAllFiles ?? false;
  return entries.filter((entry) => {
    if (entry.isdir) {
      return request.includeFolders ?? true;
    }
    if (!(request.includeFiles ?? true)) return false;
    if (!allowAll && extensions.length > 0) {
      if (!extensions.includes(extensionOf(entry.name))) return false;
    }
    if (request.filter instanceof RegExp) {
      if (!request.filter.test(entry.name)) return false;
    } else if (typeof request.filter === 'function') {
      if (!request.filter(entry)) return false;
    }
    return true;
  });
}

/** Whether clicking `entry` may resolve the request; folder mode never selects a file. */
export function isSelectable(request: FilePickerRequest, entry: PickerEntry): boolean {
  return entry.isdir || request.select !== FOLDER_SELECTION;
}

function abortError(): Error {
  const error = new Error('file picker cancelled');
  error.name = 'AbortError';
  return error;
}

interface ActivePicker {
  readonly owner: object | undefined;
  readonly cancel: () => void;
  readonly focus: () => void;
}

/** Open dialogs, so their owner or a host teardown can dismiss them. */
const activePickers = new Set<ActivePicker>();
const requestOwners = new WeakMap<FilePickerRequest, object>();
let currentPickerOwner: object | undefined;

function topmostPicker(): ActivePicker | undefined {
  let topmost: ActivePicker | undefined;
  for (const picker of activePickers) topmost = picker;
  return topmost;
}

function isVisibleControl(element: HTMLElement): boolean {
  const view = element.ownerDocument?.defaultView;
  for (let node: HTMLElement | null = element; node; node = node.parentElement) {
    if (node.hidden === true || node.hasAttribute?.('hidden')) return false;
    if (node.style?.display === 'none' || node.style?.visibility === 'hidden') return false;
    if (typeof view?.getComputedStyle === 'function') {
      const style = view.getComputedStyle(node);
      if (style.display === 'none' || style.visibility === 'hidden') return false;
    }
  }
  return true;
}

function focusableControls(panel: HTMLElement): HTMLElement[] {
  const selector = [
    'button:not([disabled]):not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
    '[href]:not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
    '[tabindex]:not([tabindex="-1"]):not([disabled]):not([aria-disabled="true"]):not([hidden])',
  ].join(', ');
  return [...panel.querySelectorAll<HTMLElement>(selector)].filter(isVisibleControl);
}

function restorePickerFocus(previous: HTMLElement | null, document: Document): void {
  const candidates = [
    previous && previous !== document.body ? previous : null,
    document.querySelector<HTMLElement>('[data-testid="zerodeck-qam-toggle"]'),
    document.querySelector<HTMLElement>('[data-testid="zerodeck-qam-native-landing"] button'),
    document.getElementById('zerodeck-qam-panel'),
  ];
  for (const candidate of candidates) {
    if (candidate && focusElement(candidate)) return;
  }
}

/**
 * Associates an owner with the picker call to follow, including async wrappers that open the
 * picker after an await but still forward the same request object.
 */
export function bindPickerRequestOwner(request: FilePickerRequest, owner?: object): void {
  const resolved = owner ?? currentPickerOwner;
  if (resolved) requestOwners.set(request, resolved);
}

/** Runs a picker-opening call with an owner, restoring the previous owner on return. */
export function runWithPickerOwner<T>(owner: object | undefined, run: () => T): T {
  const previous = currentPickerOwner;
  currentPickerOwner = owner;
  try {
    return run();
  } finally {
    currentPickerOwner = previous;
  }
}

/**
 * Cancels open pickers. With an owner, only that plugin/instance's dialogs are dismissed; without
 * an owner (host teardown), every open picker is dismissed.
 */
export function cancelActivePickers(owner?: object): void {
  for (const picker of [...activePickers]) {
    if (owner === undefined || picker.owner === owner) {
      picker.cancel();
    }
  }
}

/**
 * Opens the picker dialog. Directories navigate; in file mode a file click resolves, in folder mode
 * the confirm button resolves the current directory. Cancel and Escape reject with `AbortError`.
 */
export function openFilePicker(
  request: FilePickerRequest,
  deps: FilePickerDeps,
): Promise<FilePickerResult> {
  const document = deps.document ?? surfaceDocument();
  const window = deps.window ?? surfaceWindow();
  const owner = deps.owner ?? requestOwners.get(request) ?? currentPickerOwner;

  return new Promise<FilePickerResult>((resolve, reject) => {
    let settled = false;
    let current = request.startPath || '';
    let listing: PickerListing | undefined;
    let loadId = 0;
    let navigating = false;
    let hasRendered = false;
    let registration: ActivePicker | undefined;
    const folderMode = request.select === FOLDER_SELECTION;
    const previousFocus = document.activeElement as HTMLElement | null;

    const overlay = document.createElement('div');
    overlay.setAttribute('role', 'dialog');
    overlay.setAttribute('aria-modal', 'true');
    overlay.setAttribute('aria-label', 'Select a file');
    overlay.style.cssText = [
      'position:fixed',
      'inset:0',
      'z-index:10004',
      'background:rgba(0,0,0,.65)',
      'display:flex',
      'align-items:center',
      'justify-content:center',
      'font:14px/1.4 sans-serif',
    ].join(';');

    const panel = document.createElement('div');
    panel.tabIndex = -1;
    panel.style.cssText = [
      'background:#1b2838',
      'color:#c6d4df',
      'border-radius:6px',
      'box-sizing:border-box',
      'min-width: min(420px, calc(100vw - 32px))',
      'max-width: min(70vw, calc(100vw - 32px))',
      'max-height:80vh',
      'display:flex',
      'flex-direction:column',
      'box-shadow:0 8px 24px rgba(0,0,0,.6)',
    ].join(';');

    const header = document.createElement('div');
    header.style.cssText = 'padding:12px;border-bottom:1px solid #2a475e;display:flex;gap:8px';
    const up = document.createElement('button');
    up.type = 'button';
    up.textContent = 'Up';
    const location = document.createElement('span');
    location.style.cssText =
      'flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;opacity:.8';
    header.append(up, location);

    const list = document.createElement('div');
    list.style.cssText = 'overflow:auto;padding:8px 12px;flex:1;min-height:180px';
    list.setAttribute('role', 'listbox');

    const notice = document.createElement('div');
    notice.style.cssText = 'padding:0 12px 8px;font-size:12px;opacity:.75';
    notice.setAttribute('role', 'status');

    const footer = document.createElement('div');
    footer.style.cssText =
      'padding:12px;border-top:1px solid #2a475e;display:flex;gap:8px;justify-content:flex-end';
    const cancel = document.createElement('button');
    cancel.type = 'button';
    cancel.textContent = 'Cancel';
    const confirm = document.createElement('button');
    confirm.type = 'button';
    confirm.textContent = folderMode ? 'Select folder' : 'Select';
    if (!folderMode) {
      // File mode resolves on the clicked file, so a "current directory" confirm is meaningless.
      confirm.style.display = 'none';
    }
    footer.append(cancel, confirm);

    const errorLine = document.createElement('div');
    errorLine.style.cssText = 'padding:0 12px 8px;font-size:12px;color:#f08a8a';

    panel.append(header, list, notice, errorLine, footer);
    overlay.append(panel);

    const focusCurrentRow = () => {
      const target =
        list.querySelector<HTMLElement>('button[data-entry-name]:not([disabled]):not([hidden])') ??
        panel;
      focusElement(target);
    };

    const close = (result?: FilePickerResult, error?: Error) => {
      if (settled) return;
      settled = true;
      const wasTopmost = registration ? topmostPicker() === registration : true;
      if (registration) activePickers.delete(registration);
      window.removeEventListener('keydown', onKeyDown, true);
      overlay.remove();
      if (wasTopmost) {
        const nextTopmost = topmostPicker();
        if (nextTopmost) nextTopmost.focus();
        else restorePickerFocus(previousFocus, document);
      }
      if (result) resolve(result);
      else reject(error ?? abortError());
    };
    const cancelDialog = () => close();

    const setNavigating = (value: boolean) => {
      navigating = value;
      up.disabled = value;
      confirm.disabled = value || !listing;
    };

    const render = () => {
      const active = document.activeElement as HTMLElement | null;
      const focusedEntryName =
        active && list.contains(active) ? active.getAttribute('data-entry-name') : null;
      const focusWasInList = Boolean(active && list.contains(active));
      list.textContent = '';
      location.textContent = listing?.path ?? current;
      notice.textContent = listing?.truncated ? 'Only the first entries are shown.' : '';
      confirm.disabled = navigating || !listing;
      const rowsByName = new Map<string, HTMLButtonElement>();
      let firstEnabled: HTMLButtonElement | null = null;
      for (const entry of visibleEntries(request, listing?.files ?? [])) {
        const row = document.createElement('button');
        row.type = 'button';
        row.setAttribute('data-entry-name', entry.name);
        row.textContent = entry.isdir ? `📁 ${entry.name}` : entry.name;
        row.style.cssText =
          'display:block;width:100%;text-align:left;background:transparent;color:inherit;border:0;padding:10px 6px;min-height:44px;box-sizing:border-box;cursor:pointer';
        // Folder mode resolves the current directory, so listing a file there must not select it.
        row.disabled = navigating || !isSelectable(request, entry);
        row.addEventListener('click', () => {
          if (entry.isdir) {
            void navigate(entry.path);
          } else if (!folderMode) {
            close({ path: entry.path, realpath: entry.realpath });
          }
        });
        list.append(row);
        if (!rowsByName.has(entry.name)) rowsByName.set(entry.name, row);
        if (!row.disabled && !firstEnabled) firstEnabled = row;
      }
      const preserved = focusedEntryName ? rowsByName.get(focusedEntryName) : undefined;
      const target =
        preserved && !preserved.disabled
          ? preserved
          : !hasRendered ||
              focusWasInList ||
              !active ||
              !active.isConnected ||
              !panel.contains(active)
            ? (firstEnabled ?? panel)
            : null;
      hasRendered = true;
      if (target) focusElement(target);
    };

    /**
     * Loads one directory. A rejected navigation (for example a parent outside the daemon's jail)
     * keeps the dialog open on the previous listing instead of dismissing it with an error.
     */
    const navigate = async (path: string) => {
      loadId += 1;
      const id = loadId;
      setNavigating(true);
      errorLine.textContent = '';
      try {
        const next = await deps.list(pickerQuery(request, path));
        // A slower earlier request must not replace the directory the user is now looking at.
        if (settled || id !== loadId) return;
        listing = next;
        current = next.path;
        navigating = false;
        setNavigating(false);
        render();
      } catch (err: unknown) {
        if (settled || id !== loadId) return;
        const error = err instanceof Error ? err : new Error(String(err));
        if (!listing) {
          close(undefined, error);
          return;
        }
        current = listing.path;
        errorLine.textContent = error.message;
      } finally {
        if (!settled && id === loadId) setNavigating(false);
      }
    };

    const onKeyDown = (event: KeyboardEvent) => {
      if (!registration || topmostPicker() !== registration) return;
      if (event.key === 'Escape') {
        event.preventDefault();
        // Keep underlying pickers and the QAM panel from also handling the same key press.
        event.stopPropagation();
        event.stopImmediatePropagation();
        close();
        return;
      }
      if (event.key !== 'Tab') return;
      event.preventDefault();
      event.stopPropagation();
      const controls = focusableControls(panel);
      if (controls.length === 0) {
        focusElement(panel);
        return;
      }
      const active = document.activeElement as HTMLElement | null;
      const index = active ? controls.indexOf(active) : -1;
      const nextIndex = event.shiftKey
        ? index <= 0
          ? controls.length - 1
          : index - 1
        : index === -1 || index >= controls.length - 1
          ? 0
          : index + 1;
      focusElement(controls[nextIndex]);
    };

    up.addEventListener('click', () => {
      if (!listing || navigating) return;
      const parent = listing.realpath.replace(/\/[^/]*$/, '');
      if (parent && parent !== listing.realpath) {
        void navigate(parent);
      }
    });
    cancel.addEventListener('click', () => close());
    confirm.addEventListener('click', () => {
      if (!folderMode || !listing) return;
      // Resolve the listing that was on screen when the user confirmed, not a later one.
      const confirmed = listing;
      close({ path: confirmed.path, realpath: confirmed.realpath });
    });

    registration = { owner, cancel: cancelDialog, focus: focusCurrentRow };
    activePickers.add(registration);
    document.body.append(overlay);
    window.addEventListener('keydown', onKeyDown, true);
    focusElement(panel);
    void navigate(current);
  });
}

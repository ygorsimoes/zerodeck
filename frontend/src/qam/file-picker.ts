/**
 * Clean-room file picker for the public `@decky/api` `openFilePicker` contract.
 *
 * The picker only browses directories through the daemon's path-jailed `utilities/filepicker`
 * route. Filters run locally on the returned entries, and the resolved identity comes from the
 * listing, never from caller input.
 */

/** `@decky/api` `FileSelectionType`: 0 selects a file, 1 a folder. */
export const FILE_SELECTION = 0;
export const FOLDER_SELECTION = 1;

export interface PickerEntry {
  name: string;
  path: string;
  realpath: string;
  isdir: boolean;
  size: number;
  modified: number;
}

export interface PickerListing {
  path: string;
  realpath: string;
  files: PickerEntry[];
  truncated: boolean;
}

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

export interface FilePickerResult {
  path: string;
  realpath: string;
}

export interface FilePickerDeps {
  /** Calls `utilities/filepicker` on the authenticated WebSocket router. */
  list(query: Record<string, unknown>): Promise<PickerListing>;
  /** Injected in tests; defaults to the page document. */
  document?: Document;
  /** Injected in tests; defaults to `window`. */
  window?: Window;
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

function abortError(): Error {
  const error = new Error('file picker cancelled');
  error.name = 'AbortError';
  return error;
}

/** Open dialogs, so a loader teardown can dismiss them instead of leaving a blocking overlay. */
const activePickers = new Set<() => void>();

/** Cancels every open picker; the pending promise rejects once with `AbortError`. */
export function cancelActivePickers(): void {
  for (const cancel of [...activePickers]) {
    cancel();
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
  const document = deps.document ?? globalThis.document;
  const window = deps.window ?? globalThis.window;

  return new Promise<FilePickerResult>((resolve, reject) => {
    let settled = false;
    let current = request.startPath || '';
    let listing: PickerListing | undefined;
    let loadId = 0;

    const overlay = document.createElement('div');
    overlay.setAttribute('role', 'dialog');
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
    panel.style.cssText = [
      'background:#1b2838',
      'color:#c6d4df',
      'border-radius:6px',
      'min-width:420px',
      'max-width:70vw',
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

    const footer = document.createElement('div');
    footer.style.cssText =
      'padding:12px;border-top:1px solid #2a475e;display:flex;gap:8px;justify-content:flex-end';
    const cancel = document.createElement('button');
    cancel.type = 'button';
    cancel.textContent = 'Cancel';
    const confirm = document.createElement('button');
    confirm.type = 'button';
    confirm.textContent = request.select === FOLDER_SELECTION ? 'Select folder' : 'Select';
    if (request.select !== FOLDER_SELECTION) {
      // File mode resolves on the clicked file, so a "current directory" confirm is meaningless.
      confirm.style.display = 'none';
    }
    footer.append(cancel, confirm);

    panel.append(header, list, footer);
    overlay.append(panel);

    const close = (result?: FilePickerResult, error?: Error) => {
      if (settled) return;
      settled = true;
      activePickers.delete(cancelDialog);
      window.removeEventListener('keydown', onKeyDown, true);
      overlay.remove();
      if (result) resolve(result);
      else reject(error ?? abortError());
    };
    const cancelDialog = () => close();

    const render = () => {
      list.textContent = '';
      location.textContent = listing?.path ?? current;
      for (const entry of visibleEntries(request, listing?.files ?? [])) {
        const row = document.createElement('button');
        row.type = 'button';
        row.textContent = entry.isdir ? `📁 ${entry.name}` : entry.name;
        row.style.cssText =
          'display:block;width:100%;text-align:left;background:transparent;color:inherit;border:0;padding:6px;cursor:pointer';
        row.addEventListener('click', () => {
          if (entry.isdir) {
            current = entry.path;
            void load();
          } else {
            close({ path: entry.path, realpath: entry.realpath });
          }
        });
        list.append(row);
      }
    };

    const load = async () => {
      loadId += 1;
      const id = loadId;
      try {
        const next = await deps.list(pickerQuery(request, current));
        // A slower earlier request must not replace the directory the user is now looking at.
        if (settled || id !== loadId) return;
        listing = next;
        render();
      } catch (err: unknown) {
        if (settled || id !== loadId) return;
        close(undefined, err instanceof Error ? err : new Error(String(err)));
      }
    };

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        // Keep the QAM panel underneath from also closing on the same key press.
        event.stopPropagation();
        close();
      }
    };

    up.addEventListener('click', () => {
      if (!listing) return;
      const parent = listing.realpath.replace(/\/[^/]*$/, '');
      if (parent && parent !== listing.realpath) {
        current = parent;
        void load();
      }
    });
    cancel.addEventListener('click', () => close());
    confirm.addEventListener('click', () => {
      if (listing) close({ path: listing.path, realpath: listing.realpath });
    });

    activePickers.add(cancelDialog);
    document.body.append(overlay);
    window.addEventListener('keydown', onKeyDown, true);
    void load();
  });
}

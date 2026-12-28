/** Transactional patch of one Steam renderer property. */

/** One discovered property that may be wrapped, with its descriptor and discovery evidence. */
export interface ComponentCandidate {
  owner: object;
  key: string;
  descriptor: PropertyDescriptor;
  evidence: string[];
  confidence: 'high' | 'low';
}

/** Installed wrapper handle; `restore` is idempotent and never overwrites a third-party change. */
export interface PatchHandle {
  wrapper: unknown;
  readonly active: boolean;
  restore(): void;
}

function canWrite(descriptor: PropertyDescriptor): boolean {
  return descriptor.writable === true || typeof descriptor.set === 'function';
}

function read(owner: object, key: string): unknown {
  return (owner as Record<string, unknown>)[key];
}

function write(owner: object, key: string, descriptor: PropertyDescriptor, value: unknown): void {
  if (descriptor.writable === true) {
    Object.defineProperty(owner, key, { ...descriptor, value });
    return;
  }
  if (typeof descriptor.set === 'function') {
    descriptor.set.call(owner, value);
    return;
  }
  throw new Error(`component property ${key} is not writable`);
}

/**
 * Wraps a discovered renderer. The wrapper is inert after `restore`, and a third-party replacement
 * is never overwritten.
 */
export function installPatch(
  candidate: ComponentCandidate,
  wrap: (original: unknown) => unknown,
): PatchHandle {
  if (!canWrite(candidate.descriptor)) {
    throw new Error(`component property ${candidate.key} is not writable`);
  }
  const original = read(candidate.owner, candidate.key);
  const wrapped = wrap(original);
  let active = true;
  // Retained references must stay inert after `restore()`: the installed function is a trampoline
  // that delegates straight to the original while the patch is retired.
  const call = (fn: unknown, receiver: unknown, args: unknown[]): unknown =>
    typeof fn === 'function'
      ? (fn as (this: unknown, ...values: unknown[]) => unknown).apply(receiver, args)
      : fn;
  const wrapper = function (this: unknown, ...args: unknown[]): unknown {
    return call(active ? wrapped : original, this, args);
  };
  write(candidate.owner, candidate.key, candidate.descriptor, wrapper);

  const handle: PatchHandle = {
    wrapper,
    get active() {
      return active;
    },
    restore(): void {
      if (!active) return;
      active = false;
      if (read(candidate.owner, candidate.key) !== wrapper) return;
      write(candidate.owner, candidate.key, candidate.descriptor, original);
    },
  };
  return handle;
}

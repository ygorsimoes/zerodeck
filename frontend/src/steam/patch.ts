/** Transactional patch of one Steam renderer property. */

export interface ComponentCandidate {
  owner: object;
  key: string;
  descriptor: PropertyDescriptor;
  evidence: string[];
  confidence: 'high' | 'low';
}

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
  const wrapper = wrap(original);
  write(candidate.owner, candidate.key, candidate.descriptor, wrapper);

  let active = true;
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

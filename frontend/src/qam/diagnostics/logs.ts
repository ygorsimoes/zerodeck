/** Bounded log rendering for the optional diagnostics view. */
export function boundedLogLines(input: string, max = 200): string[] {
  if (max <= 0) return [];
  return input
    .split(/\r?\n/u)
    .filter((line) => line.length > 0)
    .slice(-max);
}

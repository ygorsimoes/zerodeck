export const COPY_FEEDBACK_MS = 2000;
export const COPY_FAILED_MESSAGE = 'Copy failed. Select the command to copy it manually.';
export const COPY_SUCCESS_MESSAGE = 'Installation command copied to clipboard.';

export async function copyText(
  text: string,
  fallbackTarget: Element | null = null,
): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    if (!fallbackTarget) return false;
  }

  const selection = window.getSelection();
  const range = document.createRange();
  range.selectNodeContents(fallbackTarget);
  selection?.removeAllRanges();
  selection?.addRange(range);
  try {
    return document.execCommand('copy');
  } catch {
    return false;
  }
}

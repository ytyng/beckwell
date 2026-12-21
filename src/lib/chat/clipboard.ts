// Writing to the clipboard. If navigator.clipboard is refused, try execCommand('copy').
// The engine's copy.ts has the same logic but does not export it (the engine is shared with Astragal and others, so
// we do not add an entry point just for this feature)

export async function writeClipboard(text: string): Promise<void> {
  if (navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch {
      // If refused (for example by permissions), try the older method below
    }
  }
  const textarea = document.createElement('textarea');
  textarea.value = text;
  textarea.setAttribute('readonly', '');
  textarea.style.position = 'fixed';
  textarea.style.opacity = '0';
  document.body.appendChild(textarea);
  try {
    textarea.select();
    if (!document.execCommand('copy')) throw new Error('execCommand("copy") failed');
  } finally {
    textarea.remove();
  }
}

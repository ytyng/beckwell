// クリップボードへの書き込み。navigator.clipboard が拒まれた時は execCommand('copy') を試す。
// エンジンの copy.ts にも同じ処理があるが export されていない (エンジンは Astragal などと共有しているので、
// この機能のためだけに口を足さない)

export async function writeClipboard(text: string): Promise<void> {
  if (navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch {
      // 権限などで拒まれた時は、下の古い方法を試す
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

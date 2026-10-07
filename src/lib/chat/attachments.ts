// 入力欄に貼り付け / ドロップされた画像の扱い。ファイルは Rust が tmp に置き、入力欄にはそのパスの印を入れる

// Claude Code の Read が画像として読める形式 (Rust 側の IMAGE_EXTENSIONS と同じ)
const IMAGE_EXTENSIONS = new Set(['png', 'jpg', 'jpeg', 'gif', 'webp']);
const MIME_EXTENSIONS: Record<string, string> = { 'image/png': 'png', 'image/jpeg': 'jpg', 'image/gif': 'gif', 'image/webp': 'webp' };

export function isImagePath(path: string): boolean {
  const name = path.slice(path.lastIndexOf('/') + 1);
  const dot = name.lastIndexOf('.');
  return dot > 0 && IMAGE_EXTENSIONS.has(name.slice(dot + 1).toLowerCase());
}

// 貼り付けられた画像の MIME から拡張子。扱えない形式は null
export function extensionForMime(mime: string): string | null {
  return MIME_EXTENSIONS[mime.toLowerCase()] ?? null;
}

// 入力欄に入れる、添付した画像の印
export function attachmentMarker(path: string): string {
  return `[@${path}]`;
}

// ドロップされたパスをそのまま入力欄に足す時の形 (空白を含むパスは引用符で囲む)
export function quotePath(path: string): string {
  return path.includes(' ') ? `"${path}"` : path;
}

// クリップボードの中の画像ファイル (無ければ空)
export function imageFiles(data: DataTransfer | null): File[] {
  if (!data) return [];
  const files: File[] = [];
  for (const item of Array.from(data.items ?? [])) {
    if (item.kind !== 'file' || !item.type.startsWith('image/')) continue;
    const file = item.getAsFile();
    if (file) files.push(file);
  }
  return files;
}

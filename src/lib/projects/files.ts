// What the file explorer of a tab shows for a file

/** One entry of a folder (Rust's projects::FileEntry). modified is in seconds */
export type FileEntry = { name: string; directory: boolean; size: number; modified: number | null };

export type PreviewKind = 'markdown' | 'image' | 'pdf' | 'csv' | 'tsv' | 'xlsx' | 'text' | 'none';

const KINDS: Record<string, PreviewKind> = {
  md: 'markdown', markdown: 'markdown',
  png: 'image', jpg: 'image', jpeg: 'image', gif: 'image', webp: 'image', svg: 'image',
  pdf: 'pdf', csv: 'csv', tsv: 'tsv', xlsx: 'xlsx', xlsm: 'xlsx',
};
// Known to be binary, so they are not even read
const BINARY = new Set(['xls', 'ods', 'doc', 'docx', 'ppt', 'pptx', 'zip', 'gz', 'tar', '7z', 'dmg', 'app', 'exe', 'mp3', 'mp4', 'mov', 'wav', 'm4a', 'heic', 'numbers', 'pages', 'key']);

const IMAGE_TYPES: Record<string, string> = { png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp', svg: 'image/svg+xml' };

export function extensionOf(name: string): string {
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : '';
}

/** Anything not known is tried as text (HTML too: a page made by an agent must not run here, where it could call the app) */
export function previewKind(name: string): PreviewKind {
  const extension = extensionOf(name);
  if (BINARY.has(extension)) return 'none';
  return Object.hasOwn(KINDS, extension) ? KINDS[extension] : 'text';
}

export function imageType(name: string): string {
  return IMAGE_TYPES[extensionOf(name)] ?? 'application/octet-stream';
}

/** null: not text */
export function decodeText(bytes: Uint8Array): string | null {
  if (bytes.subarray(0, 8000).includes(0)) return null;
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch {
    return null;
  }
}

/** The text of a file exactly as it is, with its byte order mark. null: not text */
export function fileText(bytes: Uint8Array): string | null {
  if (bytes.includes(0)) return null;
  try {
    return new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    return null;
  }
}

/** What an editor gets of a file (no byte order mark, \n between lines), and how to put back what was taken out.
 *  A file that mixes line endings gets the one of its first line */
export function editable(raw: string): { text: string; restore: (text: string) => string } {
  const mark = raw.startsWith('\ufeff') ? '\ufeff' : '';
  const newline = /\r\n|\r|\n/.exec(raw)?.[0] ?? '\n';
  return {
    text: raw.slice(mark.length).replace(/\r\n?/g, '\n'),
    restore: (text) => mark + text.replaceAll('\n', newline),
  };
}

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

export function joinPath(folder: string, name: string): string {
  return folder === '' ? name : `${folder}/${name}`;
}

/** The name of the folder an explorer starts at. null: the projects folder */
export function rootName(base: string | null): string {
  if (base === null) return 'Projects';
  return base.split(/[/\\]/).filter(Boolean).at(-1) ?? (base || 'Files');
}

/** The folders above a path, from the one the explorer starts at down, to go back to */
export function breadcrumbs(folder: string, root: string): { name: string; path: string }[] {
  const parts = folder === '' ? [] : folder.split('/');
  return [{ name: root, path: '' }, ...parts.map((name, i) => ({ name, path: parts.slice(0, i + 1).join('/') }))];
}

// Handling of images pasted / dropped into the input field. Rust puts the file in tmp, and the input field gets a marker with that path

// Formats that Claude Code's Read can read as images (same as IMAGE_EXTENSIONS on the Rust side)
const IMAGE_EXTENSIONS = new Set(['png', 'jpg', 'jpeg', 'gif', 'webp']);
const MIME_EXTENSIONS: Record<string, string> = { 'image/png': 'png', 'image/jpeg': 'jpg', 'image/gif': 'gif', 'image/webp': 'webp' };

export function isImagePath(path: string): boolean {
  const name = path.slice(path.lastIndexOf('/') + 1);
  const dot = name.lastIndexOf('.');
  return dot > 0 && IMAGE_EXTENSIONS.has(name.slice(dot + 1).toLowerCase());
}

// Extension from the MIME type of a pasted image. null for unsupported formats
export function extensionForMime(mime: string): string | null {
  return MIME_EXTENSIONS[mime.toLowerCase()] ?? null;
}

// Marker for an attached image, inserted into the input field
export function attachmentMarker(path: string): string {
  return `[@${path}]`;
}

// Form used when adding a dropped path as-is to the input field (paths containing spaces are quoted)
export function quotePath(path: string): string {
  return path.includes(' ') ? `"${path}"` : path;
}

// Image files on the clipboard (empty if none)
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

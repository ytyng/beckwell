import { describe, expect, it } from 'vitest';
import { attachmentMarker, extensionForMime, imageFiles, isImagePath, quotePath } from './attachments';

describe('attachments', () => {
  it('recognizes image paths by extension, case-insensitively', () => {
    expect(isImagePath('/tmp/a.png')).toBe(true);
    expect(isImagePath('/tmp/dir.png/b.JPEG')).toBe(true);
    expect(isImagePath('/tmp/a.txt')).toBe(false);
    expect(isImagePath('/tmp/.png')).toBe(false);
    expect(isImagePath('/tmp/noext')).toBe(false);
  });

  it('maps pasted MIME types to the extensions Claude can read', () => {
    expect(extensionForMime('image/png')).toBe('png');
    expect(extensionForMime('image/JPEG')).toBe('jpg');
    expect(extensionForMime('image/svg+xml')).toBeNull();
  });

  it('builds the marker and quotes paths with spaces', () => {
    expect(attachmentMarker('/tmp/x/1.png')).toBe('[@/tmp/x/1.png]');
    expect(quotePath('/a b/c')).toBe('"/a b/c"');
    expect(quotePath('/a/c')).toBe('/a/c');
  });

  it('picks only image files out of a clipboard', () => {
    // Arrange
    const image = new File(['x'], 'a.png', { type: 'image/png' });
    const data = {
      items: [
        { kind: 'string', type: 'text/plain', getAsFile: () => null },
        { kind: 'file', type: 'image/png', getAsFile: () => image },
        { kind: 'file', type: 'application/pdf', getAsFile: () => new File(['y'], 'b.pdf') },
      ],
    } as unknown as DataTransfer;

    // Act / Assert
    expect(imageFiles(data)).toEqual([image]);
    expect(imageFiles(null)).toEqual([]);
  });
});

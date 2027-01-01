// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import FileExplorer from './FileExplorer.svelte';
import FilePreview from './FilePreview.svelte';
import { breadcrumbs, decodeText, editable, fileText, previewKind, rootName } from './files';

const disk = vi.hoisted(() => ({ folders: {} as Record<string, string[]>, files: {} as Record<string, string>, opened: [] as unknown[], written: [] as any[], writeError: null as string | null, writing: null as Promise<void> | null, reading: null as Promise<void> | null }));

vi.mock('@tauri-apps/api/core', () => ({
  async invoke(cmd: string, args: any) {
    if (cmd === 'project_files') {
      if (!disk.folders[args.path]) throw `Unknown project: ${args.path}`;
      return disk.folders[args.path].map((name) => ({ name: name.replace('/', ''), directory: name.endsWith('/'), size: 1, modified: 1 }));
    }
    if (cmd === 'project_file_read') {
      const bytes = new TextEncoder().encode(disk.files[args.path]).buffer;
      await disk.reading;
      return bytes;
    }
    if (cmd === 'project_path') return `/projects/${args.path}`;
    if (cmd === 'project_file_write') {
      await disk.writing;
      if (disk.writeError) throw disk.writeError;
      disk.written.push(args);
      disk.files[args.path] = args.text;
    }
    if (cmd === 'project_file_open') disk.opened.push(args);
  },
}));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn(async () => {}) }));

const P = '20261231-x';
let target: HTMLDivElement;
let component: Record<string, unknown> | undefined;

beforeEach(() => {
  target = document.createElement('div');
  document.body.append(target);
  disk.folders = { '': [`${P}/`], [P]: ['out/', 'PROJECT.md', 'page.html', 'a.docx'], [`${P}/out`]: ['a.csv'] };
  disk.files = { [`${P}/PROJECT.md`]: '# Title', [`${P}/page.html`]: '<script>alert(1)</script>', [`${P}/out/a.csv`]: 'x,y\n1,2' };
  disk.opened = [];
  disk.written = [];
  disk.writeError = null;
  disk.writing = null;
  disk.reading = null;
  URL.createObjectURL = vi.fn(() => 'blob:x');
  URL.revokeObjectURL = vi.fn();
});

afterEach(async () => {
  if (component) await unmount(component);
  component = undefined;
  target.remove();
});

const preview = () => target.querySelector('[data-annotate="file-preview"]');
const press = (label: string) => [...target.querySelectorAll('button')].find((b) => b.textContent!.trim().startsWith(label))!.click();
const shows = (text: string) => vi.waitFor(() => (flushSync(), expect(target.textContent).toContain(text)));

function open(props: Record<string, unknown> = {}) {
  const calls = { onOpen: vi.fn(), onInsert: vi.fn((_: () => Promise<string>) => {}), onType: vi.fn((): string | void => {}) };
  component = mount(FileExplorer, { target, props: { target: 'local', base: null, project: P, revision: 0, ...calls, ...props } as never });
  return calls;
}

function rightClick(label: string): string[] {
  const row = [...target.querySelectorAll('button')].find((b) => b.textContent!.includes(label))!;
  row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 5, clientY: 5 }));
  flushSync();
  return [...target.querySelectorAll('[role="menuitem"]')].map((item) => item.textContent!);
}

describe('FileExplorer.svelte', () => {
  it('starts in the project, goes into folders and back to the list of projects', async () => {
    const { onOpen } = open();
    await shows('PROJECT.md');
    press('out/');
    await shows('a.csv');
    press('a.csv');
    expect(onOpen).toHaveBeenCalledWith(`${P}/out/a.csv`, 'auto');
    press('Projects');
    await shows(`${P}/`);
  });

  it('offers where to open a file and what to do with its path', async () => {
    const { onOpen, onInsert, onType } = open();
    await shows('PROJECT.md');
    expect(rightClick('PROJECT.md')).toEqual(['Open in Pane', 'Open in New Window', 'Reveal in File Manager', 'Copy Full Path', 'Insert Path into Chat', 'Type Path into Terminal']);
    press('Open in New Window');
    expect(onOpen).toHaveBeenLastCalledWith(`${P}/PROJECT.md`, 'window');
    flushSync();
    expect(target.querySelector('[role="menu"]')).toBeNull();

    rightClick('PROJECT.md');
    press('Open in Pane');
    expect(onOpen).toHaveBeenLastCalledWith(`${P}/PROJECT.md`, 'pane');
    rightClick('PROJECT.md');
    press('Insert Path into Chat');
    expect(await onInsert.mock.calls[0][0]()).toBe(`/projects/${P}/PROJECT.md`);
    onType.mockReturnValue('Not now');
    rightClick('PROJECT.md');
    press('Type Path into Terminal');
    await shows('Not now');
    expect(onType).toHaveBeenCalledWith(`/projects/${P}/PROJECT.md`);
    rightClick('PROJECT.md');
    press('Reveal in');
    expect(disk.opened).toEqual([{ target: 'local', folder: null, path: `${P}/PROJECT.md`, reveal: true }]);
  });

  it('cannot open a folder in a pane, nor reveal a file of another machine', async () => {
    open({ target: 'server' });
    await shows('out/');
    expect(rightClick('out/')).toEqual(['Copy Full Path', 'Insert Path into Chat', 'Type Path into Terminal']);
  });

  it('tells why a file could not be opened', async () => {
    open({ onOpen: async () => Promise.reject('No window') });
    await shows('PROJECT.md');
    press('PROJECT.md');
    await shows('No window');
  });

  it('falls back to the list when the project is gone', async () => {
    delete disk.folders[P];
    open();
    await shows(`${P}/`);
    expect(target.textContent).not.toContain('Unknown project');
  });
});

describe('FilePreview.svelte', () => {
  type Preview = { isDirty: () => boolean; leave: (then: () => void) => void; refresh: () => void };
  function show(name: string, on = 'local'): Preview {
    component = mount(FilePreview, { target, props: { target: on, base: null, path: `${P}/${name}` } });
    return component as Preview;
  }
  const buttons = () => [...target.querySelectorAll('button')].map((b) => b.textContent!.trim());
  const editor = () => target.querySelector<HTMLElement>('.cm-content');
  const view = () => (editor() as any).cmTile.view;
  async function edit(name: string, text: string) {
    const preview = show(name);
    await vi.waitFor(() => (flushSync(), expect(buttons()).toContain('Edit')));
    press('Edit');
    flushSync();
    view().dispatch({ changes: { from: 0, to: view().state.doc.length, insert: text } });
    flushSync();
    return preview;
  }

  it('renders Markdown, and shows a web page only as text', async () => {
    show('PROJECT.md');
    await vi.waitFor(() => (flushSync(), expect(preview()?.querySelector('h1')?.textContent).toBe('Title')));
    await unmount(component!);
    show('page.html');
    await vi.waitFor(() => (flushSync(), expect(preview()?.querySelector('pre')?.textContent).toContain('<script>')));
    expect(preview()!.querySelector('script, iframe')).toBeNull();
    expect(buttons()).not.toContain('Edit');
  });

  it('shows a table, and says so when there is no preview', async () => {
    show('out/a.csv');
    await vi.waitFor(() => (flushSync(), expect([...target.querySelectorAll('td')].map((td) => td.textContent)).toEqual(['x', 'y', '1', '2'])));
    await unmount(component!);
    show('a.docx');
    await shows('no preview');
    press('Open');
    expect(disk.opened).toEqual([{ target: 'local', folder: null, path: `${P}/a.docx`, reveal: false }]);
  });

  it('cannot open a file of another machine in an app here', async () => {
    show('PROJECT.md', 'server');
    await vi.waitFor(() => (flushSync(), expect(preview()?.querySelector('h1')).not.toBeNull()));
    expect(buttons()).not.toContain('Open');
    expect(buttons()).not.toContain('Reveal');
  });

  it('edits Markdown, previews the edits and saves them in the form of the file', async () => {
    disk.files[`${P}/PROJECT.md`] = '\ufeff# Title\r\nx';
    const it = await edit('PROJECT.md', '# New\ny');
    expect(it.isDirty()).toBe(true);
    press('Preview');
    flushSync();
    expect(preview()?.querySelector('h1')?.textContent).toBe('New');
    press('Save');
    await vi.waitFor(() => (flushSync(), expect(it.isDirty()).toBe(false)));
    expect(disk.written).toEqual([{ target: 'local', folder: null, path: `${P}/PROJECT.md`, text: '\ufeff# New\r\ny', original: '\ufeff# Title\r\nx' }]);
  });

  it('keeps the edits when saving is refused, and while the file changes', async () => {
    const it = await edit('PROJECT.md', 'mine');
    disk.files[`${P}/PROJECT.md`] = 'theirs';
    it.refresh();
    disk.writeError = 'The file has changed';
    press('Save');
    await shows('The file has changed');
    expect(view().state.doc.toString()).toBe('mine');
    press('Discard my edits');
    await vi.waitFor(() => (flushSync(), expect(view().state.doc.toString()).toBe('theirs')));
    expect(it.isDirty()).toBe(false);
  });

  it('asks about unsaved edits before it is left', async () => {
    const it = await edit('PROJECT.md', 'mine');
    const left = vi.fn();
    it.leave(left);
    flushSync();
    expect(left).not.toHaveBeenCalled();
    press('Keep editing');
    flushSync();
    expect(target.querySelector('[role="alertdialog"]')).toBeNull();
    it.leave(left);
    flushSync();
    [...target.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')].find((b) => b.textContent === 'Save')!.click();
    await vi.waitFor(() => expect(left).toHaveBeenCalledTimes(1));
    expect(disk.files[`${P}/PROJECT.md`]).toBe('mine');
  });

  it('waits for a save under way before it is left, also when the edits were taken back meanwhile', async () => {
    const it = await edit('PROJECT.md', 'mine');
    let written = () => {};
    disk.writing = new Promise((resolve) => (written = resolve));
    press('Save');
    const left = vi.fn();
    view().dispatch({ changes: { from: 0, to: 4, insert: '# Title' } });
    flushSync();
    expect(it.isDirty()).toBe(true);
    it.leave(left);
    written();
    await vi.waitFor(() => expect(disk.written).toHaveLength(1));
    await vi.waitFor(() => (flushSync(), expect(buttons()).toContain('Save')));
    // The file now has what was taken back, so there is something to decide
    expect(left).not.toHaveBeenCalled();
    view().dispatch({ changes: { from: 0, to: 7, insert: 'mine' } });
    disk.writing = null;
    flushSync();
    expect(it.isDirty()).toBe(false);
  });

  it('drops what was read before a save', async () => {
    const it = await edit('PROJECT.md', 'mine');
    view().dispatch({ changes: { from: 0, to: 4, insert: '# Title' } });
    flushSync();
    let answer = () => {};
    disk.reading = new Promise((resolve) => (answer = resolve));
    it.refresh();
    view().dispatch({ changes: { from: 0, to: 7, insert: 'mine' } });
    flushSync();
    press('Save');
    await vi.waitFor(() => (flushSync(), expect(it.isDirty()).toBe(false)));
    answer();
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(view().state.doc.toString()).toBe('mine');
  });

  it('goes away by itself when the save it waited for is done', async () => {
    const it = await edit('PROJECT.md', 'mine');
    let written = () => {};
    disk.writing = new Promise((resolve) => (written = resolve));
    press('Save');
    const left = vi.fn();
    it.leave(left);
    expect(left).not.toHaveBeenCalled();
    written();
    await vi.waitFor(() => expect(left).toHaveBeenCalledTimes(1));
  });

  it('does not offer to edit what would be too long to save', async () => {
    disk.files[`${P}/PROJECT.md`] = 'a'.repeat(4 * 1024 * 1024 + 1);
    show('PROJECT.md');
    await vi.waitFor(() => (flushSync(), expect(buttons()).toContain('Edit')));
    expect([...target.querySelectorAll('button')].find((b) => b.textContent!.trim() === 'Edit')!.disabled).toBe(true);
  });
});

describe('files', () => {
  it('chooses the preview by the extension', () => {
    expect(['a.MD', 'a.pdf', 'a.svg', 'a.xlsx', 'a.xls', 'a.ts', 'Makefile', '.env', 'a.html', 'a.constructor'].map(previewKind)).toEqual(
      ['markdown', 'pdf', 'image', 'xlsx', 'none', 'text', 'text', 'text', 'text', 'text'],
    );
  });

  it('does not take binary data for text', () => {
    expect(decodeText(new Uint8Array([104, 0, 105]))).toBeNull();
    expect(decodeText(new Uint8Array([0xff, 0xfe]))).toBeNull();
    expect(decodeText(new TextEncoder().encode('日本'))).toBe('日本');
  });

  it('gives the editor plain lines and puts back what the file had', () => {
    const raw = fileText(new Uint8Array([0xef, 0xbb, 0xbf, 97, 13, 10, 98]))!;
    expect(raw).toBe('\ufeffa\r\nb');
    expect(editable(raw).text).toBe('a\nb');
    expect(editable(raw).restore('a\nc')).toBe('\ufeffa\r\nc');
    expect(editable('a\nb').restore('a\nb\n')).toBe('a\nb\n');
  });

  it('lists the folders above a path', () => {
    expect(breadcrumbs('p/a', 'work')).toEqual([{ name: 'work', path: '' }, { name: 'p', path: 'p' }, { name: 'a', path: 'p/a' }]);
  });

  it('names the folder an explorer starts at', () => {
    expect([null, '/home/me/work/', 'C:\\Users\\me', '~', '/', ''].map(rootName)).toEqual(['Projects', 'work', 'me', '~', '/', 'Files']);
  });
});

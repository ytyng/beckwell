// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import FileExplorer from './FileExplorer.svelte';
import { breadcrumbs, decodeText, previewKind } from './files';

const disk = vi.hoisted(() => ({ folders: {} as Record<string, string[]>, files: {} as Record<string, string>, opened: [] as unknown[] }));

vi.mock('@tauri-apps/api/core', () => ({
  async invoke(cmd: string, args: any) {
    if (cmd === 'project_files') {
      if (!disk.folders[args.path]) throw `Unknown project: ${args.path}`;
      return disk.folders[args.path].map((name) => ({ name: name.replace('/', ''), directory: name.endsWith('/'), size: 1, modified: 1 }));
    }
    if (cmd === 'project_file_read') return new TextEncoder().encode(disk.files[args.path]).buffer;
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
  component = mount(FileExplorer, { target, props: { target: 'local', project: P, revision: 0, onClose: () => {}, ...props } as never });
}

describe('FileExplorer.svelte', () => {
  it('starts in the project, goes into folders and back to the list of projects', async () => {
    open();
    await shows('PROJECT.md');
    press('out/');
    await shows('a.csv');
    press('a.csv');
    await vi.waitFor(() => (flushSync(), expect([...target.querySelectorAll('td')].map((td) => td.textContent)).toEqual(['x', 'y', '1', '2'])));
    press('Projects');
    await shows(`${P}/`);
    expect(preview()).toBeNull();
  });

  it('renders Markdown, and shows a web page only as text', async () => {
    open();
    await shows('PROJECT.md');
    press('PROJECT.md');
    await vi.waitFor(() => (flushSync(), expect(preview()?.querySelector('h1')?.textContent).toBe('Title')));
    press(P);
    await shows('page.html');
    press('page.html');
    await vi.waitFor(() => (flushSync(), expect(preview()?.querySelector('pre')?.textContent).toContain('<script>')));
    expect(preview()!.querySelector('script, iframe')).toBeNull();
  });

  it('says so when there is no preview, and still opens the file outside', async () => {
    open();
    await shows('a.docx');
    press('a.docx');
    await shows('no preview');
    press('Open');
    expect(disk.opened).toEqual([{ target: 'local', path: `${P}/a.docx`, reveal: false }]);
  });

  it('previews files on a target but cannot open them in an app here', async () => {
    open({ target: 'server' });
    await shows('PROJECT.md');
    press('PROJECT.md');
    await vi.waitFor(() => (flushSync(), expect(preview()?.querySelector('h1')).not.toBeNull()));
    expect([...target.querySelectorAll('button')].map((b) => b.textContent!.trim())).not.toContain('Open');
    expect([...target.querySelectorAll('button')].map((b) => b.textContent!.trim())).not.toContain('Reveal');
  });

  it('falls back to the list when the project is gone', async () => {
    delete disk.folders[P];
    open();
    await shows(`${P}/`);
    expect(target.textContent).not.toContain('Unknown project');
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

  it('lists the folders above a path', () => {
    expect(breadcrumbs('p/a').map((c) => c.path)).toEqual(['', 'p', 'p/a']);
  });
});

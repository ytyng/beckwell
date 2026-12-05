// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import NewTab from './NewTab.svelte';
import type { TargetInfo } from './tab-spec';

const targets: TargetInfo[] = [
  { name: 'local', kind: 'local', agents: ['claude', 'codex'], skipPermissions: false },
  { name: 'nereid', kind: 'ssh', agents: ['claude', 'codex', 'opencode', 'pi', 'aider'], skipPermissions: true },
  { name: 'york', kind: 'kubernetes', agents: ['claude'], skipPermissions: true },
];

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => ({ targets, error: null })) }));

async function mountNewTab() {
  localStorage.clear();
  const target = document.createElement('div');
  const component = mount(NewTab, { target, props: { active: true, onOpen: vi.fn() } });
  flushSync();
  const button = (label: string) =>
    Array.from(target.querySelectorAll('button')).find((b) => b.firstChild?.textContent === label) as HTMLButtonElement;
  // 接続先の一覧は onMount で非同期に読む。読み終えると Open が押せるようになる
  await vi.waitFor(() => {
    flushSync();
    expect(button('nereid')).toBeDefined();
    expect(button('Open ').disabled).toBe(false);
  });
  const badge = (label: string) => button(label).querySelector('span')?.textContent ?? null;
  const choose = (label: string) => {
    button(label).click();
    flushSync();
  };
  return { component, button, badge, choose };
}

describe('NewTab.svelte', () => {
  it('marks Claude and Codex with Yolo only on targets that skip permissions', async () => {
    // Arrange
    const { component, badge, choose } = await mountNewTab();

    // Assert: 既定のローカルには印が無い
    expect(badge('Claude')).toBeNull();
    expect(badge('Codex')).toBeNull();

    // Act / Assert: 権限確認を飛ばす接続先では、起動できるエージェントだけに印が付く
    choose('nereid');
    expect(badge('Claude')).toBe('Yolo');
    expect(badge('Codex')).toBe('Yolo');
    // OpenCode は自分の設定に従い、pi には権限の確認が無いので、skipPermissions が効かない
    expect(badge('OpenCode')).toBeNull();
    expect(badge('pi')).toBeNull();
    // aider は --yes-always で起動する
    expect(badge('Aider')).toBe('Yolo');
    expect(badge('Shell')).toBeNull();

    choose('york');
    expect(badge('Claude')).toBe('Yolo');
    expect(badge('Codex')).toBeNull();

    choose('local');
    expect(badge('Claude')).toBeNull();
    unmount(component);
  });

  it('offers Persistent only for chat with Claude on ssh targets and drops it when the choice no longer allows it', async () => {
    // Arrange
    const { component, button, choose } = await mountNewTab();

    // Act / Assert: ローカルでは選べない
    expect(button('Persistent').disabled).toBe(true);

    // Act / Assert: ssh の接続先のチャットの Claude で選べる
    choose('nereid');
    expect(button('Persistent').disabled).toBe(false);
    choose('Persistent');
    expect(button('Persistent').className).toContain('border-[#b8862f]');

    // Act / Assert: Codex に替えると外れ、選べなくなる
    choose('Codex');
    expect(button('Persistent').disabled).toBe(true);
    expect(button('Normal').className).toContain('border-[#b8862f]');

    // Act / Assert: Kubernetes の接続先でも選べない
    choose('york');
    choose('Claude');
    expect(button('Persistent').disabled).toBe(true);
    unmount(component);
  });
});

// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import NewTab from './NewTab.svelte';
import type { TargetInfo } from './tab-spec';

const targets: TargetInfo[] = [
  { name: 'local', kind: 'local', agents: ['claude', 'codex'], skipPermissions: false },
  { name: 'nereid', kind: 'ssh', agents: ['claude', 'codex', 'opencode'], skipPermissions: true },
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
  // The target list is read asynchronously in onMount. Once it has been read, Open can be pressed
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

    // Assert: the default local target has no mark
    expect(badge('Claude')).toBeNull();
    expect(badge('Codex')).toBeNull();

    // Act / Assert: on a target that skips permission prompts, only the agents that can be launched get the mark
    choose('nereid');
    expect(badge('Claude')).toBe('Yolo');
    expect(badge('Codex')).toBe('Yolo');
    // OpenCode follows its own settings, so skipPermissions has no effect
    expect(badge('OpenCode')).toBeNull();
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

    // Act / Assert: cannot be chosen on local
    expect(button('Persistent').disabled).toBe(true);

    // Act / Assert: can be chosen for Claude in chat on an ssh target
    choose('nereid');
    expect(button('Persistent').disabled).toBe(false);
    choose('Persistent');
    expect(button('Persistent').className).toContain('border-[#b8862f]');

    // Act / Assert: switching to Codex clears it and it can no longer be chosen
    choose('Codex');
    expect(button('Persistent').disabled).toBe(true);
    expect(button('Normal').className).toContain('border-[#b8862f]');

    // Act / Assert: cannot be chosen on a Kubernetes target either
    choose('york');
    choose('Claude');
    expect(button('Persistent').disabled).toBe(true);
    unmount(component);
  });

  it('offers Project for chat with Claude or Codex, but not on Kubernetes, and says why', async () => {
    const { component, button, choose } = await mountNewTab();
    choose('Project');
    expect(button('Project').className).toContain('border-[#b8862f]');

    choose('Codex');
    expect(button('Project').className).toContain('border-[#b8862f]');

    choose('nereid');
    expect(button('Project').className).toContain('border-[#b8862f]');
    choose('OpenCode');
    expect(button('Project').disabled).toBe(true);

    choose('york');
    choose('Claude');
    expect(button('Project').disabled).toBe(true);
    expect(button('Project').title).toContain('lost with the pod');
    choose('local');
    expect(button('Normal').className).toContain('border-[#b8862f]');
    choose('Terminal');
    expect(button('Project').disabled).toBe(true);
    unmount(component);
  });
});

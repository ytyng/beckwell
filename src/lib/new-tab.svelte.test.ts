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

async function mountNewTab(stored?: object) {
  localStorage.clear();
  if (stored) localStorage.setItem('beckwell:last-tab-spec', JSON.stringify(stored));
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
    expect(button('Simple-agent').className).toContain('border-[#b8862f]');

    // Act / Assert: cannot be chosen on a Kubernetes target either
    choose('york');
    choose('Claude');
    expect(button('Persistent').disabled).toBe(true);
    unmount(component);
  });

  it('offers Project for chat with Claude or Codex, but not on Kubernetes, and says why', async () => {
    const { component, button, choose } = await mountNewTab();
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
    expect(button('Simple-agent').className).toContain('border-[#b8862f]');
    // It comes back where it is available again, but not over a Simple-agent the user chose
    choose('local');
    expect(button('Project').className).toContain('border-[#b8862f]');
    choose('Simple-agent');
    choose('nereid');
    expect(button('Simple-agent').className).toContain('border-[#b8862f]');
    choose('Terminal');
    expect(button('Project').disabled).toBe(true);
    unmount(component);
  });

  it('starts as Project whatever the last session kind was, keeping the other choices', async () => {
    const { component, button } = await mountNewTab({ target: 'nereid', mode: 'chat', agent: 'claude', persistent: true });
    for (const label of ['nereid', 'Claude', 'Project']) expect(button(label).className).toContain('border-[#b8862f]');
    unmount(component);
  });

  it('puts Project first in the Session row, and moves with the arrow keys in the order shown', async () => {
    // Arrange
    const { component, button } = await mountNewTab({ target: 'nereid', mode: 'chat', agent: 'claude' });
    const project = button('Project');
    const labels = [...project.parentElement!.querySelectorAll('button')].map((b) => b.textContent?.trim());
    const press = (key: string) => {
      project.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
      flushSync();
    };

    // Act / Assert
    expect(labels).toEqual(['Project', 'Simple-agent', 'Persistent']);
    project.click();
    flushSync();
    for (const label of ['Simple-agent', 'Persistent', 'Project']) {
      press('ArrowRight');
      expect(button(label).className).toContain('border-[#b8862f]');
    }
    unmount(component);
  });
});

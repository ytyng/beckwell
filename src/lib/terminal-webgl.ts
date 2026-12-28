import type { Terminal } from '@xterm/xterm';
import type { WebglAddon } from '@xterm/addon-webgl';

/** Attach only after open(), so initialization failures can fall back to the DOM. */
export function attachWebgl(
  terminal: Terminal,
  Addon: typeof WebglAddon,
  onLost: () => void,
): (() => void) | null {
  const canvases = () => [...(terminal.element?.querySelectorAll('canvas') ?? [])];
  const before = new Set(canvases());
  let addon: WebglAddon | undefined;
  try {
    addon = new Addon();
    terminal.loadAddon(addon);
  } catch (error) {
    console.warn('WebGL is unavailable; using the DOM renderer:', error);
    const created = canvases().filter((c) => !before.has(c));
    const contexts = created.map((canvas) => canvas.getContext('webgl2'));
    addon?.dispose();
    for (const context of contexts) context?.getExtension('WEBGL_lose_context')?.loseContext();
    for (const canvas of created) {
      canvas.remove();
    }
    return null;
  }
  const loaded = addon;
  const canvas = canvases().find((c) => !before.has(c) && c.getContext('webgl2'));
  const context = canvas?.getContext('webgl2');
  // The addon's notification waits three seconds, leaving the screen blank meanwhile.
  canvas?.addEventListener('webglcontextlost', onLost);
  const subscription = loaded.onContextLoss(onLost);
  return () => {
    canvas?.removeEventListener('webglcontextlost', onLost);
    subscription.dispose();
    loaded.dispose();
    // Disposing the addon alone keeps the context counted until garbage collection.
    context?.getExtension('WEBGL_lose_context')?.loseContext();
    if (document.activeElement === terminal.textarea) {
      const core = terminal as unknown as { _core?: { _renderService?: { handleFocus(): void } } };
      core._core?._renderService?.handleFocus();
    }
  };
}

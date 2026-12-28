// @vitest-environment jsdom
import { expect, it, vi } from 'vitest';
import type { Terminal } from '@xterm/xterm';
import type { WebglAddon } from '@xterm/addon-webgl';
import { attachWebgl } from './terminal-webgl';

function setup(fail = false) {
  const element = document.createElement('div');
  const canvas = document.createElement('canvas');
  const loseContext = vi.fn();
  const gl = { getExtension: () => ({ loseContext }) };
  vi.spyOn(canvas, 'getContext').mockReturnValue(gl as unknown as WebGL2RenderingContext);
  const dispose = vi.fn();
  const unsubscribe = vi.fn();
  const addon = { dispose, onContextLoss: vi.fn(() => ({ dispose: unsubscribe })) };
  const Addon = vi.fn(function () { return addon; });
  const terminal = { element, loadAddon: () => {
    element.appendChild(canvas);
    if (fail) throw new Error('GPU unavailable');
  } } as unknown as Terminal;
  return { terminal, canvas, loseContext, dispose, unsubscribe, Addon: Addon as unknown as typeof WebglAddon };
}

it('handles context loss immediately and frees the context on detach', () => {
  const s = setup();
  const onLost = vi.fn();
  const detach = attachWebgl(s.terminal, s.Addon, onLost)!;
  s.canvas.dispatchEvent(new Event('webglcontextlost'));
  expect(onLost).toHaveBeenCalledOnce();
  detach();
  expect(s.dispose).toHaveBeenCalledOnce();
  expect(s.loseContext).toHaveBeenCalledOnce();
  expect(s.unsubscribe).toHaveBeenCalledOnce();
  s.canvas.dispatchEvent(new Event('webglcontextlost'));
  expect(onLost).toHaveBeenCalledOnce();
});

it('cleans up failed activation and retains the DOM terminal', () => {
  const s = setup(true);
  const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
  expect(attachWebgl(s.terminal, s.Addon, vi.fn())).toBeNull();
  expect(s.dispose).toHaveBeenCalledOnce();
  expect(s.terminal.element?.querySelector('canvas')).toBeNull();
  expect(s.loseContext).toHaveBeenCalledOnce();
  warn.mockRestore();
});

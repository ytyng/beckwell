import { describe, expect, it } from 'vitest';
import { arrange, defaultLayout, DEFAULT_TOOL_PANE_WIDTHS, dropTarget, GUTTER, movePane, opensByWidth, parseLayout, resize, shellPath, type PaneId, type PaneLayout } from './tool-panes';

const open = (...ids: PaneId[]) => new Set<PaneId>(ids);
const shape = (layout: PaneLayout) => layout.map((column) => column.panes.map((pane) => pane.id));

describe('arrange', () => {
  it('gives the chat everything while no tool pane is open', () => {
    const { boxes, dividers } = arrange(defaultLayout(), open('chat'), 700, 500);
    expect([...boxes]).toEqual([['chat', { left: 0, top: 0, width: 700, height: 500 }]]);
    expect(dividers).toEqual([]);
  });

  it('splits the chat and the terminal 2:1', () => {
    const { boxes, dividers } = arrange(defaultLayout(), open('chat', 'terminal'), 1205, 500);
    expect(boxes.get('chat')!.width).toBeCloseTo(800);
    expect(boxes.get('terminal')).toMatchObject({ left: 800 + GUTTER, height: 500 });
    expect(dividers).toMatchObject([{ kind: 'column', index: 0, box: { left: 800, width: GUTTER } }]);
  });

  it('stacks panes of one column', () => {
    const { boxes, dividers } = arrange(defaultLayout(), open('chat', 'subagents', 'background'), 1000, 405);
    expect(boxes.get('subagents')).toMatchObject({ top: 0, height: 200 });
    expect(boxes.get('background')).toMatchObject({ top: 205, height: 200 });
    expect(dividers.map((d) => d.kind)).toEqual(['column', 'row']);
  });

  it('keeps the minimum widths, and fills exactly the area when they do not fit', () => {
    const wide = arrange(defaultLayout(), open('chat', 'files', 'terminal'), 800, 500).boxes;
    expect(wide.get('chat')!.width).toBeGreaterThanOrEqual(320);
    expect(wide.get('files')!.width).toBeGreaterThanOrEqual(200);
    const narrow = arrange(defaultLayout(), open('chat', 'files', 'preview', 'terminal', 'subagents'), 500, 500).boxes;
    expect([...narrow.values()].reduce((sum, box) => sum + box.width, 0)).toBeCloseTo(500 - 4 * GUTTER);
  });
});

describe('resize', () => {
  const panes = open('chat', 'terminal');
  const column = arrange(defaultLayout(), panes, 1205, 500).dividers[0];

  it('moves the border by the dragged distance and leaves closed panes alone', () => {
    const next = resize(defaultLayout(), panes, 1205, 500, column, 100);
    expect(arrange(next, panes, 1205, 500).boxes.get('chat')!.width).toBeCloseTo(900);
    expect(next[1].width).toBe(defaultLayout()[1].width);
  });

  it('stops at the minimum widths', () => {
    expect(arrange(resize(defaultLayout(), panes, 1205, 500, column, 5000), panes, 1205, 500).boxes.get('terminal')!.width).toBeCloseTo(200);
    expect(arrange(resize(defaultLayout(), panes, 1205, 500, column, -5000), panes, 1205, 500).boxes.get('chat')!.width).toBeCloseTo(320);
  });

  it('moves the border between stacked panes', () => {
    const lists = open('chat', 'subagents', 'background');
    const row = arrange(defaultLayout(), lists, 1000, 405).dividers[1];
    const next = resize(defaultLayout(), lists, 1000, 405, row, 50);
    expect(arrange(next, lists, 1000, 405).boxes.get('subagents')!.height).toBeCloseTo(250);
  });
});

describe('moving panes', () => {
  const panes = open('chat', 'files', 'terminal');
  const { boxes } = arrange(defaultLayout(), panes, 1210, 500);
  const at = (id: PaneId, across: number, down: number) => {
    const box = boxes.get(id)!;
    return dropTarget(defaultLayout(), boxes, 'terminal', box.left + box.width * across, box.top + box.height * down);
  };

  it('chooses the side from the point', () => {
    expect(at('chat', 0.1, 0.5)).toMatchObject({ id: 'chat', side: 'left' });
    expect(at('files', 0.9, 0.5)).toMatchObject({ id: 'files', side: 'right' });
    expect(at('files', 0.5, 0.2)).toMatchObject({ side: 'above' });
    expect(at('files', 0.5, 0.8)).toMatchObject({ side: 'below' });
    expect(at('terminal', 0.5, 0.8)).toBeNull();
    expect(dropTarget(defaultLayout(), boxes, 'terminal', -5, 10)).toBeNull();
  });

  it('moves a column, makes a stack and takes a pane out of one', () => {
    const first = movePane(defaultLayout(), 'terminal', 'chat', 'left');
    expect(shape(first)[0]).toEqual(['terminal']);
    const stacked = movePane(defaultLayout(), 'terminal', 'files', 'below');
    expect(shape(stacked)).toEqual([['chat'], ['files', 'terminal'], ['preview'], ['subagents', 'background']]);
    expect(shape(movePane(stacked, 'terminal', 'chat', 'right'))).toEqual([['chat'], ['terminal'], ['files'], ['preview'], ['subagents', 'background']]);
  });

  it('does not stack more than three', () => {
    const three = movePane(defaultLayout(), 'files', 'subagents', 'above');
    expect(movePane(three, 'terminal', 'files', 'below')).toBe(three);
  });

  it('always keeps every pane', () => {
    expect(parseLayout(JSON.stringify(movePane(defaultLayout(), 'background', 'chat', 'below')))).toEqual(movePane(defaultLayout(), 'background', 'chat', 'below'));
  });
});

describe('parseLayout', () => {
  it('falls back to the default for anything broken', () => {
    for (const text of [null, '', '{}', '[1]', '[]', JSON.stringify(defaultLayout().slice(1)), JSON.stringify(defaultLayout()).replace('"width":2', '"width":-1')]) {
      expect(parseLayout(text)).toEqual(defaultLayout());
    }
  });
});

describe('opensByWidth', () => {
  it('follows the width and the content', () => {
    const widths = DEFAULT_TOOL_PANE_WIDTHS;
    expect(opensByWidth('terminal', 999, widths, false)).toBe(false);
    expect(opensByWidth('terminal', 1000, widths, false)).toBe(true);
    expect(opensByWidth('preview', 1200, widths, false)).toBe(false);
    expect(opensByWidth('preview', 1200, widths, true)).toBe(true);
    expect(opensByWidth('subagents', 2000, widths, false)).toBe(false);
    expect(opensByWidth('terminal', 5000, { ...widths, terminalMinWidth: 0 }, false)).toBe(false);
  });
});

describe('shellPath', () => {
  it('quotes what a shell would act on and refuses control characters', () => {
    expect(shellPath('/a/b-c_1.md')).toBe('/a/b-c_1.md');
    expect(shellPath("/a b/$(x)'y")).toBe(`'/a b/$(x)'\\''y'`);
    expect(shellPath('/a\nrm')).toBeNull();
    expect(shellPath('/a\u001b[A')).toBeNull();
  });

  it("doubles every quote PowerShell knows", () => {
    expect(shellPath("C:\\it's\u2019 $x", true)).toBe("'C:\\it''s\u2019\u2019 $x'");
    expect(shellPath('C:\\a\n', true)).toBeNull();
  });
});

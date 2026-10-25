import { describe, expect, it } from 'vitest';
import { isNearBottom } from './scroll';

describe('isNearBottom', () => {
  it('末尾にいれば true', () => {
    expect(isNearBottom({ scrollTop: 9000, scrollHeight: 10000, clientHeight: 1000 })).toBe(true);
  });

  it('下部 5% の中なら true', () => {
    // 末尾まで 500px = 全体の 5% ちょうど
    expect(isNearBottom({ scrollTop: 8500, scrollHeight: 10000, clientHeight: 1000 })).toBe(true);
  });

  it('下部 5% より上なら false', () => {
    expect(isNearBottom({ scrollTop: 8499, scrollHeight: 10000, clientHeight: 1000 })).toBe(false);
    expect(isNearBottom({ scrollTop: 4000, scrollHeight: 10000, clientHeight: 1000 })).toBe(false);
  });

  it('内容が画面に収まっていれば true', () => {
    expect(isNearBottom({ scrollTop: 0, scrollHeight: 500, clientHeight: 500 })).toBe(true);
    expect(isNearBottom({ scrollTop: 0, scrollHeight: 0, clientHeight: 0 })).toBe(true);
  });

  it('小数の scrollTop で 1px 未満残っても末尾とみなす', () => {
    expect(isNearBottom({ scrollTop: 0.4, scrollHeight: 10, clientHeight: 9 })).toBe(true);
  });
});

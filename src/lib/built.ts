// About 画面の 2 行目に出すビルド日時 (CYBERNEURA-DEV-1460): "(2026-12-03 10:20 JST)"。
// 表示しているマシンのタイムゾーンで出す (リリースは GitHub Actions = UTC でビルドする)

function pad(value: number): string {
  return String(value).padStart(2, '0');
}

/**
 * `date` の時点でのローカルのタイムゾーンの、WebView (`Intl`) での短い名前。表示言語に略称がある時だけ略称
 * (英語なら `PST`) で、それ以外はオフセット (`GMT+9`)。OS が略称を返さない時 (Windows) の代わり
 */
export function zoneName(date: Date): string {
  const parts = new Intl.DateTimeFormat(undefined, { timeZoneName: 'short' }).formatToParts(date);
  return parts.find((part) => part.type === 'timeZoneName')?.value ?? '';
}

/**
 * `(2026-12-03 10:20 JST)`: `date` をこのマシンのローカル時刻で分まで。`zone` は Rust が OS (tzdata の `tm_zone`)
 * から取った略称。無ければ WebView の名前で代える
 */
export function builtLine(date: Date, zone: string | null, fallbackZone: (date: Date) => string = zoneName): string {
  const day = `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
  const time = `${pad(date.getHours())}:${pad(date.getMinutes())}`;
  const name = zone || fallbackZone(date);
  return `(${[day, time, name].filter((part) => part !== '').join(' ')})`;
}

// The build date and time shown on the second line of the About screen (CYBERNEURA-DEV-1460): "(2026-12-03 10:20 JST)".
// Shown in the time zone of the machine showing it (releases are built on GitHub Actions = UTC)

function pad(value: number): string {
  return String(value).padStart(2, '0');
}

/**
 * The WebView (`Intl`) short name of the local time zone at `date`. An abbreviation only when the display language has one
 * (`PST` in English); otherwise an offset (`GMT+9`). A fallback for when the OS does not return an abbreviation (Windows)
 */
export function zoneName(date: Date): string {
  const parts = new Intl.DateTimeFormat(undefined, { timeZoneName: 'short' }).formatToParts(date);
  return parts.find((part) => part.type === 'timeZoneName')?.value ?? '';
}

/**
 * `(2026-12-03 10:20 JST)`: `date` in this machine's local time, to the minute. `zone` is the abbreviation Rust took from the OS (`tm_zone` from tzdata)
 * If there is none, the WebView's name is used instead
 */
export function builtLine(date: Date, zone: string | null, fallbackZone: (date: Date) => string = zoneName): string {
  const day = `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
  const time = `${pad(date.getHours())}:${pad(date.getMinutes())}`;
  const name = zone || fallbackZone(date);
  return `(${[day, time, name].filter((part) => part !== '').join(' ')})`;
}

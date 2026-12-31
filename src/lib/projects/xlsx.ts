// Reads the cell values of an .xlsx file to show them. Only what a preview needs: no formulas, styles, charts or merged cells.
// A file made by an agent is read here, inside the WebView, rather than with a library in the app's process.
// The browser supplies the inflater (DecompressionStream) and the XML parser

/** Rows of one sheet. Empty cells are '' */
export type Sheet = { name: string; rows: string[][]; truncated: boolean };

export const MAX_ROWS = 1000;
export const MAX_COLUMNS = 100;
// A small file can unpack to an endless one, and many parts can point at the same data. One budget for the whole file
const MAX_UNPACKED_BYTES = 40 * 1024 * 1024;
const MAX_SHEETS = 30;
const MAX_CELL_CHARS = 1000;

type Budget = { left: number };

type Entry = { method: number; compressed: Uint8Array };

function readZip(bytes: Uint8Array): Map<string, Entry> {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  // The end record is at the end, before a comment of up to 64 KB
  let end = bytes.length - 22;
  while (end >= 0 && end >= bytes.length - 22 - 65_535 && view.getUint32(end, true) !== 0x06054b50) end--;
  if (end < 0 || view.getUint32(end, true) !== 0x06054b50) throw new Error('This is not an .xlsx file');
  const entries = new Map<string, Entry>();
  let at = view.getUint32(end + 16, true);
  for (let n = view.getUint16(end + 10, true); n > 0; n--) {
    if (view.getUint32(at, true) !== 0x02014b50) throw new Error('The .xlsx file is damaged');
    const size = view.getUint32(at + 20, true);
    const nameLength = view.getUint16(at + 28, true);
    const local = view.getUint32(at + 42, true);
    const name = new TextDecoder().decode(bytes.subarray(at + 46, at + 46 + nameLength));
    // The lengths in the local header can differ from the ones in the directory
    const start = local + 30 + view.getUint16(local + 26, true) + view.getUint16(local + 28, true);
    entries.set(name, { method: view.getUint16(at + 10, true), compressed: bytes.subarray(start, start + size) });
    at += 46 + nameLength + view.getUint16(at + 30, true) + view.getUint16(at + 32, true);
  }
  return entries;
}

function spend(budget: Budget, bytes: number) {
  budget.left -= bytes;
  if (budget.left < 0) throw new Error('The workbook is too large to show');
}

async function unpack(entry: Entry, budget: Budget): Promise<string> {
  if (entry.method === 0) {
    spend(budget, entry.compressed.length);
    return new TextDecoder().decode(entry.compressed);
  }
  if (entry.method !== 8) throw new Error('The .xlsx file uses an unknown compression');
  const inflater = new DecompressionStream('deflate-raw');
  const writer = inflater.writable.getWriter();
  // A failure also reaches the reader below, which reports it
  writer.write(entry.compressed as BufferSource).catch(() => {});
  writer.close().catch(() => {});
  const reader = inflater.readable.getReader();
  const decoder = new TextDecoder();
  let text = '';
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return text + decoder.decode();
    try {
      spend(budget, value.length);
    } catch (e) {
      reader.cancel().catch(() => {});
      throw e;
    }
    text += decoder.decode(value, { stream: true });
  }
}

const all = (node: Document | Element, name: string) => [...node.getElementsByTagNameNS('*', name)];

async function readXml(entries: Map<string, Entry>, path: string, budget: Budget): Promise<Document | null> {
  const entry = entries.get(path);
  return entry ? new DOMParser().parseFromString(await unpack(entry, budget), 'application/xml') : null;
}

// The text of a shared or inline string. rPh is the reading (furigana) of the text, not part of it
function richText(node: Element): string {
  return all(node, 't')
    .filter((t) => t.parentElement?.localName !== 'rPh')
    .map((t) => t.textContent ?? '')
    .join('');
}

// Which cell styles show a date. Numbers 14-22, 27-36, 45-47 and 50-58 are built-in date and time formats
function dateStyles(styles: Document | null): boolean[] {
  if (!styles) return [];
  const custom = new Map(all(styles, 'numFmt').map((f) => [f.getAttribute('numFmtId'), f.getAttribute('formatCode') ?? '']));
  const isDate = (id: string | null) => {
    const code = custom.get(id);
    // Text in quotes, [Red] and escaped characters are not part of the format, but [h] is
    if (code !== undefined) return /[ymdhs]/i.test(code.replace(/"[^"]*"|\\.|\[(?!h+\]|m+\]|s+\])[^\]]*\]/gi, ''));
    const n = Number(id);
    return (n >= 14 && n <= 22) || (n >= 27 && n <= 36) || (n >= 45 && n <= 47) || (n >= 50 && n <= 58);
  };
  const formats = all(styles, 'cellXfs')[0];
  return formats ? all(formats, 'xf').map((xf) => isDate(xf.getAttribute('numFmtId'))) : [];
}

function dateText(serial: number, from1904: boolean): string {
  // Day 60 is 1900-02-29, which did not exist; the days before it are one off
  const days = from1904 ? serial + 1462 : serial < 60 ? serial + 1 : serial;
  const iso = new Date(Math.round((days - 25_569) * 86_400) * 1000).toISOString();
  if (!from1904 && serial < 1) return iso.slice(11, 19);
  return iso.endsWith('T00:00:00.000Z') ? iso.slice(0, 10) : `${iso.slice(0, 10)} ${iso.slice(11, 19)}`;
}

function columnOf(reference: string | null, fallback: number): number {
  const letters = reference?.match(/^[A-Z]+/)?.[0];
  if (!letters) return fallback;
  return [...letters].reduce((n, c) => n * 26 + c.charCodeAt(0) - 64, 0) - 1;
}

export async function readXlsx(bytes: Uint8Array): Promise<Sheet[]> {
  const entries = readZip(bytes);
  const budget: Budget = { left: MAX_UNPACKED_BYTES };
  const workbook = await readXml(entries, 'xl/workbook.xml', budget);
  if (!workbook) throw new Error('This is not an .xlsx file');
  const relations = await readXml(entries, 'xl/_rels/workbook.xml.rels', budget);
  const targets = new Map(relations ? all(relations, 'Relationship').map((r) => [r.getAttribute('Id'), r.getAttribute('Target') ?? '']) : []);
  const strings = await readXml(entries, 'xl/sharedStrings.xml', budget);
  const shared = strings ? all(strings, 'si').map(richText) : [];
  const dates = dateStyles(await readXml(entries, 'xl/styles.xml', budget));
  const from1904 = /^(1|true)$/.test(all(workbook, 'workbookPr')[0]?.getAttribute('date1904') ?? '');

  const value = (cell: Element): string => {
    const type = cell.getAttribute('t');
    if (type === 'inlineStr') return richText(cell);
    const raw = all(cell, 'v')[0]?.textContent ?? '';
    if (type === 's') return shared[Number(raw)] ?? '';
    if (type === 'b') return raw === '1' ? 'TRUE' : 'FALSE';
    if ((type === null || type === 'n') && raw !== '' && dates[Number(cell.getAttribute('s') ?? 0)] && Number.isFinite(Number(raw))) {
      return dateText(Number(raw), from1904);
    }
    return raw;
  };

  const sheets: Sheet[] = [];
  for (const sheet of all(workbook, 'sheet').slice(0, MAX_SHEETS)) {
    const id = [...sheet.attributes].find((a) => a.localName === 'id' && a.name !== 'sheetId')?.value ?? '';
    const target = targets.get(id) ?? '';
    const document = await readXml(entries, target.startsWith('/') ? target.slice(1) : `xl/${target}`, budget);
    // A chart sheet has no cells
    if (!document) continue;
    const rows: string[][] = [];
    let truncated = false;
    for (const row of all(document, 'row')) {
      const index = Number(row.getAttribute('r') ?? rows.length + 1) - 1;
      if (index >= MAX_ROWS) {
        truncated = true;
        break;
      }
      while (rows.length <= index) rows.push([]);
      const cells = rows[index];
      for (const cell of all(row, 'c')) {
        const column = columnOf(cell.getAttribute('r'), cells.length);
        if (column >= MAX_COLUMNS) {
          truncated = true;
          break;
        }
        while (cells.length < column) cells.push('');
        cells[column] = value(cell).slice(0, MAX_CELL_CHARS);
      }
    }
    sheets.push({ name: sheet.getAttribute('name') ?? '', rows, truncated });
  }
  return sheets;
}

/** Comma or tab separated values (RFC 4180: a quoted field can hold the separator, newlines and "") */
export function readCsv(text: string, separator: ',' | '\t'): Sheet {
  const rows: string[][] = [];
  let row: string[] = [];
  let field = '';
  let quoted = false;
  const source = text.replace(/^\uFEFF/, '');
  const endField = () => {
    if (row.length < MAX_COLUMNS) row.push(field);
    field = '';
  };
  for (let i = 0; i < source.length; i++) {
    const c = source[i];
    if (quoted) {
      if (c !== '"') field += c;
      else if (source[i + 1] === '"') {
        field += '"';
        i++;
      } else quoted = false;
    } else if (c === '"' && field === '') quoted = true;
    else if (c === separator) endField();
    else if (c === '\n' || c === '\r') {
      if (c === '\r' && source[i + 1] === '\n') i++;
      endField();
      rows.push(row);
      row = [];
      if (rows.length >= MAX_ROWS && i + 1 < source.length) return { name: '', rows, truncated: true };
    } else field += c;
  }
  if (field !== '' || row.length > 0) {
    endField();
    rows.push(row);
  }
  return { name: '', rows, truncated: false };
}

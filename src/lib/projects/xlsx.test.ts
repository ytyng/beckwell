// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import sample from './fixtures/sample.xlsx.b64?raw';
import { MAX_COLUMNS, MAX_ROWS, readCsv, readXlsx } from './xlsx';

async function deflate(text: string): Promise<Uint8Array> {
  const stream = new CompressionStream('deflate-raw');
  const writer = stream.writable.getWriter();
  void writer.write(new TextEncoder().encode(text));
  void writer.close();
  return new Uint8Array(await new Response(stream.readable).arrayBuffer());
}

// A zip with only the fields the reader looks at
async function zip(files: Record<string, string>): Promise<Uint8Array> {
  const header = (size: number, signature: number, fields: [at: number, bytes: 2 | 4, value: number][]) => {
    const view = new DataView(new ArrayBuffer(size));
    view.setUint32(0, signature, true);
    for (const [at, bytes, value] of fields) bytes === 2 ? view.setUint16(at, value, true) : view.setUint32(at, value, true);
    return new Uint8Array(view.buffer);
  };
  const parts: Uint8Array[] = [];
  const directory: Uint8Array[] = [];
  let offset = 0;
  for (const [path, text] of Object.entries(files)) {
    const name = new TextEncoder().encode(path);
    const data = await deflate(text);
    parts.push(header(30, 0x04034b50, [[26, 2, name.length]]), name, data);
    directory.push(header(46, 0x02014b50, [[10, 2, 8], [20, 4, data.length], [28, 2, name.length], [42, 4, offset]]), name);
    offset += 30 + name.length + data.length;
  }
  const end = header(22, 0x06054b50, [[10, 2, directory.length / 2], [16, 4, offset]]);
  const all = [...parts, ...directory, end];
  const bytes = new Uint8Array(all.reduce((n, part) => n + part.length, 0));
  all.reduce((at, part) => (bytes.set(part, at), at + part.length), 0);
  return bytes;
}

const book = (sheet: string, extra: Record<string, string> = {}) =>
  zip({
    'xl/workbook.xml': '<workbook xmlns:r="r"><workbookPr/><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>',
    'xl/_rels/workbook.xml.rels': '<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>',
    'xl/worksheets/sheet1.xml': `<worksheet><sheetData>${sheet}</sheetData></worksheet>`,
    ...extra,
  });

describe('readXlsx', () => {
  it('reads a workbook written by openpyxl', async () => {
    const sheets = await readXlsx(Uint8Array.from(atob(sample), (c) => c.charCodeAt(0)));
    expect(sheets.map((s) => s.name)).toEqual(['売上', 'Empty']);
    expect(sheets[0].rows).toEqual([
      ['日付', '品名', '数量', '済', '式'],
      ['2026-12-31', 'りんご & "梨"', '3', 'TRUE', ''],
      ['2026-01-02 09:30:00', '<b>', '1.5', 'FALSE'],
      [],
      ['', '', '', '', '', '', 'far'],
    ]);
    expect(sheets[1].rows).toEqual([]);
  });

  it('leaves out readings, reads inline strings and custom date formats', async () => {
    const bytes = await book('<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>in</t></is></c><c r="C1" s="1"><v>46022</v></c><c r="D1" s="2"><v>5</v></c></row>', {
      'xl/sharedStrings.xml': '<sst><si><t>東京</t><rPh sb="0" eb="2"><t>トウキョウ</t></rPh></si></sst>',
      'xl/styles.xml': '<styleSheet><numFmts><numFmt numFmtId="164" formatCode="yyyy/mm/dd"/><numFmt numFmtId="165" formatCode="0&quot; days&quot;"/></numFmts><cellXfs><xf numFmtId="0"/><xf numFmtId="164"/><xf numFmtId="165"/></cellXfs></styleSheet>',
    });
    expect((await readXlsx(bytes))[0].rows).toEqual([['東京', 'in', '2025-12-31', '5']]);
  });

  it('stops at the limits instead of building a huge table', async () => {
    const far = await readXlsx(await book('<row r="1"><c r="ZZ1"><v>1</v></c></row><row r="1048576"><c r="A1048576"><v>1</v></c></row>'));
    expect(far[0].truncated).toBe(true);
    expect(far[0].rows).toHaveLength(1);
    expect(far[0].rows[0].length).toBeLessThanOrEqual(MAX_COLUMNS);
    await expect(readXlsx(await book('x'.repeat(41 * 1024 * 1024)))).rejects.toThrow('too large');
  });

  it('shares one size limit between the sheets', async () => {
    const sheet = `<worksheet><sheetData/>${' '.repeat(15 * 1024 * 1024)}</worksheet>`;
    const names = ['1', '2', '3'];
    const bytes = await zip({
      'xl/workbook.xml': `<workbook xmlns:r="r"><sheets>${names.map((n) => `<sheet name="${n}" r:id="r${n}"/>`).join('')}</sheets></workbook>`,
      'xl/_rels/workbook.xml.rels': `<Relationships>${names.map((n) => `<Relationship Id="r${n}" Target="s.xml"/>`).join('')}</Relationships>`,
      'xl/s.xml': sheet,
    });
    await expect(readXlsx(bytes)).rejects.toThrow('too large');
  });

  it('refuses what is not a workbook', async () => {
    await expect(readXlsx(new TextEncoder().encode('hello'))).rejects.toThrow('not an .xlsx');
    await expect(readXlsx(await zip({ 'a.txt': 'a' }))).rejects.toThrow('not an .xlsx');
  });
});

describe('readCsv', () => {
  it('reads quoted fields, both newlines and a byte order mark', () => {
    expect(readCsv('\uFEFFa,"b, ""c"""\r\n"x\ny",\n', ',').rows).toEqual([['a', 'b, "c"'], ['x\ny', '']]);
    expect(readCsv('a\tb', '\t').rows).toEqual([['a', 'b']]);
    expect(readCsv('', ',').rows).toEqual([]);
  });

  it('is cut at the row limit', () => {
    const sheet = readCsv('1\n'.repeat(MAX_ROWS + 5), ',');
    expect([sheet.rows.length, sheet.truncated]).toEqual([MAX_ROWS, true]);
    expect(readCsv('1\n'.repeat(MAX_ROWS), ',').truncated).toBe(false);
  });
});

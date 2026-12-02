export interface VocabularyImportSheet {
  name: string;
  rows: unknown[][];
}

export function pastedWords(text: string): string[] {
  if (text.includes('\t')) throw new Error('Expected a single column');
  return text.split(/\r\n|\n|\r/);
}

export function jsonWords(text: string): string[] {
  const data: unknown = JSON.parse(text);
  if (!Array.isArray(data) || !data.every((item) => typeof item === 'string')) {
    throw new Error('Expected a JSON array of strings');
  }
  return data;
}

export async function parseVocabularyFile(file: File): Promise<VocabularyImportSheet[]> {
  if (file.size > 10 * 1024 * 1024) throw new Error('Vocabulary file is too large');
  if (/\.xlsx$/i.test(file.name)) {
    const { default: readExcelFile } = await import('read-excel-file/browser');
    return (await readExcelFile(file)).map(({ sheet, data }) => ({ name: sheet, rows: data }));
  }
  if (/\.csv$/i.test(file.name)) {
    const bytes = await file.arrayBuffer();
    let text: string;
    try {
      text = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
    } catch {
      text = new TextDecoder('gb18030', { fatal: true }).decode(bytes);
    }
    const { parse } = await import('csv-parse/browser/esm/sync');
    return [{ name: file.name, rows: parse(text, { bom: true, relax_column_count: true }) }];
  }
  throw new Error('Expected a CSV or XLSX file');
}

export function previewVocabularyImport(values: unknown[], existing: string[]) {
  const keys = new Set(existing.map((phrase) => phrase.trim().toLowerCase()));
  const phrases: string[] = [];
  for (const value of values) {
    if (typeof value !== 'string') continue;
    const phrase = value.trim();
    const key = phrase.toLowerCase();
    if (!phrase || /[\r\n]/.test(phrase) || keys.has(key)) continue;
    keys.add(key);
    phrases.push(phrase);
  }
  return { phrases, skipped: values.length - phrases.length };
}

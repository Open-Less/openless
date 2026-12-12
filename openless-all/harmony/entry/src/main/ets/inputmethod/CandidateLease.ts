export interface CandidateToken {
  session: string; revision: number; generation: number; index: number; text: string;
  source: string | null; consumeStart: number | null; consumeEnd: number | null;
}
export interface NativeRow {
  index: number; text: string; source: string | null; consumeStart: number | null; consumeEnd: number | null;
}
export function leaseRows(rows: NativeRow[], session: string, revision: number, generation: number): CandidateToken[] {
  return rows.map((row: NativeRow): CandidateToken => {
    return {session, revision, generation, index: row.index, text: row.text, source: row.source,
      consumeStart: row.consumeStart, consumeEnd: row.consumeEnd};
  });
}
export function appendCloud(rows: CandidateToken[], texts: string[], session: string, revision: number, generation: number): CandidateToken[] {
  const next = rows.slice();
  for (const text of texts) {
    if (!next.some((row: CandidateToken) => row.text === text)) {
      next.push({session, revision, generation, index: -1, text, source:'cloud', consumeStart:null, consumeEnd:null});
    }
  }
  return next;
}

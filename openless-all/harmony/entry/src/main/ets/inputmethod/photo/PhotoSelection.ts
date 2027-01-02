// Indices always follow OCR reading order, regardless of drag direction.
export function togglePhotoHits(current: number[], indices: number[], count: number): number[] | undefined {
  const selected = new Set<number>(current);
  const hits = indices.filter((index: number): boolean => Number.isInteger(index) && index >= 0 && index < count);
  if (!hits.length) return undefined;
  const remove = hits.every((index: number): boolean => selected.has(index));
  for (const index of hits) {
    if (remove) selected.delete(index);
    else selected.add(index);
  }
  return Array.from(selected).sort((a: number, b: number) => a - b);
}

export function selectedPhotoText(texts: string[], indices: number[]): string {
  const selected = new Set<number>(indices);
  const parts: string[] = [];
  for (let i: number = 0; i < texts.length; i++) {
    if (!selected.has(i)) continue;
    const line: string = (texts[i] || '').trim();
    if (line) parts.push(line);
  }
  return parts.join('\n').trim();
}

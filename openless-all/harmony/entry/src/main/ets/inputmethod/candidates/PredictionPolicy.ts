// Per-editor state only. Session owns transport, permissions and write acknowledgements.
export class PredictionState {
  lease: number = 0;
  key: string = '';
  caret: number = -1;
  clear(): void {
    this.lease++;
    this.key = '';
    this.caret = -1;
  }
}

export function predictionRows(predicted: string[], expressions: string[]): string[] {
  const words: string[] = [];
  for (const word of predicted) {
    if (/^[\u3400-\u9fff]{1,16}$/.test(word) && !words.includes(word)) words.push(word);
    if (words.length === 8) break;
  }
  words.splice(Math.min(2, words.length), 0, ...expressions);
  return words;
}

export function englishCompletion(word: string, raw: string): string {
  const letters = word.replace(/[^a-zA-Z]/g, '');
  return letters.length > 1 && letters === letters.toUpperCase() ? raw.toUpperCase() :
    /^[A-Z]/.test(word) ? raw.charAt(0).toUpperCase() + raw.slice(1) : raw;
}

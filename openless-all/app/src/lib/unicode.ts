// Count Unicode code points (scalar values), matching Rust's chars().count().
export function countCodePoints(text: string): number {
  return Array.from(text).length;
}

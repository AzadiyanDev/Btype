/**
 * Lightweight class-name combiner (zero runtime dependency overhead).
 */
export function cn(...inputs: Array<string | false | null | undefined>): string {
  let out = '';
  for (let i = 0; i < inputs.length; i++) {
    const item = inputs[i];
    if (item) {
      if (out) out += ' ';
      out += item;
    }
  }
  return out;
}

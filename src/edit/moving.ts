/** Does this picture move? Only its first frame would be left after an edit. Looks at what's in it, not at its name:
    a PNG says so before its first picture (acTL), a WebP in its header, and an AVIF in its kind. */
export function moves(b: Uint8Array): boolean {
  const word = (at: number, n = 4) => String.fromCharCode(...b.subarray(at, at + n));
  const big = (at: number) => ((b[at] << 24) | (b[at + 1] << 16) | (b[at + 2] << 8) | b[at + 3]) >>> 0;
  if (word(0, 3) === 'GIF') return true;
  if (word(0) === 'RIFF' && word(8) === 'WEBP') return word(12) === 'VP8X' && (b[20] & 2) !== 0;
  if (word(4) === 'ftyp') return word(8) === 'avis';
  if (word(1, 3) !== 'PNG') return false;
  for (let at = 8; at + 8 <= b.length; at += big(at) + 12) {
    if (word(at + 4) === 'acTL') return true;
    if (word(at + 4) === 'IDAT') return false;
  }
  return false;
}

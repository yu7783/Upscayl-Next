/**
 * Pixels fainter than this carry no trustworthy colour. Many tools store plain
 * black or white there.
 */
const VISIBLE_ALPHA = 24;

/**
 * Give transparent pixels the colour of the visible pixels next to them.
 *
 * The upscaler treats colour and transparency separately. The invisible black
 * or white behind a cut-out picture therefore blends into its edge and shows up
 * as a dark or bright outline. Transparency itself is not changed.
 *
 * Works on RGBA data in place and returns false when there is nothing to do.
 */
export function bleedTransparentPixels(
  rgba: Uint8Array | Buffer,
  width: number,
  height: number,
): boolean {
  let hidden = 0;
  for (let i = 3; i < rgba.length; i += 4) {
    if (rgba[i] < VISIBLE_ALPHA) hidden += 1;
  }
  if (hidden === 0 || hidden === width * height) return false;

  // Average the visible colours into ever smaller images ...
  type Level = { width: number; height: number; data: Float32Array };
  const levels: Level[] = [];
  let source: Level | null = null;
  let w = width;
  let h = height;
  while (w > 1 || h > 1) {
    const nextWidth = Math.ceil(w / 2);
    const nextHeight = Math.ceil(h / 2);
    const data = new Float32Array(nextWidth * nextHeight * 4);
    for (let y = 0; y < h; y += 1) {
      for (let x = 0; x < w; x += 1) {
        const from = (y * w + x) * 4;
        const to = ((y >> 1) * nextWidth + (x >> 1)) * 4;
        if (source) {
          if (source.data[from + 3] === 0) continue;
          data[to] += source.data[from];
          data[to + 1] += source.data[from + 1];
          data[to + 2] += source.data[from + 2];
          data[to + 3] += 1;
        } else if (rgba[from + 3] >= VISIBLE_ALPHA) {
          // Solid pixels say more about the colour than faint ones.
          const weight = rgba[from + 3];
          data[to] += rgba[from] * weight;
          data[to + 1] += rgba[from + 1] * weight;
          data[to + 2] += rgba[from + 2] * weight;
          data[to + 3] += weight;
        }
      }
    }
    for (let i = 0; i < data.length; i += 4) {
      const weight = data[i + 3];
      if (weight === 0) continue;
      data[i] /= weight;
      data[i + 1] /= weight;
      data[i + 2] /= weight;
      data[i + 3] = 1;
    }
    source = { width: nextWidth, height: nextHeight, data };
    levels.push(source);
    w = nextWidth;
    h = nextHeight;
  }

  // ... and fill the gaps from the smallest image back to the largest.
  for (let i = levels.length - 2; i >= 0; i -= 1) {
    const level = levels[i];
    const coarse = levels[i + 1];
    for (let y = 0; y < level.height; y += 1) {
      for (let x = 0; x < level.width; x += 1) {
        const to = (y * level.width + x) * 4;
        if (level.data[to + 3] !== 0) continue;
        const from = ((y >> 1) * coarse.width + (x >> 1)) * 4;
        level.data[to] = coarse.data[from];
        level.data[to + 1] = coarse.data[from + 1];
        level.data[to + 2] = coarse.data[from + 2];
        level.data[to + 3] = 1;
      }
    }
  }
  const first = levels[0];
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const to = (y * width + x) * 4;
      if (rgba[to + 3] >= VISIBLE_ALPHA) continue;
      const from = ((y >> 1) * first.width + (x >> 1)) * 4;
      rgba[to] = Math.round(first.data[from]);
      rgba[to + 1] = Math.round(first.data[from + 1]);
      rgba[to + 2] = Math.round(first.data[from + 2]);
    }
  }
  return true;
}

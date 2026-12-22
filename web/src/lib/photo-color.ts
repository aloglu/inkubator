/** Finds an ink's color in a photo of its swatch. */
import { clampFocus, cropWindow, turnedRatio } from './crop';
import type { Image } from './types/Image';

type Lab = [lightness: number, a: number, b: number];

/** OKLab, where equal distances look about equally different. */
function lab(r: number, g: number, b: number): Lab {
  const linear = (value: number) => {
    const v = value / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  const [lr, lg, lb] = [linear(r), linear(g), linear(b)];
  const l = Math.cbrt(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb);
  const m = Math.cbrt(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb);
  const s = Math.cbrt(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

const distance = (x: Lab, y: Lab) => Math.hypot(x[0] - y[0], x[1] - y[1], x[2] - y[2]);

/** Pixels this close to the paper are paper, its shadows and faint lines. */
const PAPER_REACH = 0.12;
/** Less ink than this share of the photo is dust or a stray line. */
const LEAST_INK = 0.01;
/** Size of the color cells that are counted to find the most common one. */
const CELL = 0.06;

/**
 * The most common color in RGBA `pixels` that is not the paper, as `#rrggbb`,
 * or null when there is only paper.
 */
export function inkColor(pixels: Uint8ClampedArray): string | null {
  const all: { rgb: [number, number, number]; lab: Lab }[] = [];
  for (let i = 0; i + 3 < pixels.length; i += 4) {
    if (pixels[i + 3]! < 128) continue;
    const rgb: [number, number, number] = [pixels[i]!, pixels[i + 1]!, pixels[i + 2]!];
    all.push({ rgb, lab: lab(...rgb) });
  }
  if (!all.length) return null;

  // The lightest part of the photo is the paper, unless it is dark or
  // colorful: then the ink fills the photo.
  const byLight = all.map((p) => p.lab).sort((x, y) => y[0] - x[0]);
  const paper = byLight[Math.floor(byLight.length * 0.05)]!;
  const hasPaper = paper[0] > 0.65 && Math.hypot(paper[1], paper[2]) < 0.07;
  const ink = hasPaper ? all.filter((p) => distance(p.lab, paper) > PAPER_REACH) : all;
  if (ink.length < all.length * LEAST_INK) return null;

  const cells = new Map<string, { at: Lab; count: number }>();
  for (const pixel of ink) {
    const at = pixel.lab.map((v) => Math.round(v / CELL)) as Lab;
    const cell = cells.get(at.join()) ?? { at, count: 0 };
    cell.count++;
    cells.set(at.join(), cell);
  }
  // Counted with their neighbors, as one color can fall on both sides of an edge.
  const around = ({ at }: { at: Lab }) =>
    [...cells.values()].reduce((sum, other) => sum + (distance(at, other.at) < 1.8 ? other.count : 0), 0);
  const fullest = [...cells.values()].map((cell) => ({ ...cell, around: around(cell) }))
    .reduce((a, b) => (b.around > a.around || (b.around === a.around && b.count > a.count) ? b : a));
  const center = fullest.at.map((v) => v * CELL) as Lab;
  const alike = ink.filter((p) => distance(p.lab, center) < CELL);
  const mean = (channel: 0 | 1 | 2) => Math.round(alike.reduce((sum, p) => sum + p.rgb[channel], 0) / alike.length);
  return `#${([0, 1, 2] as const).map((c) => mean(c).toString(16).padStart(2, '0')).join('')}`;
}

/** The pixels of a photo inside its crop to `ratio` (width / height). */
export async function croppedPixels(src: string, image: Image, ratio: number): Promise<Uint8ClampedArray> {
  const photo = document.createElement('img');
  photo.src = src;
  await photo.decode();
  const { naturalWidth, naturalHeight } = photo;
  const window = cropWindow(ratio, turnedRatio(naturalWidth, naturalHeight, image.rotation), image.zoom);
  const focus = clampFocus({ x: image.focus_x, y: image.focus_y }, window);
  const turned = image.rotation === 90 || image.rotation === 270;

  // Small on purpose: shrinking evens out the paper's grain.
  const canvas = document.createElement('canvas');
  canvas.width = 160;
  canvas.height = Math.round(canvas.width / ratio);
  const width = canvas.width / window.width;
  const height = canvas.height / window.height;
  const context = canvas.getContext('2d')!;
  context.translate(canvas.width / 2 + (0.5 - focus.x) * width, canvas.height / 2 + (0.5 - focus.y) * height);
  context.rotate((image.rotation * Math.PI) / 180);
  const [w, h] = turned ? [height, width] : [width, height];
  context.drawImage(photo, -w / 2, -h / 2, w, h);
  return context.getImageData(0, 0, canvas.width, canvas.height).data;
}

import { describe, expect, it } from 'vitest';
import { colorFamily, hsl } from './color';
import { inkColor } from './photo-color';

type Rgb = [number, number, number];

/** RGBA pixels: each part repeats its color `share` thousand times with a little grain. */
function photo(...parts: { color: Rgb; share: number; grain?: number }[]) {
  const out: number[] = [];
  let seed = 7;
  const random = () => ((seed = (seed * 16807) % 2147483647) / 2147483647 - 0.5) * 2;
  for (const { color, share, grain = 6 } of parts) {
    for (let i = 0; i < share * 1000; i++) {
      const shift = random() * grain;
      out.push(...color.map((v) => v + shift), 255);
    }
  }
  return new Uint8ClampedArray(out);
}

const paper: Rgb = [246, 241, 228];
const near = (hex: string | null, [r, g, b]: Rgb) => {
  const value = Number.parseInt(hex!.slice(1), 16);
  expect(Math.abs((value >> 16) - r)).toBeLessThan(14);
  expect(Math.abs(((value >> 8) & 255) - g)).toBeLessThan(14);
  expect(Math.abs((value & 255) - b)).toBeLessThan(14);
};

describe('inkColor', () => {
  it('finds a small swab on paper, not the paper', () => {
    near(inkColor(photo({ color: paper, share: 9 }, { color: [30, 107, 110], share: 1 })), [30, 107, 110]);
  });

  it('takes the swab over darker writing beside it', () => {
    const pixels = photo(
      { color: paper, share: 6 },
      { color: [70, 110, 180], share: 3, grain: 20 },
      { color: [25, 40, 80], share: 0.7 },
    );
    near(inkColor(pixels), [70, 110, 180]);
  });

  it('ignores shadows on the paper', () => {
    const pixels = photo({ color: paper, share: 6 }, { color: [222, 217, 205], share: 3 }, { color: [140, 40, 50], share: 1 });
    near(inkColor(pixels), [140, 40, 50]);
  });

  it('works when the ink fills the photo', () => {
    near(inkColor(photo({ color: [217, 164, 0], share: 5 })), [217, 164, 0]);
    near(inkColor(photo({ color: [40, 40, 46], share: 5 })), [40, 40, 46]);
  });

  it('finds pale inks', () => {
    const hex = inkColor(photo({ color: paper, share: 7 }, { color: [240, 170, 190], share: 3 }));
    expect(colorFamily(hex!)).toBe('pink');
    expect(hsl(hex!).l).toBeGreaterThan(0.6);
  });

  it('says so when there is only paper', () => {
    expect(inkColor(photo({ color: paper, share: 5 }))).toBeNull();
    expect(inkColor(new Uint8ClampedArray())).toBeNull();
  });
});

// Turns the frames Remotion renders into a small GIF. Remotion's own GIF stores every frame
// whole; here a frame equal to the one before only lengthens it, and what did not change since
// the frame before is left transparent, which takes next to nothing. Each frame gets a palette of
// its own, so the glows of the 3D scene keep their gradients instead of breaking into bands.
//
// node encode-gif.mjs <folder of PNG frames> <out.gif>

import fs from "node:fs";
import path from "node:path";
import { PNG } from "pngjs";
import gifenc from "gifenc";

const { GIFEncoder, applyPalette, quantize } = gifenc;

const [folder, out] = process.argv.slice(2);
const FPS = 30;
/** Every second frame: 15 a second is smooth enough for a GIF and halves its size. */
const STEP = 2;
const TRANSPARENT = 255;

const names = fs.readdirSync(folder).filter((name) => name.endsWith(".png")).sort();
const frames = names
  .filter((_, i) => i % STEP === 0)
  .map((name) => PNG.sync.read(fs.readFileSync(path.join(folder, name))));
const { width, height } = frames[0];

/** Centiseconds, the unit of GIF delays; rounding each frame's start keeps the total exact. */
const start = (i) => Math.round((i * STEP * 100) / FPS);

const gif = GIFEncoder();
let shown = null;
let pending = null;
const flush = () => {
  if (pending) {
    const delay = (start(pending.end) - start(pending.begin)) * 10;
    gif.writeFrame(pending.pixels, width, height, { palette: pending.palette, delay, transparent: true, transparentIndex: TRANSPARENT, dispose: 1 });
  }
};
frames.forEach(({ data }, i) => {
  if (shown && data.equals(shown)) {
    pending.end = i + 1;
    return;
  }
  flush();
  // The last palette entry stays free for transparency.
  const colors = quantize(data, TRANSPARENT);
  const palette = [...colors];
  while (palette.length < 256) {
    palette.push([0, 0, 0]);
  }
  const pixels = applyPalette(data, colors);
  if (shown) {
    for (let j = 0; j < pixels.length; j++) {
      const k = j * 4;
      if (data[k] === shown[k] && data[k + 1] === shown[k + 1] && data[k + 2] === shown[k + 2]) {
        pixels[j] = TRANSPARENT;
      }
    }
  }
  pending = { pixels, palette, begin: i, end: i + 1 };
  shown = data;
});
flush();
gif.finish();
fs.writeFileSync(out, gif.bytes());
console.log(`${out}: ${frames.length} frames, ${(fs.statSync(out).size / 2 ** 20).toFixed(1)} MiB`);

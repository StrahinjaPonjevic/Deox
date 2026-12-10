// Turns the frames Remotion renders into a small GIF. Remotion's own GIF stores every frame
// whole; here all frames share one palette, a frame equal to the one before only lengthens it,
// and what did not change since the frame before is left transparent, which takes next to nothing.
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

// One palette from a sample of the frames, with the last entry kept free for transparency.
const sampled = frames.filter((_, i) => i % 4 === 0);
const sample = new Uint8Array(sampled.length * width * height * 4);
sampled.forEach((frame, i) => sample.set(frame.data, i * width * height * 4));
const colors = quantize(sample, TRANSPARENT);
const palette = [...colors];
while (palette.length < 256) {
  palette.push([0, 0, 0]);
}

/** Centiseconds, the unit of GIF delays; rounding each frame's start keeps the total exact. */
const start = (i) => Math.round((i * STEP * 100) / FPS);

const gif = GIFEncoder();
let shown = null;
let pending = null;
const flush = () => {
  if (pending) {
    const delay = (start(pending.end) - start(pending.begin)) * 10;
    gif.writeFrame(pending.pixels, width, height, { palette, delay, transparent: true, transparentIndex: TRANSPARENT, dispose: 1 });
  }
};
frames.forEach((frame, i) => {
  const pixels = applyPalette(frame.data, colors);
  if (shown && pixels.every((p, j) => p === shown[j])) {
    pending.end = i + 1;
    return;
  }
  flush();
  const changes = shown ? pixels.map((p, j) => (p === shown[j] ? TRANSPARENT : p)) : pixels;
  pending = { pixels: changes, begin: i, end: i + 1 };
  shown = pixels;
});
flush();
gif.finish();
fs.writeFileSync(out, gif.bytes());
console.log(`${out}: ${frames.length} frames, ${(fs.statSync(out).size / 2 ** 20).toFixed(1)} MiB`);

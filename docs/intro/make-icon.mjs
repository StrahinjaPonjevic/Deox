// Draws the app icon from app/assets/icon.svg: icon.ico, which goes into deox.exe, and icon.png,
// which the window and the taskbar show, plus public/icon.png for the intro and the preview.
//
// node make-icon.mjs

import fs from "node:fs";
import { Resvg } from "@resvg/resvg-js";

const assets = new URL("../../app/assets/", import.meta.url);
const svg = fs.readFileSync(new URL("icon.svg", assets));
const draw = (size) => new Resvg(svg, { fitTo: { mode: "width", value: size } }).render().asPng();

// Every size Windows asks for, from small lists in Explorer to the largest tiles. Each is drawn
// at its own size, so the small ones stay sharp.
const SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
const images = SIZES.map(draw);

// An .ico is a directory of images; PNG images inside it work on every Windows since Vista.
const header = Buffer.alloc(6 + 16 * SIZES.length);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(SIZES.length, 4);
let offset = header.length;
SIZES.forEach((size, i) => {
  const entry = 6 + 16 * i;
  // 0 stands for 256 in the one-byte width and height.
  header.writeUInt8(size % 256, entry);
  header.writeUInt8(size % 256, entry + 1);
  header.writeUInt16LE(1, entry + 4);
  header.writeUInt16LE(32, entry + 6);
  header.writeUInt32LE(images[i].length, entry + 8);
  header.writeUInt32LE(offset, entry + 12);
  offset += images[i].length;
});
fs.writeFileSync(new URL("icon.ico", assets), Buffer.concat([header, ...images]));

const largest = images[SIZES.length - 1];
fs.writeFileSync(new URL("icon.png", assets), largest);
fs.mkdirSync(new URL("public/", import.meta.url), { recursive: true });
fs.writeFileSync(new URL("public/icon.png", import.meta.url), largest);
console.log(`icon.ico: ${SIZES.join(", ")} px; icon.png: 256 px`);

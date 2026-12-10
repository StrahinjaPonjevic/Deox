// The disk as a city: the treemap of the demo folder stood up in 3D, where every file is a block
// and its height grows with its size. Pure data and timing, shared by the scene and the labels.

import { Easing, interpolate, random } from "remotion";
import { CatmullRomCurve3, Color, PerspectiveCamera, Vector3 } from "three";

/** Frames at which each part of the video starts. */
export const T = { scan: 12, scanLength: 92, explore: 130, clean: 236, safe: 330, end: 440, total: 580 };

export const FOV = 35;
export const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;

/** The colors of the app itself (app/src/ui.rs). */
export const BG = "#15191D";
export const TEAL = "#4FC3A8";
export const SAFE = "#E8602F";
export const REVIEW = "#E5A042";
/** The file type colors of the map in the dark theme (app/src/extensions.rs). */
const KIND_COLORS = { mp4: "#3987E5", pak: "#D55181", vhdx: "#0CA30C", other: "#36414B" };
/** What a block that is not a suggestion turns to in the cleanup colors. */
export const KEPT = "#262E35";

export type Level = "safe" | "review";
type Kind = keyof typeof KIND_COLORS;
interface Entry {
  name: string;
  gb?: number;
  kind?: Kind;
  level?: Level;
  children?: Entry[];
}

/** `count` files that fall off in size like real ones do, adding up to `total`. */
const series = (name: string, count: number, total: number, kind: Kind = "other", level?: Level): Entry[] => {
  const weights = Array.from({ length: count }, (_, i) => 0.9 ** i);
  const sum = weights.reduce((a, b) => a + b, 0);
  return weights.map((w, i) => ({ name: `${name} ${i + 1}`, gb: (total * w) / sum, kind, level }));
};

/** C:\Users\Alex, the folder the README screenshots show: 61.8 GB, of which 21.7 GB are suggestions. */
const DISK: Entry[] = [
  { name: "Videos", children: [{ name: "Vacation 2025", children: series("clip", 22, 17.2, "mp4") }, ...series("video", 16, 3.9, "mp4")] },
  {
    name: "Downloads",
    children: [
      { name: "vm-backup.vhdx", gb: 9.2, kind: "vhdx", level: "review" },
      { name: "ubuntu-24.04-desktop-amd64.iso", gb: 5.8, level: "review" },
      { name: "holiday-photos.zip", gb: 2.04 },
      { name: "holiday-photos (1).zip", gb: 2.04, level: "review" },
      { name: "photo-editor-setup.exe", gb: 0.42, level: "review" },
    ],
  },
  { name: "Games", children: series("pak", 14, 12.4, "pak") },
  { name: "Pictures", children: series("photo", 24, 2.2) },
  {
    name: "AppData",
    children: [
      { name: "ClipStudio Video", gb: 1.1, level: "review" },
      { name: "Cache", children: series("cache", 6, 0.57, "other", "safe") },
      { name: "Temp", children: series("temp", 5, 0.52, "other", "safe") },
    ],
  },
  {
    name: "Projects",
    children: [
      { name: "target", gb: 1.9, level: "review" },
      { name: "node_modules", gb: 0.15, level: "review" },
      ...series("source", 3, 0.06),
    ],
  },
  { name: "Music", children: series("song", 18, 2.0) },
  { name: "Documents", children: series("doc", 10, 0.47) },
];

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** The squarified layout of core/src/treemap.rs, for sizes sorted largest first. */
export const squarify = (sizes: number[], bounds: Rect): Rect[] => {
  const total = sizes.reduce((a, s) => a + s, 0);
  const areas = sizes.map((s) => (s * bounds.w * bounds.h) / total);
  const worst = (row: number[], sum: number, side: number) =>
    Math.max((side * side * Math.max(...row)) / (sum * sum), (sum * sum) / (side * side * Math.min(...row)));
  const rects: Rect[] = [];
  const rest = { ...bounds };
  let start = 0;
  while (start < areas.length) {
    const side = Math.min(rest.w, rest.h);
    let end = start + 1;
    let sum = areas[start];
    while (end < areas.length && worst(areas.slice(start, end + 1), sum + areas[end], side) <= worst(areas.slice(start, end), sum, side)) {
      sum += areas[end];
      end += 1;
    }
    const thickness = sum / side;
    const alongColumn = rest.w >= rest.h;
    let offset = 0;
    for (let i = start; i < end; i++) {
      const length = areas[i] / thickness;
      rects.push(alongColumn ? { x: rest.x, y: rest.y + offset, w: thickness, h: length } : { x: rest.x + offset, y: rest.y, w: length, h: thickness });
      offset += length;
    }
    if (alongColumn) {
      rest.x += thickness;
      rest.w -= thickness;
    } else {
      rest.y += thickness;
      rest.h -= thickness;
    }
    start = end;
  }
  const covered = rects.reduce((a, r) => a + r.w * r.h, 0);
  console.assert(Math.abs(covered - bounds.w * bounds.h) < 1e-6 * bounds.w * bounds.h, "squarify leaves a gap", covered);
  return rects;
};

const inset = (r: Rect, by: number): Rect => ({ x: r.x + by, y: r.y + by, w: Math.max(0, r.w - 2 * by), h: Math.max(0, r.h - 2 * by) });

export interface Block {
  name: string;
  gb: number;
  level?: Level;
  /** Center and footprint on the ground (x, z), and height. */
  x: number;
  z: number;
  w: number;
  d: number;
  h: number;
  color: Color;
  status: Color;
  /** Frame at which the scan reaches it and it rises. */
  rise: number;
  /** For a suggestion: frame at which it starts to melt into the Recycle Bin. */
  melt: number;
  /** For the rest: where it goes in the logo, and when it leaves for there. */
  tile: number;
  target: Rect;
  leave: number;
}

/** The city covers 48 × 30 units around the origin; folders are apart by streets, files by alleys. */
const CITY: Rect = { x: -24, y: -15, w: 48, h: 30 };
const STREET = 1.3;
const ALLEY = 0.4;
/** The scan ring reaches the far corners at this radius. */
const REACH = 30;

const sizeOf = (e: Entry): number => e.gb ?? e.children!.reduce((a, c) => a + sizeOf(c), 0);
/** Ground and height both grow with the square root of the size, so a block's volume is its size. */
const groundOf = (e: Entry): number => (e.gb ? Math.sqrt(e.gb) : e.children!.reduce((a, c) => a + groundOf(c), 0));

export const BLOCKS: Block[] = [];
export const FOLDERS = new Map<string, { x: number; z: number; top: number; gb: number }>();

const place = (entries: Entry[], bounds: Rect, gap: number) => {
  const sorted = [...entries].sort((a, b) => groundOf(b) - groundOf(a));
  squarify(sorted.map(groundOf), bounds).forEach((cell, i) => {
    const entry = sorted[i];
    const r = inset(cell, gap / 2);
    if (entry.children) {
      const first = BLOCKS.length;
      place(entry.children, r, ALLEY);
      const top = Math.max(...BLOCKS.slice(first).map((b) => b.h));
      FOLDERS.set(entry.name, { x: r.x + r.w / 2, z: r.y + r.h / 2, top, gb: sizeOf(entry) });
      return;
    }
    const x = r.x + r.w / 2;
    const z = r.y + r.h / 2;
    const reached = Math.min(1, Math.hypot(x, z) / REACH);
    BLOCKS.push({
      name: entry.name,
      gb: entry.gb!,
      level: entry.level,
      x,
      z,
      w: r.w,
      d: r.h,
      h: 0.4 + 4 * Math.sqrt(entry.gb!),
      color: new Color(KIND_COLORS[entry.kind ?? "other"]),
      status: new Color(entry.level === "safe" ? SAFE : entry.level === "review" ? REVIEW : KEPT),
      // The inverse of the ring's ease-out, so a block rises the moment the ring passes it.
      rise: T.scan + (1 - Math.sqrt(1 - reached)) * T.scanLength,
      melt: 0,
      tile: 0,
      target: r,
      leave: 0,
    });
  });
};
place(DISK, CITY, STREET);

export const TOTAL_GB = 61.8;
export const TOTAL_FILES = 2054;
export const FOUND_GB = 21.7;

export const ringRadius = (frame: number) =>
  REACH * 1.08 * interpolate(frame, [T.scan, T.scan + T.scanLength], [0, 1], { ...clamp, easing: Easing.out(Easing.quad) });

/** The Recycle Bin rises right of the city. */
export const BIN = { x: 31, z: 2, height: 6.5, top: 3.2, bottom: 2.5 };
export const MELT = 22;

const found = BLOCKS.filter((b) => b.level).sort((a, b) => Math.hypot(a.x - BIN.x, a.z - BIN.z) - Math.hypot(b.x - BIN.x, b.z - BIN.z));
found.forEach((b, i) => {
  b.melt = T.safe + 18 + i * 3;
});

export interface Particle {
  color: Color;
  gb: number;
  emit: number;
  arrive: number;
  from: Vector3;
  via: Vector3;
  to: Vector3;
}

/** Each suggestion melts from the top into sparks that arc into the bin. */
export const PARTICLES: Particle[] = found.flatMap((b, bi) => {
  const count = Math.round(Math.min(420, Math.max(50, 40 * Math.sqrt(b.w * b.d * b.h))));
  return Array.from({ length: count }, (_, i) => {
    const r = (k: string) => random(`${bi}-${i}-${k}`);
    const melted = r("u");
    const emit = b.melt + melted * MELT;
    const from = new Vector3(b.x + (r("x") - 0.5) * b.w, b.h * (1 - melted), b.z + (r("z") - 0.5) * b.d);
    const angle = r("a") * Math.PI * 2;
    const spread = Math.sqrt(r("s")) * BIN.top * 0.75;
    const to = new Vector3(BIN.x + Math.cos(angle) * spread, BIN.height + 0.2, BIN.z + Math.sin(angle) * spread);
    const via = from.clone().lerp(to, 0.5);
    via.y += 6 + r("h") * 7 + from.distanceTo(to) * 0.18;
    via.x += (r("vx") - 0.5) * 4;
    via.z += (r("vz") - 0.5) * 4;
    return { color: b.status, gb: b.gb / count, emit, arrive: emit + 30 + r("f") * 14, from, via, to };
  });
});

/** GB that reached the bin by `frame`. */
export const binnedGb = (frame: number) => PARTICLES.reduce((a, p) => (p.arrive <= frame ? a + p.gb : a), 0);

/** The app icon, also a treemap, laid on the ground at the city's center: the panel and its three tiles. */
const ICON = 24;
const svg = (x: number, y: number, w: number, h: number): Rect => ({ x: ((x - 128) * ICON) / 240, y: ((y - 128) * ICON) / 240, w: (w * ICON) / 240, h: (h * ICON) / 240 });
export const PANEL_RECT = svg(8, 8, 240, 240);
export const PANEL_RADIUS = (56 * ICON) / 240;
export const PANEL_DEPTH = 0.8;
export const TILE_RADIUS = (14 * ICON) / 240;
export const TILE_DEPTH = 0.9;
export const TILES = [
  { rect: svg(40, 40, 104, 176), color: "#48B298" },
  { rect: svg(152, 40, 64, 92), color: "#2F8C77" },
  { rect: svg(152, 140, 64, 76), color: "#FF7A1F" },
];

// The blocks that stay fly into the tiles nearest to where they stand: the left of the city
// into the large tile, the rest by depth into the two on the right.
{
  const kept = BLOCKS.filter((b) => !b.level).sort((a, b) => a.x - b.x);
  const keptGb = kept.reduce((a, b) => a + b.gb, 0);
  const areas = TILES.map((t) => t.rect.w * t.rect.h);
  const allArea = areas.reduce((a, b) => a + b, 0);
  const groups: Block[][] = [[], [], []];
  let acc = 0;
  const right: Block[] = [];
  for (const b of kept) {
    (acc < (keptGb * areas[0]) / allArea ? groups[0] : right).push(b);
    acc += b.gb;
  }
  right.sort((a, b) => a.z - b.z);
  const rightGb = right.reduce((a, b) => a + b.gb, 0);
  acc = 0;
  for (const b of right) {
    groups[acc < (rightGb * areas[1]) / (areas[1] + areas[2]) ? 1 : 2].push(b);
    acc += b.gb;
  }
  groups.forEach((group, tile) => {
    group.sort((a, b) => b.gb - a.gb);
    squarify(
      group.map((b) => b.gb),
      TILES[tile].rect,
    ).forEach((cell, i) => {
      const b = group[i];
      b.tile = tile;
      b.target = cell;
      b.leave = T.end + 8 + random(`leave-${b.name}`) * 18;
    });
  });
}
export const FLIGHT = 36;

/** Where the camera is and what it looks at, frame by frame, through these keys. */
const KEYS: { f: number; pos: [number, number, number]; look: [number, number, number] }[] = [
  { f: 0, pos: [-10, 2.5, 44], look: [0, 4, 0] },
  { f: 60, pos: [-6, 6, 34], look: [0, 3.5, 0] },
  { f: 125, pos: [-24, 17, 34], look: [0, 3, 0] },
  { f: 185, pos: [-36, 40, 36], look: [2, 7, -2] },
  { f: 240, pos: [4, 40, 46], look: [8, 3, 0] },
  { f: 290, pos: [-6, 46, 42], look: [15, 5, -1] },
  { f: 340, pos: [2, 40, 46], look: [18, 4, 0] },
  { f: 410, pos: [14, 30, 46], look: [21, 3, 0] },
  { f: 465, pos: [8, 58, 46], look: [4, 0, 8] },
  { f: 520, pos: [0, 150, 41], look: [0, 0, 19] },
  { f: T.total, pos: [0, 144, 40], look: [0, 0, 19] },
];
const PATH = new CatmullRomCurve3(KEYS.map((k) => new Vector3(...k.pos)), false, "centripetal");
const LOOK = new CatmullRomCurve3(KEYS.map((k) => new Vector3(...k.look)), false, "centripetal");

export const placeCamera = (camera: PerspectiveCamera, frame: number) => {
  const u = interpolate(
    frame,
    KEYS.map((k) => k.f),
    KEYS.map((_, i) => i / (KEYS.length - 1)),
    clamp,
  );
  camera.position.copy(PATH.getPoint(u));
  camera.lookAt(LOOK.getPoint(u));
  camera.updateMatrixWorld();
};

const VIEW = new PerspectiveCamera(FOV, 1, 0.5, 800);
/** Where a point of the scene lands in the picture, for the labels drawn over it. */
export const project = (frame: number, point: [number, number, number], width: number, height: number) => {
  VIEW.aspect = width / height;
  VIEW.updateProjectionMatrix();
  placeCamera(VIEW, frame);
  const v = new Vector3(...point).project(VIEW);
  return { x: ((v.x + 1) / 2) * width, y: ((1 - v.y) / 2) * height };
};

import { loadFont } from "@remotion/fonts";
import React from "react";
import { AbsoluteFill, Easing, Img, interpolate, spring, staticFile, useCurrentFrame, useVideoConfig } from "remotion";
import { City } from "./City";
import { BG, BIN, binnedGb, BLOCKS, clamp, FOLDERS, project, REVIEW, SAFE, T, TEAL, TOTAL_FILES, TOTAL_GB } from "./disk";

// The fonts and colors of the app itself (app/assets/fonts, app/src/ui.rs).
loadFont({ family: "Lato", url: staticFile("fonts/Lato-Light.ttf"), weight: "300" });
loadFont({ family: "JetBrains Mono", url: staticFile("fonts/JetBrainsMono.ttf") });

export { BG, TEAL };
export const PANEL = "#1D2329";
export const BORDER = "#2E3841";
export const TEXT = "#E6ECF0";
export const MUTED = "#9AA7B2";
export const SANS = "Lato, sans-serif";
export const MONO = "'JetBrains Mono', monospace";
export const BAR = 32;

export const INTRO_FRAMES = T.total;

/** Text over the moving scene stays readable on bright towers too. */
const SHADOW = "0 2px 14px rgba(0, 0, 0, 0.85)";

/** Fades in over the first `edge` frames of [start, end) and out over the last. */
const fade = (frame: number, start: number, end: number, edge = 8) =>
  interpolate(frame, [start, start + edge, end - edge, end], [0, 1, 1, 0], clamp);

const rising = (frame: number, start: number, by = 14) =>
  interpolate(frame, [start, start + 14], [by, 0], { ...clamp, easing: Easing.out(Easing.cubic) });

export const TitleBar = () => (
  <div
    style={{
      height: BAR,
      background: BG,
      borderBottom: `1px solid ${BORDER}`,
      display: "flex",
      alignItems: "center",
      padding: "0 14px",
      fontFamily: SANS,
      fontSize: 14,
      color: MUTED,
    }}
  >
    <Img src={staticFile("icon.png")} style={{ width: 16, height: 16, marginRight: 10 }} />
    Deox
    <div style={{ flex: 1 }} />
    <div style={{ display: "flex", gap: 26, fontSize: 13 }}>
      <span>—</span>
      <span>☐</span>
      <span>✕</span>
    </div>
  </div>
);

/** Where a point of the 3D scene is in the picture, this frame. */
const useProjector = () => {
  const frame = useCurrentFrame();
  const { width, height } = useVideoConfig();
  return (point: [number, number, number]) => project(frame, point, width, height);
};

const Caption: React.FC<{ start: number; end: number; step: string; text: string }> = ({ start, end, step, text }) => {
  const frame = useCurrentFrame();
  const opacity = fade(frame, start, end, 10);
  if (opacity === 0) {
    return null;
  }
  return (
    <div style={{ position: "absolute", left: 72, top: 48, opacity, transform: `translateY(${rising(frame, start, 16)}px)`, textShadow: SHADOW }}>
      <div style={{ fontFamily: MONO, fontSize: 15, letterSpacing: 4, color: TEAL }}>{step}</div>
      <div style={{ fontFamily: SANS, fontWeight: 300, fontSize: 42, color: TEXT, marginTop: 8 }}>{text}</div>
    </div>
  );
};

/** Files and bytes counted as the scan ring passes the blocks. */
const ScanCount = () => {
  const frame = useCurrentFrame();
  const opacity = fade(frame, T.scan, T.explore + 6, 10);
  if (opacity === 0) {
    return null;
  }
  const all = BLOCKS.reduce((a, b) => a + b.gb, 0);
  const share = BLOCKS.reduce((a, b) => (b.rise <= frame ? a + b.gb : a), 0) / all;
  const stat = (value: string, label: string) => (
    <div>
      <div style={{ fontFamily: MONO, fontSize: 34, color: TEXT }}>{value}</div>
      <div style={{ fontFamily: SANS, fontWeight: 300, fontSize: 18, color: MUTED, marginTop: 2 }}>{label}</div>
    </div>
  );
  return (
    <div style={{ position: "absolute", left: 72, bottom: 52, opacity, textShadow: SHADOW }}>
      <div style={{ fontFamily: MONO, fontSize: 16, color: MUTED, marginBottom: 12 }}>C:\Users\Alex</div>
      <div style={{ display: "flex", gap: 44 }}>
        {stat(Math.round(TOTAL_FILES * share).toLocaleString("en-US"), "files")}
        {stat(`${(TOTAL_GB * share).toFixed(1)} GB`, "scanned")}
      </div>
    </div>
  );
};

/** A name pinned over a point of the city by a thin line. */
const Pin: React.FC<{ at: [number, number, number]; start: number; end: number; children: React.ReactNode }> = ({ at, start, end, children }) => {
  const frame = useCurrentFrame();
  const where = useProjector();
  const opacity = fade(frame, start, end, 10);
  if (opacity === 0) {
    return null;
  }
  const { x, y } = where(at);
  return (
    <div
      style={{
        position: "absolute",
        left: x,
        top: y,
        opacity,
        transform: `translate(-50%, calc(-100% + ${rising(frame, start)}px))`,
        textAlign: "center",
        textShadow: SHADOW,
      }}
    >
      {children}
      <div style={{ width: 1, height: 34, background: "rgba(230, 236, 240, 0.55)", margin: "8px auto 0" }} />
      <div style={{ width: 7, height: 7, borderRadius: 4, background: TEXT, margin: "0 auto", transform: "translateY(3px)" }} />
    </div>
  );
};

const FolderPins = () => (
  <>
    {["Videos", "Downloads", "Games"].map((name, i) => {
      const folder = FOLDERS.get(name)!;
      return (
        <Pin key={name} at={[folder.x, folder.top + 0.4, folder.z]} start={T.explore + 16 + i * 9} end={T.clean + 8}>
          <div style={{ fontFamily: SANS, fontWeight: 300, fontSize: 28, color: TEXT }}>{name}</div>
          <div style={{ fontFamily: MONO, fontSize: 18, color: MUTED, marginTop: 2 }}>{folder.gb.toFixed(1)} GB</div>
        </Pin>
      );
    })}
  </>
);

/** Reasons as the app gives them (core/rules/categories.toml). */
const SUGGESTIONS = [
  {
    at: "vm-backup.vhdx",
    size: "9.2 GB",
    level: "Review",
    reason: "A virtual disk, not changed in over six months.",
    dx: -110,
    dy: 30,
  },
  {
    at: "target",
    size: "1.9 GB",
    level: "Review",
    reason: "Build output of an inactive Rust or Maven project; the next build recreates it.",
    dx: 110,
    dy: 30,
  },
  {
    at: "Temp",
    size: "523.6 MB",
    level: "Safe",
    reason: "Temporary files that applications leave behind; not touched for over a week.",
    dx: 90,
    dy: -110,
  },
] as const;

const Suggestions = () => {
  const frame = useCurrentFrame();
  const where = useProjector();
  return (
    <>
      {SUGGESTIONS.map((s, i) => {
        const start = T.clean + 30 + i * 12;
        const opacity = fade(frame, start, T.safe + 14, 10);
        if (opacity === 0) {
          return null;
        }
        const block = BLOCKS.find((b) => b.name === s.at);
        const folder = FOLDERS.get(s.at);
        const anchor = where(block ? [block.x, block.h, block.z] : [folder!.x, folder!.top, folder!.z]);
        const grow = Easing.out(Easing.cubic)(interpolate(frame, [start, start + 12], [0, 1], clamp));
        const end = { x: anchor.x + s.dx * grow, y: anchor.y + s.dy * grow };
        const color = s.level === "Safe" ? SAFE : REVIEW;
        return (
          <React.Fragment key={s.at}>
            <svg style={{ position: "absolute", inset: 0, opacity }} width="100%" height="100%">
              <line x1={anchor.x} y1={anchor.y} x2={end.x} y2={end.y} stroke={color} strokeWidth={1.5} />
              <circle cx={anchor.x} cy={anchor.y} r={4.5} fill={color} />
            </svg>
            <div
              style={{
                position: "absolute",
                left: end.x,
                top: end.y,
                width: 290,
                transform: `translate(${s.dx < 0 ? "-100%" : "0"}, ${s.dy < 0 ? "-100%" : "0"})`,
                opacity: opacity * grow,
                background: "rgba(21, 25, 29, 0.88)",
                border: `1px solid ${BORDER}`,
                borderLeft: `3px solid ${color}`,
                borderRadius: 8,
                padding: "12px 16px",
                boxShadow: "0 12px 40px rgba(0, 0, 0, 0.5)",
              }}
            >
              <div style={{ display: "flex", alignItems: "baseline", fontFamily: MONO, fontSize: 15 }}>
                <span style={{ color }}>{s.level}</span>
                <span style={{ color: TEXT, marginLeft: "auto" }}>{s.size}</span>
              </div>
              <div style={{ fontFamily: SANS, fontWeight: 300, fontSize: 24, color: TEXT, marginTop: 4 }}>{s.at}</div>
              <div style={{ fontFamily: SANS, fontWeight: 300, fontSize: 16, lineHeight: 1.35, color: MUTED, marginTop: 4 }}>{s.reason}</div>
            </div>
          </React.Fragment>
        );
      })}
    </>
  );
};

const BinPin = () => {
  const frame = useCurrentFrame();
  return (
    <Pin at={[BIN.x, BIN.height + 0.6, BIN.z]} start={T.safe + 12} end={T.end + 4}>
      <div style={{ fontFamily: SANS, fontWeight: 300, fontSize: 28, color: TEXT }}>Recycle Bin</div>
      <div style={{ fontFamily: MONO, fontSize: 20, color: TEAL, marginTop: 2 }}>{binnedGb(frame).toFixed(1)} GB</div>
    </Pin>
  );
};

/** The name under the logo the city turned into. */
const EndCard = () => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const start = T.end + 66;
  const opacity = fade(frame, start, T.total + 12, 12);
  if (opacity === 0) {
    return null;
  }
  const grow = spring({ frame: frame - start, fps, config: { damping: 200 } });
  const later = spring({ frame: frame - start - 10, fps, config: { damping: 200 } });
  return (
    <AbsoluteFill style={{ alignItems: "center", paddingTop: 372, opacity }}>
      <div
        style={{
          fontFamily: SANS,
          fontWeight: 300,
          fontSize: 132,
          lineHeight: 1,
          letterSpacing: interpolate(grow, [0, 1], [30, 6]),
          color: TEXT,
          transform: `scale(${0.92 + 0.08 * grow})`,
        }}
      >
        Deox
      </div>
      <div style={{ width: 140 * grow, height: 3, background: TEAL, borderRadius: 2, margin: "20px 0 26px" }} />
      <div style={{ opacity: later, transform: `translateY(${(1 - later) * 14}px)`, textAlign: "center" }}>
        <div style={{ fontFamily: SANS, fontWeight: 300, fontSize: 32, color: MUTED }}>Free and open source, for Windows 10 and 11</div>
        <div style={{ fontFamily: MONO, fontSize: 22, color: TEAL, marginTop: 18 }}>github.com/StrahinjaPonjevic/Deox</div>
      </div>
    </AbsoluteFill>
  );
};

export const Intro = () => (
  <AbsoluteFill style={{ background: BG }}>
    <City />
    <AbsoluteFill style={{ background: "radial-gradient(ellipse at center, transparent 55%, rgba(8, 10, 12, 0.55) 100%)" }} />
    <ScanCount />
    <FolderPins />
    <Suggestions />
    <BinPin />
    <Caption start={T.scan - 6} end={T.explore} step="01  SCAN" text="A whole drive in seconds" />
    <Caption start={T.explore - 2} end={T.clean} step="02  EXPLORE" text="See where the space went" />
    <Caption start={T.clean - 2} end={T.safe} step="03  CLEAN UP" text="Every suggestion explains itself" />
    <Caption start={T.safe - 2} end={T.end + 4} step="04  STAY SAFE" text="Nothing is deleted. It goes to the Recycle Bin." />
    <EndCard />
  </AbsoluteFill>
);

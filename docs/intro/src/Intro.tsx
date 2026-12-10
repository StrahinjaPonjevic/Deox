import { loadFont } from "@remotion/fonts";
import React from "react";
import { AbsoluteFill, Easing, Img, interpolate, spring, staticFile, useCurrentFrame, useVideoConfig } from "remotion";

// The fonts and colors of the app itself (app/assets/fonts, app/src/ui.rs).
loadFont({ family: "Lato", url: staticFile("fonts/Lato-Light.ttf"), weight: "300" });
loadFont({ family: "JetBrains Mono", url: staticFile("fonts/JetBrainsMono.ttf") });

export const BG = "#15191D";
export const PANEL = "#1D2329";
export const BORDER = "#2E3841";
export const TEXT = "#E6ECF0";
export const MUTED = "#9AA7B2";
export const TEAL = "#4FC3A8";
export const SANS = "Lato, sans-serif";
export const MONO = "'JetBrains Mono', monospace";

/** The window that shows the app, sized to the stills (2200 × 1440). */
const WIDTH = 900;
const SCREEN_HEIGHT = Math.round((WIDTH * 1440) / 2200);
export const BAR = 32;
const LEFT = (1280 - WIDTH) / 2;
const TOP = 140;

export const INTRO_FRAMES = 520;

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const smooth = { ...clamp, easing: Easing.inOut(Easing.cubic) };

/** Fades in over the first `edge` frames of [start, end) and out over the last. */
const fade = (frame: number, start: number, end: number, edge = 8) =>
  interpolate(frame, [start, start + edge, end - edge, end], [0, 1, 1, 0], clamp);

/** A quick move from one zoom to another across [start, end), held before and after. */
const zoom = (frame: number, start: number, end: number, from: number, to: number) =>
  interpolate(frame, [start, end], [from, to], smooth);

const Layer: React.FC<{
  src: string;
  start: number;
  end: number;
  scale?: number;
  origin?: string;
  children?: React.ReactNode;
}> = ({ src, start, end, scale = 1, origin = "50% 50%", children }) => {
  const frame = useCurrentFrame();
  const opacity = fade(frame, start, end);
  if (opacity === 0) {
    return null;
  }
  return (
    <AbsoluteFill style={{ opacity, transform: `scale(${scale})`, transformOrigin: origin }}>
      <Img src={staticFile(src)} style={{ width: "100%", height: "100%" }} />
      {children}
    </AbsoluteFill>
  );
};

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

/** What the window shows, scene by scene, in frames of the whole video. */
const Screens = () => {
  const frame = useCurrentFrame();
  // The scan screen moves on as a real scan does, a few times a second.
  const scanStill = Math.min(6, Math.max(1, Math.floor((frame - 55) / 15) + 1));
  const highlight = interpolate(frame, [302, 312], [0, 1], clamp);
  return (
    <>
      <Layer src={`scan_${scanStill}.png`} start={55} end={150} scale={1.5} origin="0% 0%" />
      <Layer src="explorer.png" start={142} end={228} scale={zoom(frame, 172, 190, 1, 1.22)} origin="20% 85%" />
      <Layer src="videos.png" start={220} end={272} scale={1.22} origin="20% 85%" />
      <Layer src="cleanup.png" start={264} end={362} scale={zoom(frame, 282, 300, 1, 1.32)} origin="8% 40%">
        <div
          style={{
            position: "absolute",
            left: "1.2%",
            top: "33.2%",
            width: "54%",
            height: "14.2%",
            borderRadius: 8,
            border: `3px solid ${TEAL}`,
            boxShadow: `0 0 24px rgba(79, 195, 168, 0.45)`,
            opacity: highlight,
            transform: `scale(${interpolate(highlight, [0, 1], [1.04, 1])})`,
          }}
        />
      </Layer>
      <Layer src="confirm.png" start={354} end={450} scale={zoom(frame, 376, 394, 1.1, 1.55)} origin="50% 48%" />
    </>
  );
};

const AppWindow = () => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const enter = spring({ frame: frame - 55, fps, config: { damping: 200 } });
  const leave = interpolate(frame, [430, 450], [0, 1], clamp);
  if (frame < 55 || leave === 1) {
    return null;
  }
  return (
    <div
      style={{
        position: "absolute",
        left: LEFT,
        top: TOP,
        width: WIDTH,
        borderRadius: 12,
        overflow: "hidden",
        border: `1px solid ${BORDER}`,
        background: PANEL,
        boxShadow: "0 40px 90px rgba(0, 0, 0, 0.6)",
        opacity: enter * (1 - leave),
        transform: `translateY(${(1 - enter) * 70}px) scale(${0.96 + 0.04 * enter - 0.03 * leave})`,
      }}
    >
      <TitleBar />
      <div style={{ position: "relative", height: SCREEN_HEIGHT, overflow: "hidden" }}>
        <Screens />
      </div>
    </div>
  );
};

const Caption: React.FC<{ start: number; end: number; step: string; text: string }> = ({ start, end, step, text }) => {
  const frame = useCurrentFrame();
  const opacity = fade(frame, start, end, 10);
  if (opacity === 0) {
    return null;
  }
  const rise = interpolate(frame, [start, start + 14], [16, 0], { ...clamp, easing: Easing.out(Easing.cubic) });
  return (
    <div style={{ position: "absolute", left: LEFT, top: 34, opacity, transform: `translateY(${rise}px)` }}>
      <div style={{ fontFamily: MONO, fontSize: 15, letterSpacing: 4, color: TEAL }}>{step}</div>
      <div style={{ fontFamily: SANS, fontWeight: 300, fontSize: 42, color: TEXT, marginTop: 8 }}>{text}</div>
    </div>
  );
};

/** The name, large, with a line under it that grows. Shared by the first and the last card. */
const Card: React.FC<{ start: number; end: number; lines: React.ReactNode }> = ({ start, end, lines }) => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const opacity = fade(frame, start, end, 12);
  if (opacity === 0) {
    return null;
  }
  const grow = spring({ frame: frame - start, fps, config: { damping: 200 } });
  const later = spring({ frame: frame - start - 10, fps, config: { damping: 200 } });
  return (
    <AbsoluteFill style={{ alignItems: "center", justifyContent: "center", opacity }}>
      <Img
        src={staticFile("icon.png")}
        style={{ width: 120, height: 120, marginBottom: 16, opacity: grow, transform: `scale(${0.8 + 0.2 * grow})` }}
      />
      <div
        style={{
          fontFamily: SANS,
          fontWeight: 300,
          fontSize: 150,
          letterSpacing: interpolate(grow, [0, 1], [30, 6]),
          color: TEXT,
          transform: `scale(${0.92 + 0.08 * grow})`,
        }}
      >
        Deox
      </div>
      <div style={{ width: 140 * grow, height: 3, background: TEAL, borderRadius: 2, margin: "18px 0 30px" }} />
      <div style={{ opacity: later, transform: `translateY(${(1 - later) * 14}px)`, textAlign: "center" }}>{lines}</div>
    </AbsoluteFill>
  );
};

export const Intro = () => (
  <AbsoluteFill style={{ background: BG }}>
    <Card
      start={0}
      end={64}
      lines={<div style={{ fontFamily: SANS, fontWeight: 300, fontSize: 38, color: MUTED }}>See what fills your disk.</div>}
    />
    <AppWindow />
    <Caption start={55} end={148} step="01  SCAN" text="A whole drive in seconds" />
    <Caption start={146} end={268} step="02  EXPLORE" text="See where the space went" />
    <Caption start={266} end={358} step="03  CLEAN UP" text="Every suggestion explains itself" />
    <Caption start={356} end={448} step="04  STAY SAFE" text="Nothing is deleted. It goes to the Recycle Bin." />
    <Card
      start={444}
      end={INTRO_FRAMES + 12}
      lines={
        <>
          <div style={{ fontFamily: SANS, fontWeight: 300, fontSize: 34, color: MUTED }}>
            Free and open source, for Windows 10 and 11
          </div>
          <div style={{ fontFamily: MONO, fontSize: 22, color: TEAL, marginTop: 22 }}>github.com/StrahinjaPonjevic/Deox</div>
        </>
      }
    />
  </AbsoluteFill>
);

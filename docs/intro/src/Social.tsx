import { AbsoluteFill, Img, staticFile } from "remotion";
import { BG, BORDER, MONO, MUTED, PANEL, SANS, TEAL, TEXT, TitleBar } from "./Intro";

/** The picture GitHub shows when a link to the repository is shared (Settings → Social preview). */
export const SOCIAL_WIDTH = 1280;
export const SOCIAL_HEIGHT = 640;

/** The app window runs off the right edge, so the text column keeps the room it needs. */
const WINDOW = { left: 600, top: 96, width: 780 };

const POINTS = ["A whole C: drive in about 4 seconds", "Every suggestion explained", "Recycle Bin only, no telemetry"];

export const Social = () => (
  <AbsoluteFill style={{ background: BG }}>
    <div style={{ position: "absolute", left: 72, top: 0, bottom: 0, width: 500, display: "flex", flexDirection: "column", justifyContent: "center" }}>
      <div style={{ display: "flex", alignItems: "center", gap: 28 }}>
        <Img src={staticFile("icon.png")} style={{ width: 104, height: 104 }} />
        <div style={{ fontFamily: SANS, fontWeight: 300, fontSize: 120, letterSpacing: 6, color: TEXT, lineHeight: 1 }}>Deox</div>
      </div>
      <div style={{ width: 110, height: 3, background: TEAL, borderRadius: 2, margin: "26px 0 26px" }} />
      <div style={{ fontFamily: SANS, fontWeight: 300, fontSize: 32, lineHeight: 1.3, color: TEXT }}>
        See what fills your Windows disk,
        <br />
        and clean it up without the risk.
      </div>
      <div style={{ marginTop: 30, display: "flex", flexDirection: "column", gap: 12 }}>
        {POINTS.map((point) => (
          <div key={point} style={{ fontFamily: MONO, fontSize: 18, color: MUTED, display: "flex", alignItems: "center" }}>
            <div style={{ width: 8, height: 8, borderRadius: 2, background: TEAL, marginRight: 14 }} />
            {point}
          </div>
        ))}
      </div>
    </div>
    <div
      style={{
        position: "absolute",
        left: WINDOW.left,
        top: WINDOW.top,
        width: WINDOW.width,
        borderRadius: 12,
        overflow: "hidden",
        border: `1px solid ${BORDER}`,
        background: PANEL,
        boxShadow: "0 40px 90px rgba(0, 0, 0, 0.6)",
      }}
    >
      <TitleBar />
      <Img
        src={staticFile("explorer.png")}
        style={{ display: "block", width: WINDOW.width, height: Math.round((WINDOW.width * 1440) / 2200) }}
      />
    </div>
  </AbsoluteFill>
);

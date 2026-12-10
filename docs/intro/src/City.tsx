import { useFrame, useThree } from "@react-three/fiber";
import { ThreeCanvas } from "@remotion/three";
import React, { useEffect, useLayoutEffect, useMemo } from "react";
import { Easing, interpolate, spring, useCurrentFrame, useVideoConfig } from "remotion";
import {
  AdditiveBlending,
  BoxGeometry,
  BufferAttribute,
  BufferGeometry,
  CanvasTexture,
  Color,
  CylinderGeometry,
  DoubleSide,
  EdgesGeometry,
  ExtrudeGeometry,
  Fog,
  HalfFloatType,
  PerspectiveCamera,
  Shape,
  Vector2,
  WebGLRenderTarget,
} from "three";
import { EffectComposer } from "three/examples/jsm/postprocessing/EffectComposer.js";
import { OutputPass } from "three/examples/jsm/postprocessing/OutputPass.js";
import { RenderPass } from "three/examples/jsm/postprocessing/RenderPass.js";
import { UnrealBloomPass } from "three/examples/jsm/postprocessing/UnrealBloomPass.js";
import {
  BG,
  BIN,
  BLOCKS,
  Block,
  clamp,
  FLIGHT,
  FOV,
  KEPT,
  MELT,
  PANEL_DEPTH,
  PANEL_RADIUS,
  PANEL_RECT,
  PARTICLES,
  placeCamera,
  Rect,
  ringRadius,
  T,
  TEAL,
  TILE_DEPTH,
  TILE_RADIUS,
  TILES,
} from "./disk";

/** Colors above 1 are what the bloom picks up. */
const hot = (color: string | Color, by: number) => new Color(color).multiplyScalar(by);

/** One box with its base on the ground, scaled into every block. */
const BOX = new BoxGeometry(1, 1, 1).translate(0, 0.5, 0);
const EDGES = new EdgesGeometry(BOX);
const WHITE = new Color("#ffffff");

const GATHER = T.end + 62;
const SOLID = T.end + 72;

/** Renders through the bloom and moves the camera; runs after everything else each frame. */
const Effects = () => {
  const { gl, scene, camera, size } = useThree();
  const frame = useCurrentFrame();
  const composer = useMemo(() => {
    const target = new WebGLRenderTarget(size.width, size.height, { type: HalfFloatType, samples: 4 });
    const c = new EffectComposer(gl, target);
    c.addPass(new RenderPass(scene, camera));
    c.addPass(new UnrealBloomPass(new Vector2(size.width, size.height), 0.6, 0.3, 0.9));
    c.addPass(new OutputPass());
    return c;
  }, [gl, scene, camera, size]);
  useEffect(() => () => composer.dispose(), [composer]);
  useFrame(() => {
    placeCamera(camera as PerspectiveCamera, frame);
    const fog = scene.fog as Fog;
    fog.near = interpolate(frame, [T.end, T.end + 60], [48, 400], clamp);
    fog.far = interpolate(frame, [T.end, T.end + 60], [125, 800], clamp);
    composer.render();
  }, 1);
  return null;
};

const Ground = () => {
  const frame = useCurrentFrame();
  const shown = interpolate(frame, [0, 10, T.end + 20, T.end + 60], [0, 1, 1, 0], clamp);
  const radius = ringRadius(frame);
  const ring = interpolate(frame, [T.scan, T.scan + 8, T.scan + T.scanLength - 10, T.scan + T.scanLength + 6], [0, 1, 1, 0], clamp);
  return (
    <>
      <mesh rotation={[-Math.PI / 2, 0, 0]} receiveShadow>
        <planeGeometry args={[400, 400]} />
        <meshStandardMaterial color="#101418" roughness={1} transparent opacity={shown} />
      </mesh>
      <gridHelper args={[200, 100, "#24313B", "#24313B"]} position={[0, 0.01, 0]} material-transparent material-opacity={0.55 * shown} />
      {ring > 0 && (
        <group rotation={[-Math.PI / 2, 0, 0]} position={[0, 0.04, 0]} scale={[radius, radius, 1]}>
          <mesh>
            <ringGeometry args={[0.965, 1, 160]} />
            <meshBasicMaterial color={hot(TEAL, 4)} toneMapped={false} transparent opacity={ring} side={DoubleSide} depthWrite={false} />
          </mesh>
          <mesh>
            <ringGeometry args={[0.8, 0.965, 160]} />
            <meshBasicMaterial color={TEAL} transparent opacity={0.06 * ring} side={DoubleSide} depthWrite={false} />
          </mesh>
        </group>
      )}
    </>
  );
};

const inset = (r: Rect, by: number): Rect => ({ x: r.x + by, y: r.y + by, w: Math.max(0.01, r.w - 2 * by), h: Math.max(0.01, r.h - 2 * by) });
const mix = (a: number, b: number, t: number) => a + (b - a) * t;

const CityBlock: React.FC<{ b: Block }> = ({ b }) => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const up = spring({ frame: frame - b.rise, fps, config: { damping: 11, stiffness: 140, mass: 0.7 } });
  if (up <= 0.002 || frame > SOLID + 8) {
    return null;
  }
  // The cleanup colors sweep over the city from left to right, as the map's color switch does.
  const sweep = T.clean + 4 + ((b.x + 24) / 48) * 18;
  const status = interpolate(frame, [sweep, sweep + 10], [0, 1], clamp);
  // A suggestion turns a dark shade of its level with its edges alight; the rest go dark.
  const color = b.color.clone().lerp(b.level ? new Color(KEPT).lerp(b.status, 0.35) : b.status, status);
  const edgeColor = color.clone().lerp(WHITE, 0.3);
  const flash = interpolate(frame - b.rise, [0, 3, 30], [0, 1, 0], clamp);
  let { x, z, w, d } = b;
  let y = 0;
  let height = b.h * up;
  let glow = 0.12;
  let edges = 0.5;
  if (b.level) {
    const melted = interpolate(frame, [b.melt, b.melt + MELT], [0, 1], clamp);
    if (melted >= 1) {
      return null;
    }
    height *= 1 - melted;
    // It glows hotter as it melts.
    color.lerp(b.status, melted);
    edgeColor.lerp(hot(b.status, 2.6), status);
    glow = status * (0.3 + 0.15 * Math.sin(frame / 4 + b.x)) + 1.4 * melted;
    edges += status;
  } else {
    const m = Easing.inOut(Easing.cubic)(interpolate(frame, [b.leave, b.leave + FLIGHT], [0, 1], clamp));
    const cell = inset(b.target, interpolate(frame, [GATHER, GATHER + 8], [0.14, 0], clamp));
    x = mix(x, cell.x + cell.w / 2, m);
    z = mix(z, cell.y + cell.h / 2, m);
    w = mix(w, cell.w, m);
    d = mix(d, cell.h, m);
    y = mix(0, PANEL_DEPTH, m) + Math.sin(Math.PI * m) * 7;
    height = mix(height, TILE_DEPTH, m);
    color.lerp(new Color(TILES[b.tile].color), m);
    glow = mix(glow, b.tile === 2 ? 0.9 : 0.25, m);
    edges *= 1 - m;
  }
  edgeColor.lerp(hot(TEAL, 3), flash);
  return (
    <group position={[x, y, z]} scale={[w, Math.max(0.001, height), d]}>
      <mesh geometry={BOX} castShadow receiveShadow>
        <meshStandardMaterial color={color} emissive={b.level ? hot(b.status, 1) : color} emissiveIntensity={glow} roughness={0.5} metalness={0.15} />
      </mesh>
      {edges > 0.01 && (
        <lineSegments geometry={EDGES}>
          <lineBasicMaterial color={edgeColor} transparent opacity={Math.min(1, edges + flash)} />
        </lineSegments>
      )}
    </group>
  );
};

/** A soft round dot for the sparks. */
const DOT = (() => {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 64;
  const ctx = canvas.getContext("2d")!;
  const g = ctx.createRadialGradient(32, 32, 0, 32, 32, 32);
  g.addColorStop(0, "rgba(255,255,255,1)");
  g.addColorStop(0.35, "rgba(255,255,255,0.6)");
  g.addColorStop(1, "rgba(255,255,255,0)");
  ctx.fillStyle = g;
  ctx.fillRect(0, 0, 64, 64);
  return new CanvasTexture(canvas);
})();

const Sparks = () => {
  const frame = useCurrentFrame();
  const geometry = useMemo(() => {
    const g = new BufferGeometry();
    g.setAttribute("position", new BufferAttribute(new Float32Array(PARTICLES.length * 3), 3));
    g.setAttribute("color", new BufferAttribute(new Float32Array(PARTICLES.length * 3), 3));
    return g;
  }, []);
  useLayoutEffect(() => {
    const position = geometry.getAttribute("position") as BufferAttribute;
    const color = geometry.getAttribute("color") as BufferAttribute;
    const teal = new Color(TEAL);
    const c = new Color();
    PARTICLES.forEach((p, i) => {
      let s = (frame - p.emit) / (p.arrive - p.emit);
      // Additive blending: black draws nothing, so a spark not yet out or already in is black.
      let bright = 0;
      if (s >= 0) {
        const after = frame - p.arrive;
        bright = s < 1 ? 2.6 : Math.max(0, 1 - after / 10) * 2.6;
        s = Math.min(1, s);
      }
      const t = Easing.inOut(Easing.quad)(Math.max(0, s));
      const a = (1 - t) * (1 - t);
      const b = 2 * (1 - t) * t;
      const e = t * t;
      const sink = s >= 1 ? (frame - p.arrive) * 0.35 : 0;
      position.setXYZ(
        i,
        a * p.from.x + b * p.via.x + e * p.to.x,
        a * p.from.y + b * p.via.y + e * p.to.y - sink,
        a * p.from.z + b * p.via.z + e * p.to.z,
      );
      c.copy(p.color).lerp(teal, t).multiplyScalar(bright);
      color.setXYZ(i, c.r, c.g, c.b);
    });
    position.needsUpdate = true;
    color.needsUpdate = true;
  }, [frame, geometry]);
  return (
    <points geometry={geometry} frustumCulled={false}>
      <pointsMaterial size={0.5} map={DOT} vertexColors transparent depthWrite={false} blending={AdditiveBlending} toneMapped={false} />
    </points>
  );
};

const BIN_BODY = new CylinderGeometry(BIN.top, BIN.bottom, BIN.height, 48, 1, true).translate(0, BIN.height / 2, 0);
const BIN_RIBS = new EdgesGeometry(new CylinderGeometry(BIN.top, BIN.bottom, BIN.height, 14, 1, true).translate(0, BIN.height / 2, 0));

const Bin = () => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const up = spring({ frame: frame - T.safe, fps, config: { damping: 13 } }) * interpolate(frame, [T.end, T.end + 16], [1, 0], clamp);
  if (up <= 0.002) {
    return null;
  }
  // The rim flares while sparks land.
  const landing = PARTICLES.filter((p) => p.arrive <= frame && p.arrive > frame - 5).length;
  const flare = Math.min(2.5, landing / 25);
  return (
    <group position={[BIN.x, 0, BIN.z]} scale={[1, up, 1]}>
      <mesh geometry={BIN_BODY}>
        <meshStandardMaterial color={TEAL} emissive={TEAL} emissiveIntensity={0.3 + flare * 0.3} transparent opacity={0.28} side={DoubleSide} depthWrite={false} />
      </mesh>
      <lineSegments geometry={BIN_RIBS}>
        <lineBasicMaterial color={hot(TEAL, 1.4 + flare)} toneMapped={false} />
      </lineSegments>
      <mesh position={[0, BIN.height, 0]} rotation={[Math.PI / 2, 0, 0]}>
        <torusGeometry args={[BIN.top, 0.14, 12, 72]} />
        <meshBasicMaterial color={hot(TEAL, 2.4 + flare * 1.5)} toneMapped={false} />
      </mesh>
      <pointLight position={[0, BIN.height + 2, 0]} color={TEAL} intensity={(40 + flare * 40) * up} distance={30} />
    </group>
  );
};

/** A rounded rectangle on the ground, `depth` tall. */
const slab = (r: Rect, radius: number, depth: number) => {
  const { x, y, w, h } = r;
  const s = new Shape();
  s.moveTo(x + radius, y);
  s.lineTo(x + w - radius, y);
  s.quadraticCurveTo(x + w, y, x + w, y + radius);
  s.lineTo(x + w, y + h - radius);
  s.quadraticCurveTo(x + w, y + h, x + w - radius, y + h);
  s.lineTo(x + radius, y + h);
  s.quadraticCurveTo(x, y + h, x, y + h - radius);
  s.lineTo(x, y + radius);
  s.quadraticCurveTo(x, y, x + radius, y);
  // The shape is drawn in x and z; turning it puts the extrusion upward.
  return new ExtrudeGeometry(s, { depth, bevelEnabled: false, curveSegments: 12 }).rotateX(Math.PI / 2).translate(0, depth, 0);
};
const PANEL = slab(PANEL_RECT, PANEL_RADIUS, PANEL_DEPTH);
const PANEL_EDGES = new EdgesGeometry(PANEL, 30);
const TILE_SLABS = TILES.map((t) => slab(t.rect, TILE_RADIUS, TILE_DEPTH).translate(0, PANEL_DEPTH, 0));

const Logo = () => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const rise = spring({ frame: frame - (T.end + 34), fps, config: { damping: 200 } });
  const solid = interpolate(frame, [SOLID - 2, SOLID + 6], [0, 1], clamp);
  const pulse = 1 + 0.15 * Math.sin((frame - SOLID) / 6);
  if (rise <= 0.002) {
    return null;
  }
  return (
    <>
      <group scale={[1, rise, 1]}>
        <mesh geometry={PANEL} receiveShadow>
          <meshStandardMaterial color="#1D242B" roughness={0.6} metalness={0.2} />
        </mesh>
        <lineSegments geometry={PANEL_EDGES}>
          <lineBasicMaterial color="#3A4651" />
        </lineSegments>
      </group>
      {solid > 0 &&
        TILES.map((t, i) => (
          <mesh key={t.color} geometry={TILE_SLABS[i]} castShadow>
            <meshStandardMaterial
              color={t.color}
              emissive={t.color}
              emissiveIntensity={i === 2 ? 2 * pulse : 0.28}
              roughness={0.4}
              metalness={0.1}
              transparent
              opacity={solid}
            />
          </mesh>
        ))}
    </>
  );
};

export const City = () => {
  const { width, height } = useVideoConfig();
  return (
    <ThreeCanvas width={width} height={height} camera={{ fov: FOV, near: 0.5, far: 900 }} shadows="percentage" flat>
      <color attach="background" args={[BG]} />
      <fog attach="fog" args={[BG, 48, 125]} />
      <ambientLight intensity={0.55} />
      <hemisphereLight args={["#9fb4c4", "#101418", 0.6]} />
      <directionalLight
        position={[-28, 48, 26]}
        intensity={2.4}
        castShadow
        shadow-mapSize={[2048, 2048]}
        shadow-camera-left={-45}
        shadow-camera-right={45}
        shadow-camera-top={45}
        shadow-camera-bottom={-45}
        shadow-camera-far={160}
        shadow-bias={-0.0005}
      />
      <Ground />
      {BLOCKS.map((b) => (
        <CityBlock key={b.name} b={b} />
      ))}
      <Sparks />
      <Bin />
      <Logo />
      <Effects />
    </ThreeCanvas>
  );
};

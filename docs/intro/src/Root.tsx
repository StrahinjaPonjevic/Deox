import { Composition } from "remotion";
import { Intro, INTRO_FRAMES } from "./Intro";

export const Root = () => (
  <Composition id="Intro" component={Intro} durationInFrames={INTRO_FRAMES} fps={30} width={1280} height={800} />
);

import { Composition, Still } from "remotion";
import { Intro, INTRO_FRAMES } from "./Intro";
import { Social, SOCIAL_HEIGHT, SOCIAL_WIDTH } from "./Social";

export const Root = () => (
  <>
    <Composition id="Intro" component={Intro} durationInFrames={INTRO_FRAMES} fps={30} width={1280} height={800} />
    <Still id="Social" component={Social} width={SOCIAL_WIDTH} height={SOCIAL_HEIGHT} />
  </>
);

import { Config } from "@remotion/cli/config";

// The city is drawn with WebGL, which @remotion/three renders through ANGLE.
Config.setChromiumOpenGlRenderer("angle");

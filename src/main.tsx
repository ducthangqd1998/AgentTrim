import { render } from "preact";
import { App } from "./app";
import { applyAppearance, savedAppearance } from "./hooks/useAppearance";
import { desktop, platform } from "./inventory";
import "./ui-kit.css";
import "./style.css";

const root = document.documentElement;
root.dataset.platform = platform;
// tauri.conf.json gives the macOS window an overlay title bar; the browser preview has none.
if (desktop && platform === "macos") root.dataset.chrome = "overlay";

// Apply the last saved appearance before the first frame, so a chosen theme does not flash.
const appearance = savedAppearance();
if (appearance) applyAppearance(appearance);

render(<App />, document.querySelector("#app")!);

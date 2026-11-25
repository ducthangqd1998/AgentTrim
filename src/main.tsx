import { render } from "preact";
import { App } from "./app";
import "./ui-kit.css";
import "./style.css";

render(<App />, document.querySelector("#app")!);

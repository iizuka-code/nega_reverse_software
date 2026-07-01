import "./styles/tokens.css";
import "./styles/app.css";
import "./styles/liquid-glass.css";
import "./lib/liquidLoader";
import App from "./App.svelte";
import { mount } from "svelte";

const app = mount(App, {
  target: document.getElementById("app") as HTMLElement,
});

export default app;

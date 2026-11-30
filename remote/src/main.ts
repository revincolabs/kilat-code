import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";
import { initLang } from "./lib/i18n/index.svelte";
import { boot } from "./lib/store.svelte";

initLang();
boot();

export default mount(App, { target: document.getElementById("app")! });

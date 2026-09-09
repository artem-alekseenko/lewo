import { createApp } from "vue";
import App from "./App.vue";

const mountRoot = document.getElementById("app");
if (mountRoot === null) {
  throw new Error("Missing Vue mount root #app");
}

createApp(App).mount(mountRoot);

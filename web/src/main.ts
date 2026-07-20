// Minimal Vite entry. Import the shared contract boundary so production builds
// include and typecheck browser-compatible schema loading (no Node APIs).
import { contractSchemaIds } from "./shared/contracts";

const root = document.querySelector("#app");
if (root) {
  root.textContent = `lewo (${contractSchemaIds.screenDocument})`;
}

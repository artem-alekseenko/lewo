/**
 * Service-worker registration module (T230).
 *
 * ADR-0005: the page registers only the first-party hashed-shell worker.
 * Tokens, APIs, Vue, IndexedDB, and Background Sync stay out of this
 * module. Cache-API coverage after entry wiring remains T233.
 *
 * F001: the worker must be served at `/sw.js` (root max scope). A hashed
 * `/assets/*` script cannot control the application page or its shell
 * fetches.
 */
import { existsSync, readFileSync } from "node:fs";
import { mkdtemp, readFile, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it, vi } from "vitest";
import { build } from "vite";
import {
  compileHashedStaticShellServiceWorker,
  hashedStaticShellServiceWorkerPlugin,
} from "../../hashed-static-shell-service-worker";
import {
  HASHED_STATIC_SHELL_SERVICE_WORKER_FILE_NAME,
  HASHED_STATIC_SHELL_SERVICE_WORKER_REGISTRATION_OPTIONS,
  HASHED_STATIC_SHELL_SERVICE_WORKER_SCOPE,
  HASHED_STATIC_SHELL_SERVICE_WORKER_SCRIPT_PATH,
  hashedStaticShellServiceWorkerScriptUrl,
  registerServiceWorker,
  type ServiceWorkerRegistrationHost,
} from "@/app/register_service_worker";
import { isHashedStaticShellRequest } from "@/service-worker/sw";

const PAGE_ORIGIN = "https://app.example.test";
const HASHED_SHELL_JS = `${PAGE_ORIGIN}/assets/index-BHnh2yQe.js`;
const webRoot = join(dirname(fileURLToPath(import.meta.url)), "../..");

function registrationSource(): string {
  return readFileSync(join(webRoot, "src/app/register_service_worker.ts"), "utf8");
}

function viteConfigSource(): string {
  return readFileSync(join(webRoot, "vite.config.ts"), "utf8");
}

/**
 * Browser default max scope: the directory containing the worker script.
 * https://w3c.github.io/ServiceWorker/#service-worker-script-url
 */
function defaultServiceWorkerMaxScope(scriptURL: URL): URL {
  const pathname = scriptURL.pathname;
  const slash = pathname.lastIndexOf("/");
  const directory = slash < 0 ? "/" : pathname.slice(0, slash + 1);
  return new URL(directory, scriptURL);
}

function isUnderServiceWorkerScope(target: URL, scope: URL): boolean {
  if (target.origin !== scope.origin) {
    return false;
  }
  const scopePath = scope.pathname.endsWith("/")
    ? scope.pathname
    : `${scope.pathname}/`;
  if (scopePath === "/") {
    return true;
  }
  return target.pathname.startsWith(scopePath);
}

describe("registerServiceWorker (T230)", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("registers the T229 hashed-shell worker as a module with root scope", async () => {
    const registration = { scope: `${PAGE_ORIGIN}/` } as ServiceWorkerRegistration;
    const register = vi.fn<ServiceWorkerRegistrationHost["register"]>(
      async () => registration,
    );

    await expect(registerServiceWorker({ register })).resolves.toBe(
      registration,
    );

    expect(register).toHaveBeenCalledTimes(1);
    expect(register).toHaveBeenCalledWith(
      HASHED_STATIC_SHELL_SERVICE_WORKER_SCRIPT_PATH,
      HASHED_STATIC_SHELL_SERVICE_WORKER_REGISTRATION_OPTIONS,
    );
    const scriptURL = register.mock.calls[0]?.[0];
    const options = register.mock.calls[0]?.[1];
    expect(scriptURL).toBe("/sw.js");
    expect(options).toEqual({ type: "module", scope: "/" });
    expect(options?.scope).toBe(HASHED_STATIC_SHELL_SERVICE_WORKER_SCOPE);
    expect(JSON.stringify(options)).not.toMatch(/Authorization|Bearer|token|jwt/i);
  });

  it("resolves the worker URL at the origin root, not under /assets/", () => {
    const scriptURL = hashedStaticShellServiceWorkerScriptUrl(PAGE_ORIGIN);
    expect(scriptURL.href).toBe(`${PAGE_ORIGIN}/sw.js`);
    expect(scriptURL.pathname).toBe(HASHED_STATIC_SHELL_SERVICE_WORKER_SCRIPT_PATH);
    expect(scriptURL.pathname.startsWith("/assets/")).toBe(false);
    expect(HASHED_STATIC_SHELL_SERVICE_WORKER_FILE_NAME).toBe("sw.js");
  });

  it("no-ops when the Service Worker API is unavailable", async () => {
    await expect(registerServiceWorker()).resolves.toBeUndefined();
  });

  it("registers through navigator.serviceWorker when no host is injected", async () => {
    const registration = {
      scope: `${PAGE_ORIGIN}/`,
    } as ServiceWorkerRegistration;
    const register = vi.fn<ServiceWorkerRegistrationHost["register"]>(
      async () => registration,
    );
    Object.defineProperty(navigator, "serviceWorker", {
      configurable: true,
      value: { register },
    });

    try {
      await expect(registerServiceWorker()).resolves.toBe(registration);
      expect(register).toHaveBeenCalledTimes(1);
      expect(register.mock.calls[0]?.[1]).toEqual({
        type: "module",
        scope: "/",
      });
    } finally {
      delete (navigator as { serviceWorker?: unknown }).serviceWorker;
    }
  });

  it("does not import the worker into the page, Vue, storage, APIs, or Background Sync", () => {
    const source = registrationSource();

    expect(source).toContain('HASHED_STATIC_SHELL_SERVICE_WORKER_SCRIPT_PATH');
    expect(source).toContain('type: "module"');
    expect(source).toContain("scope: HASHED_STATIC_SHELL_SERVICE_WORKER_SCOPE");
    expect(source).not.toMatch(
      /new URL\(\s*["'][^"']*sw\.ts["']\s*,\s*import\.meta\.url/,
    );
    expect(source).not.toMatch(
      /from\s+["'][^"']*service-worker\/sw(?:\.ts)?["']/,
    );
    expect(source).not.toMatch(/from\s+["']vue["']/);
    expect(source).not.toMatch(/\.vue["']/);
    expect(source).not.toMatch(/from\s+["'][^"']*api_client/);
    expect(source).not.toMatch(/\bindexedDB\b/);
    expect(source).not.toMatch(/\b(localStorage|sessionStorage)\b/);
    expect(source).not.toMatch(
      /addEventListener\(\s*["'](?:sync|periodicsync|push)["']/,
    );
    expect(source).not.toMatch(/sync\.register|periodicSync|BackgroundSync/i);
    expect(source).not.toMatch(
      /from\s+["'](?:vite-plugin-pwa|workbox(?:-[a-z]+)?)["']/,
    );
    expect(source).not.toMatch(/\bAuthorization\b/);
    expect(source).not.toMatch(/\bpostMessage\b/);
  });
});

describe("hashed-shell worker root scope (T230 F001)", () => {
  it("lets /sw.js claim `/` so the root page and hashed shell fetches are controlled", () => {
    const scriptURL = hashedStaticShellServiceWorkerScriptUrl(PAGE_ORIGIN);
    const maxScope = defaultServiceWorkerMaxScope(scriptURL);
    const requestedScope = new URL(
      HASHED_STATIC_SHELL_SERVICE_WORKER_SCOPE,
      PAGE_ORIGIN,
    );
    const page = new URL("/", PAGE_ORIGIN);
    const shell = new URL(HASHED_SHELL_JS);

    expect(maxScope.href).toBe(`${PAGE_ORIGIN}/`);
    expect(isUnderServiceWorkerScope(requestedScope, maxScope)).toBe(true);
    expect(isUnderServiceWorkerScope(page, requestedScope)).toBe(true);
    expect(isUnderServiceWorkerScope(shell, requestedScope)).toBe(true);
    expect(isHashedStaticShellRequest(new Request(shell), PAGE_ORIGIN)).toBe(
      true,
    );
  });

  it("rejects a hashed /assets/* worker script as unable to control the root page", () => {
    const hashedScript = new URL(
      `${PAGE_ORIGIN}/assets/sw-BHnh2yQe.js`,
    );
    const maxScope = defaultServiceWorkerMaxScope(hashedScript);
    const page = new URL("/", PAGE_ORIGIN);
    const requestedRoot = new URL("/", PAGE_ORIGIN);

    expect(maxScope.pathname).toBe("/assets/");
    expect(isUnderServiceWorkerScope(page, maxScope)).toBe(false);
    expect(isUnderServiceWorkerScope(requestedRoot, maxScope)).toBe(false);
  });

  it("compiles the T229 worker as first-party JS without Vue or Workbox", async () => {
    const code = await compileHashedStaticShellServiceWorker();
    expect(code).toContain("attachHashedStaticShellServiceWorker");
    expect(code).toContain("HASHED_STATIC_SHELL");
    expect(code).not.toMatch(/from\s+["']vue["']/);
    expect(code).not.toMatch(/workbox|vite-plugin-pwa/i);
  });

  it("production build emits /sw.js at dist root, not under /assets/", async () => {
    const outDir = await mkdtemp(join(tmpdir(), "lewo-sw-scope-"));
    try {
      await build({
        configFile: false,
        root: webRoot,
        publicDir: false,
        logLevel: "error",
        plugins: [hashedStaticShellServiceWorkerPlugin()],
        build: {
          outDir,
          emptyOutDir: true,
          write: true,
          rollupOptions: {
            input: join(webRoot, "src/app/register_service_worker.ts"),
          },
        },
      });

      const rootWorker = join(outDir, HASHED_STATIC_SHELL_SERVICE_WORKER_FILE_NAME);
      expect(existsSync(rootWorker)).toBe(true);
      const compiled = await readFile(rootWorker, "utf8");
      expect(compiled).toContain("attachHashedStaticShellServiceWorker");

      const assetDir = join(outDir, "assets");
      if (existsSync(assetDir)) {
        const assetNames = await readdir(assetDir);
        expect(assetNames.some((name) => name === "sw.js" || /^sw-.*\.js$/.test(name))).toBe(
          false,
        );
      }

      const vite = viteConfigSource();
      expect(vite).toContain("hashedStaticShellServiceWorkerPlugin");
      expect(vite).not.toMatch(/vite-plugin-pwa|workbox|injectManifest|registerType/);
    } finally {
      await rm(outDir, { recursive: true, force: true });
    }
  }, 60_000);
});

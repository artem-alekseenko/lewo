/**
 * Shared Vite/Playwright loopback origin (T194).
 *
 * Playwright `use.baseURL` and Vite `server`/`preview` must share one origin so
 * same-origin API calls (ADR-0006, T189) resolve against the Vite host while
 * `/api` is proxied to the guided backend default listener.
 *
 * T241 adds Chromium/Firefox/WebKit projects; this module does not.
 */

/** Vite loopback host. `127.0.0.1` avoids localhost IPv4/IPv6 mismatch with Playwright. */
export const VITE_PLAYWRIGHT_HOST = "127.0.0.1";

/** Vite loopback port used by both `server` and `preview` so Playwright has one base URL. */
export const VITE_PLAYWRIGHT_PORT = 5173;

export const VITE_PLAYWRIGHT_ORIGIN =
  `http://${VITE_PLAYWRIGHT_HOST}:${VITE_PLAYWRIGHT_PORT}` as const;

/**
 * Guided backend default bind (`api_runtime` `DEFAULT_BIND_ADDR`).
 * Vite proxies `/api` here so the browser origin stays the Playwright base URL.
 */
export const GUIDED_API_PROXY_TARGET = "http://127.0.0.1:8080";

const apiProxy = {
  "/api": {
    target: GUIDED_API_PROXY_TARGET,
    changeOrigin: false,
  },
} as const;

/** Shared Vite HTTP settings for `server` and `preview`. */
export const vitePlaywrightHttpSettings = {
  host: VITE_PLAYWRIGHT_HOST,
  port: VITE_PLAYWRIGHT_PORT,
  strictPort: true,
  proxy: apiProxy,
} as const;

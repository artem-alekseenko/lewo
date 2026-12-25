/**
 * Firefox latest-two-major RC evidence (T243 procedure; T321 executes).
 *
 * Runs only through `playwright.firefox.rc.config.ts` against the RC image
 * origin. MUST NOT import or start `guided_server`. Persistence is asserted
 * via same-origin `GET /api/v1/language-profile`, never via the T222
 * host-local PostgreSQL helper.
 *
 * Journey coverage (guided, compact, safe-fallback, required script) is the
 * shared RC browser-matrix spec so Firefox cells exercise the same RC stack
 * assertions as Chrome/Edge without selecting `tests/e2e/*`.
 */
import "./chrome-edge-rc.spec.ts";

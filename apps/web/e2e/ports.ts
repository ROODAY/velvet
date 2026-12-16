/**
 * Each Playwright worker has its own velvet-server and its own preview of the app (whose `/sync` proxy goes to that
 * server), so workers never share an origin or a server. Worker 0 has 8080 (or `VELVET_SYNC_PORT`) and 4173 (or
 * `VELVET_E2E_APP_PORT`), the next one the port after each. Set both to run the tests of two checkouts at once.
 */
export const workers = Number(process.env.VELVET_E2E_WORKERS ?? "2");
export const syncPortOf = (worker: number): string => String(Number(process.env.VELVET_SYNC_PORT ?? "8080") + worker);
export const appUrlOf = (worker: number): string => `http://127.0.0.1:${Number(process.env.VELVET_E2E_APP_PORT ?? "4173") + worker}`;

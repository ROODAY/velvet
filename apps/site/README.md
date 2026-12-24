# Velvet's website

Next.js (App Router) with MUI, exported as static HTML. Nothing publishes it from here yet: https://velvettasks.app is still the older copy.

```sh
npm ci
npm run dev          # http://localhost:3000
npm run lint && npm run typecheck
npm run build        # static site in out/
```

- **Theme:** `src/theme.ts` copies the app's colours, type and shape from `apps/web/src/theme.ts`. Keep them in step.
- **Light and dark:** a class on `<html>`, set before paint by `InitColorSchemeScript`, so a static page never flashes the wrong theme. The choice is stored in `localStorage` (`mui-mode`).
- **Screenshots:** imported from `docs/images/`, so a new capture updates the site too (see `CONTRIBUTING.md`, "Screenshots").

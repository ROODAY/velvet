import path from "node:path";
import type { NextConfig } from "next";

const nextConfig: NextConfig = {
  // Static HTML in out/, for any static host.
  output: "export",
  images: { unoptimized: true },
  reactStrictMode: true,
  // The repository's root: the screenshots come from docs/images.
  turbopack: { root: path.join(import.meta.dirname, "../..") },
};

export default nextConfig;

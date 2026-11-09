import type { NextConfig } from "next";
import pkg from "./package.json";

const allowedDevOrigins = process.env.NEXT_ALLOWED_DEV_ORIGINS
  ? process.env.NEXT_ALLOWED_DEV_ORIGINS.split(",")
      .map((o) => o.trim())
      .filter(Boolean)
  : undefined;

const nextConfig: NextConfig = {
  cacheComponents: true,
  turbopack: {},
  ...(allowedDevOrigins?.length ? { allowedDevOrigins } : {}),
  experimental: {
    instantNavigationDevToolsToggle: true,
  },
  env: {
    NEXT_PUBLIC_APP_VERSION: pkg.version,
  },
};

export default nextConfig;

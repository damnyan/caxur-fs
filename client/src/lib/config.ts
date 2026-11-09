export const config = {
  appName: process.env.NEXT_PUBLIC_APP_NAME || "Caxur-FS",
  apiUrl: (process.env.NEXT_PUBLIC_API_URL || "http://localhost:3000").replace(/\/+$/, ""),
  appVersion: process.env.NEXT_PUBLIC_APP_VERSION || "0.1.0",
  idleTimeoutMs: Number(process.env.NEXT_PUBLIC_IDLE_TIMEOUT_MS) || 15 * 60 * 1000,
  accessTokenMaxAge: Number(process.env.NEXT_PUBLIC_ACCESS_TOKEN_MAX_AGE) || 60 * 15,
  refreshTokenMaxAge: Number(process.env.NEXT_PUBLIC_REFRESH_TOKEN_MAX_AGE) || 60 * 60 * 24 * 7,
}

const rawEnvUrl = (import.meta.env.VITE_API_URL || 'http://localhost:3000/api/v1').replace(/\/+$/, '');
const apiUrl =
  rawEnvUrl.startsWith('http') && !rawEnvUrl.endsWith('/api/v1')
    ? `${rawEnvUrl}/api/v1`
    : rawEnvUrl;

export const config = {
  appName: import.meta.env.VITE_APP_NAME || 'Caxur-FS Admin',
  appVersion: import.meta.env.VITE_APP_VERSION || '0.0.0',
  apiUrl,
  healthUrl: apiUrl.replace(/\/api\/v1$/, '') + '/health',
  idleTimeoutMs: Number(import.meta.env.VITE_IDLE_TIMEOUT_MS) || 15 * 60 * 1000,
};

import { useQuery } from '@tanstack/react-query';
import { config } from '@/lib/config';

interface HealthResponse {
  status?: string;
  version?: string;
}

async function fetchHealth(): Promise<HealthResponse> {
  const response = await fetch(config.healthUrl);
  if (!response.ok) {
    throw new Error('API health check failed');
  }
  return (await response.json()) as HealthResponse;
}

export function useHealth() {
  return useQuery({
    queryKey: ['system', 'health'] as const,
    queryFn: fetchHealth,
    staleTime: 5 * 60 * 1000,
    retry: 1,
  });
}

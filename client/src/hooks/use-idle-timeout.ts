import { useEffect, useRef, useCallback } from 'react';
import { config } from '@/lib/config';

/**
 * A hook that triggers a callback after a period of user inactivity.
 * @param onIdle The function to call when the user becomes idle.
 * @param idleTimeInMs The time in milliseconds before the user is considered idle.
 */
export function useIdleTimeout(onIdle: () => void, idleTimeInMs: number = config.idleTimeoutMs) {
  const timeoutId = useRef<ReturnType<typeof setTimeout> | null>(null);
  const onIdleRef = useRef(onIdle);

  // Update ref when callback changes so handleActivity always uses the latest logic
  useEffect(() => {
    onIdleRef.current = onIdle;
  }, [onIdle]);

  const handleActivity = useCallback(() => {
    if (timeoutId.current) {
      clearTimeout(timeoutId.current);
    }
    timeoutId.current = setTimeout(() => {
      onIdleRef.current();
    }, idleTimeInMs);
  }, [idleTimeInMs]);

  useEffect(() => {
    const events = ['mousemove', 'mousedown', 'keydown', 'touchstart', 'scroll'];
    
    // Set initial timeout
    handleActivity();

    events.forEach((event) => {
      window.addEventListener(event, handleActivity);
    });

    return () => {
      if (timeoutId.current) {
        clearTimeout(timeoutId.current);
      }
      events.forEach((event) => {
        window.removeEventListener(event, handleActivity);
      });
    };
  }, [handleActivity]);
}


import { useCallback, useEffect, useRef, useState } from 'react';

const DEFAULT_DEBOUNCE_MS = 180;

/**
 * Optimistic local state for range sliders with debounced IPC persistence.
 * Updates UI immediately at 60 fps while avoiding disk `fsync()` storms on drag,
 * flushing pending writes on pointer release, blur, or component unmount.
 */
export function useDebouncedSlider(
  propValue: number,
  onCommit: (nextValue: number) => void,
  delayMs = DEFAULT_DEBOUNCE_MS,
): {
  value: number;
  setValue: (nextValue: number) => void;
  flush: () => void;
  cancel: () => void;
} {
  const [localValue, setLocalValue] = useState(propValue);
  const timerRef = useRef<number | null>(null);
  const pendingValueRef = useRef<number | null>(null);
  const onCommitRef = useRef(onCommit);
  onCommitRef.current = onCommit;

  // Sync external config updates when no local drag commit is pending
  useEffect(() => {
    if (timerRef.current === null && pendingValueRef.current === null) {
      setLocalValue(propValue);
    }
  }, [propValue]);

  const cancel = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    pendingValueRef.current = null;
  }, []);

  const flush = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    const pending = pendingValueRef.current;
    if (pending !== null) {
      pendingValueRef.current = null;
      onCommitRef.current(pending);
    }
  }, []);

  const setValue = useCallback(
    (nextValue: number) => {
      setLocalValue(nextValue);
      pendingValueRef.current = nextValue;
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
      }
      timerRef.current = window.setTimeout(() => {
        timerRef.current = null;
        const val = pendingValueRef.current;
        pendingValueRef.current = null;
        if (val !== null) {
          onCommitRef.current(val);
        }
      }, delayMs);
    },
    [delayMs],
  );

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
      const pending = pendingValueRef.current;
      if (pending !== null) {
        pendingValueRef.current = null;
        onCommitRef.current(pending);
      }
    };
  }, []);

  return { value: localValue, setValue, flush, cancel };
}

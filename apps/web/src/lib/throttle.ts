// SPDX-License-Identifier: Apache-2.0
// Leading + trailing throttle: the first call runs at once, then at most one
// call per `ms`, and the last value is always delivered.

export interface Throttled<A extends unknown[]> {
  (...args: A): void;
  /** Deliver a pending trailing call now. */
  flush(): void;
  /** Drop a pending trailing call. */
  cancel(): void;
}

export function throttle<A extends unknown[]>(fn: (...args: A) => void, ms: number): Throttled<A> {
  let last = Number.NEGATIVE_INFINITY;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let pending: A | null = null;

  const run = () => {
    timer = null;
    if (pending) {
      const args = pending;
      pending = null;
      last = Date.now();
      fn(...args);
    }
  };

  const throttled = ((...args: A) => {
    const wait = ms - (Date.now() - last);
    pending = args;
    if (wait <= 0) {
      if (timer) {
        clearTimeout(timer);
        timer = null;
      }
      run();
    } else if (!timer) {
      timer = setTimeout(run, wait);
    }
  }) as Throttled<A>;

  throttled.flush = () => {
    if (timer) clearTimeout(timer);
    run();
  };
  throttled.cancel = () => {
    if (timer) clearTimeout(timer);
    timer = null;
    pending = null;
  };
  return throttled;
}

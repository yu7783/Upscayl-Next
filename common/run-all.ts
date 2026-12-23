/** Run every clean up step, even when an earlier one throws or rejects. */
export default function runAll(
  steps: ReadonlyArray<() => unknown>,
  onError: (error: unknown) => void,
): void {
  for (const step of steps) {
    try {
      const result = step();
      if (result instanceof Promise) result.catch(onError);
    } catch (error) {
      onError(error);
    }
  }
}

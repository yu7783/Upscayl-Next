/**
 * Mean duration after one more job. `total` already counts that job, because it
 * is incremented when the job starts.
 */
export default function addToAverage(
  average: number,
  total: number,
  duration: number,
): number {
  // The statistics were reset while the job was running.
  if (!(total > 0)) return duration;
  return (average * (total - 1) + duration) / total;
}

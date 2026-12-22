/**
 * True when output of upscayl-bin or the Python worker reports an error:
 * "🚨 Error: ...", "RuntimeError: ..." or "vkAllocateMemory failed -2".
 * File and model names are printed as well and must not count, so a photo
 * called "Error.png" can still be upscaled.
 */
export function isUpscalerError(text: string): boolean {
  return /Error: |[\s\w]\sfailed(?:\s+-?\d+)?[.!]?\s*$/m.test(text);
}

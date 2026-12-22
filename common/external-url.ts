const SAFE_PROTOCOLS = ["https:", "http:", "mailto:"];

/**
 * Only web and mail links may be handed to the operating system. Other schemes
 * (file:, smb:, custom protocol handlers) can start local programs.
 */
export function isSafeExternalUrl(url: string): boolean {
  try {
    return SAFE_PROTOCOLS.includes(new URL(url).protocol);
  } catch {
    return false;
  }
}

export const videoFormats = [
  "mp4",
  "mov",
  "mkv",
  "avi",
  "webm",
  "m4v",
  "mpeg",
  "mpg",
  "wmv",
  "flv",
  "gif",
] as const;

export const isVideoPath = (filePath: string): boolean => {
  const extension = filePath.split(".").pop()?.toLowerCase();
  if (!extension) return false;
  return (videoFormats as readonly string[]).includes(extension);
};

/**
 * Write one buffer and wait until the stream can take more.
 *
 * Always settles: writing to an already destroyed stream (FFmpeg exited)
 * returns false and emits neither "drain" nor "error", so waiting for only
 * those two events used to hang the whole video job.
 */
export const writeBufferToStream = (
  stream: NodeJS.WritableStream & { destroyed?: boolean },
  buffer: Buffer,
): Promise<void> =>
  new Promise((resolve, reject) => {
    if (stream.destroyed || !stream.writable) {
      reject(new Error("The encoder input stream is already closed."));
      return;
    }

    const cleanup = () => {
      stream.removeListener("error", onError);
      stream.removeListener("close", onClose);
      stream.removeListener("drain", onDrain);
    };
    const onError = (error: Error) => {
      cleanup();
      reject(error);
    };
    const onClose = () => {
      cleanup();
      reject(new Error("The encoder input stream was closed."));
    };
    const onDrain = () => {
      cleanup();
      resolve();
    };

    stream.once("error", onError);
    stream.once("close", onClose);
    stream.once("drain", onDrain);
    if (stream.write(buffer)) onDrain();
  });

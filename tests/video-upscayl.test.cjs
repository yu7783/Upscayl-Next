const test = require("node:test");
const assert = require("node:assert/strict");

const {
  resolveHardwareEncoder,
  estimateVideoOutputDimensions,
  formatVideoDuration,
  parseTimeInput,
} = require("../export/common/video-upscayl-helpers.js");

test("resolveHardwareEncoder picks top-priority encoder per codec and returns null for VP9", () => {
  assert.equal(
    resolveHardwareEncoder("h264", ["h264_qsv", "h264_nvenc"]),
    "h264_nvenc",
  );
  assert.equal(
    resolveHardwareEncoder("h265", ["h264_amf", "hevc_amf"]),
    "hevc_amf",
  );
  assert.equal(
    resolveHardwareEncoder("vp9", ["h264_nvenc", "hevc_nvenc"]),
    null,
  );
  assert.equal(resolveHardwareEncoder("h264", []), null);
});

test("estimateVideoOutputDimensions rounds up to even dimensions matching FFmpeg pad filter", () => {
  assert.deepEqual(
    estimateVideoOutputDimensions({
      width: 641,
      height: 361,
      scale: "1",
      useCustomWidth: false,
      customWidth: 0,
    }),
    { width: 642, height: 362 },
  );

  assert.deepEqual(
    estimateVideoOutputDimensions({
      width: 1280,
      height: 720,
      scale: "2",
      useCustomWidth: false,
      customWidth: 0,
    }),
    { width: 2560, height: 1440 },
  );
});

test("formatVideoDuration formats seconds, minutes, and hours", () => {
  assert.equal(formatVideoDuration(0), "0:00");
  assert.equal(formatVideoDuration(65), "1:05");
  assert.equal(formatVideoDuration(3661), "1:01:01");
});

test("parseTimeInput parses seconds, MM:SS, and HH:MM:SS formats", () => {
  assert.equal(parseTimeInput(""), null);
  assert.equal(parseTimeInput("12.5"), 12.5);
  assert.equal(parseTimeInput("1:30"), 90);
  assert.equal(parseTimeInput("01:02:03.5"), 3723.5);
  assert.equal(parseTimeInput("-5"), null);
  assert.equal(parseTimeInput("invalid"), null);
});

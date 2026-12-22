import React, { useMemo, useRef, useState } from "react";

const LensViewer = ({
  sanitizedImagePath,
  sanitizedUpscaledImagePath,
  leftLabel = "Original",
  rightLabel = "Upscayl-Next AI",
}: {
  sanitizedImagePath: string;
  sanitizedUpscaledImagePath: string;
  leftLabel?: string;
  rightLabel?: string;
}) => {
  const originalImageContainerRef = useRef<HTMLDivElement>(null);
  const originalImageRef = useRef<HTMLImageElement>(null);

  const [hoverPosition, setHoverPosition] = useState({
    relativeMouseX: 0, // To show the lens horizontally within the image
    mouseY: 0, // To show the lens vertically in the viewport
    relativeMouseXPercent: 0,
    relativeMouseYPercent: 0,
    originalImageMouseX: 0,
    originalImageMouseY: 0,
  });
  const zoomLevel = 4;

  const handleMouseMove = (e: React.MouseEvent) => {
    if (!originalImageRef.current || !originalImageContainerRef.current) return;

    const containerRect =
      originalImageContainerRef.current.getBoundingClientRect();

    // object-contain centers the picture inside the element, with empty space
    // either beside it (portrait) or above and below it (landscape).
    const mouseX = e.clientX;
    const mouseY = e.clientY;
    const containerLeft = containerRect.left; // The sidebar pushes it to the right
    const containerTop = containerRect.top;
    const { naturalWidth, naturalHeight } = originalImageRef.current;
    if (!naturalWidth || !naturalHeight) return;
    const fit = Math.min(
      containerRect.width / naturalWidth,
      containerRect.height / naturalHeight,
    );
    const viewportImageWidth = naturalWidth * fit;
    const viewportImageHeight = naturalHeight * fit;
    const imageLeft =
      containerLeft + (containerRect.width - viewportImageWidth) / 2;
    const imageTop =
      containerTop + (containerRect.height - viewportImageHeight) / 2;

    // Find relative mouse position within the image
    const relativeMouseX = mouseX - imageLeft;
    const relativeMouseY = mouseY - imageTop;

    // Check if the mouse is within the actual image boundaries
    const isWithinImage =
      relativeMouseX >= 0 &&
      relativeMouseX <= viewportImageWidth &&
      relativeMouseY >= 0 &&
      relativeMouseY <= viewportImageHeight;

    if (!isWithinImage) {
      // Hide the lens if the mouse is outside the image
      setHoverPosition({
        relativeMouseXPercent: -1000,
        relativeMouseYPercent: -1000,
        relativeMouseX: -1000,
        mouseY: -1000,
        originalImageMouseX: -1000,
        originalImageMouseY: -1000,
      });
      return;
    }

    // Find image-relative mouse position as percentage
    const relativeMouseXPercent = (relativeMouseX / viewportImageWidth) * 100;
    const relativeMouseYPercent = (relativeMouseY / viewportImageHeight) * 100;

    // Find the pixel position within the image relative to the original image
    const bgPosX =
      (relativeMouseX / viewportImageWidth) *
      originalImageRef.current.naturalWidth;
    const bgPosY =
      (relativeMouseY / viewportImageHeight) *
      originalImageRef.current.naturalHeight;

    setHoverPosition({
      relativeMouseXPercent,
      relativeMouseYPercent,
      relativeMouseX: mouseX - containerLeft,
      mouseY: mouseY - containerTop,
      originalImageMouseX: bgPosX,
      originalImageMouseY: bgPosY,
    });
  };

  const originalImage = useMemo(
    () => "file:///" + sanitizedImagePath,
    [sanitizedImagePath],
  );
  const upscaledImage = useMemo(
    () => "file:///" + sanitizedUpscaledImagePath,
    [sanitizedUpscaledImagePath],
  );

  return (
    <div className="group relative flex h-full w-full flex-col items-center">
      {/* Main image container */}
      <div
        className="relative h-full w-full cursor-crosshair"
        ref={originalImageContainerRef}
      >
        <img
          src={originalImage}
          alt={leftLabel}
          className="h-full w-full object-contain"
          onMouseMove={handleMouseMove}
          ref={originalImageRef}
        />
        {/* Lens */}
        <div
          className="pointer-events-none absolute hidden cursor-cell border border-primary bg-black/10 group-hover:block"
          style={{
            left: `${hoverPosition.relativeMouseX}px`,
            top: `${hoverPosition.mouseY}px`,
            transform: "translate(-50%, -50%)",
            height: `48px`,
            width: `48px`,
          }}
        />
      </div>

      {/* Enlarged views for left and right images */}
      <div
        className="pointer-events-none absolute z-20 hidden group-hover:flex"
        style={{
          left: `${hoverPosition.relativeMouseX}px`,
          top: `${hoverPosition.mouseY + 25}px`,
          transform: "translate(-50%, 0)",
        }}
      >
        {/* LEFT IMAGE */}
        <div
          className="relative h-48 w-48 border border-gray-300 bg-cover bg-no-repeat"
          style={{
            backgroundImage: `url("${originalImage}")`,
            backgroundPosition: `-${hoverPosition.originalImageMouseX * zoomLevel - 96}px -${hoverPosition.originalImageMouseY * zoomLevel - 96}px`,
            backgroundSize: `${(originalImageRef.current?.naturalWidth ?? 0) * zoomLevel}px ${(originalImageRef.current?.naturalHeight ?? 0) * zoomLevel}px`,
          }}
        >
          <span className="absolute bottom-0 w-full truncate bg-black bg-opacity-70 px-2 py-1 text-center text-xs text-white">
            {leftLabel}
          </span>
        </div>
        {/* RIGHT IMAGE */}
        <div
          className="relative h-48 w-48 border border-gray-300 bg-cover bg-no-repeat"
          style={{
            backgroundImage: `url("${upscaledImage}")`,
            backgroundPosition: `-${hoverPosition.originalImageMouseX * zoomLevel - 96}px -${hoverPosition.originalImageMouseY * zoomLevel - 96}px`,
            backgroundSize: `${(originalImageRef.current?.naturalWidth ?? 0) * zoomLevel}px ${(originalImageRef.current?.naturalHeight ?? 0) * zoomLevel}px`,
          }}
        >
          <span className="absolute bottom-0 w-full truncate bg-black bg-opacity-70 px-2 py-1 text-center text-xs text-white">
            {rightLabel}
          </span>
        </div>
      </div>
    </div>
  );
};

export default LensViewer;

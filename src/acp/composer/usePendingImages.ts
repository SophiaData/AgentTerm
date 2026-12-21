import { useRef, useState } from "react";
import type { AcpPhase } from "../types";
import {
  ALLOWED_IMAGE_MIMES,
  MAX_IMAGE_BYTES,
  MAX_PENDING_IMAGES,
  readImageDataUrl,
  type PendingImage,
} from "./model";

export function usePendingImages({
  running,
  phase,
  busy,
  onActionError,
  sessionEpochRef,
}: {
  running: boolean;
  phase: AcpPhase;
  busy: boolean;
  onActionError: (message: string | null) => void;
  sessionEpochRef: { current: number };
}) {
  const [pendingImages, setPendingImages] = useState<PendingImage[]>([]);
  const pendingImagesRef = useRef<PendingImage[]>([]);
  const imageReadersRef = useRef(new Map<string, FileReader>());

  function updateImages(images: PendingImage[]) {
    pendingImagesRef.current = images;
    setPendingImages(images);
  }

  function abortImageReads() {
    const readers = [...imageReadersRef.current.values()];
    imageReadersRef.current.clear();
    for (const reader of readers) reader.abort();
  }

  function removeImage(id: string) {
    updateImages(pendingImagesRef.current.filter((image) => image.id !== id));
    const reader = imageReadersRef.current.get(id);
    imageReadersRef.current.delete(id);
    reader?.abort();
  }

  function addImageFiles(files: FileList | File[]) {
    if (!running || phase !== "ready" || busy) return;
    const incoming = Array.from(files);
    if (incoming.length === 0) return;
    onActionError(null);
    const epoch = sessionEpochRef.current;
    for (const file of incoming) {
      if (!ALLOWED_IMAGE_MIMES.has(file.type)) {
        onActionError("仅支持 PNG、JPEG、WebP 或 GIF 图片附件");
        continue;
      }
      if (file.size > MAX_IMAGE_BYTES) {
        onActionError("单张图片大小不能超过 6 MB");
        continue;
      }
      if (pendingImagesRef.current.length >= MAX_PENDING_IMAGES) {
        onActionError(`单次最多附带 ${MAX_PENDING_IMAGES} 张图片`);
        break;
      }
      const id = crypto.randomUUID();
      const reader = new FileReader();
      imageReadersRef.current.set(id, reader);
      updateImages([
        ...pendingImagesRef.current,
        {
          id,
          name: file.name || "pasted-image",
          mimeType: file.type,
          data: "",
          previewUrl: "",
          reading: true,
        },
      ]);
      const isCurrent = () =>
        sessionEpochRef.current === epoch &&
        imageReadersRef.current.get(id) === reader;
      void readImageDataUrl(file, reader)
        .then((encoded) => {
          if (!isCurrent()) return;
          updateImages(
            pendingImagesRef.current.map((image) =>
              image.id === id
                ? { ...image, ...encoded, reading: false }
                : image,
            ),
          );
        })
        .catch((error: unknown) => {
          if (!isCurrent()) return;
          updateImages(
            pendingImagesRef.current.filter((image) => image.id !== id),
          );
          onActionError(error instanceof Error ? error.message : String(error));
        })
        .finally(() => {
          if (isCurrent()) imageReadersRef.current.delete(id);
        });
    }
  }

  return {
    pendingImages,
    pendingImagesRef,
    readingImages: pendingImages.filter((image) => image.reading).length,
    updateImages,
    abortImageReads,
    removeImage,
    addImageFiles,
  };
}

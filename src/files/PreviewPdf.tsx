import { useEffect, useRef, useState } from "react";
// Safari 18 (macOS 15) requires PDF.js's legacy build.
import {
  AnnotationMode,
  getDocument,
  PDFWorker,
  type PDFDocumentProxy,
} from "pdfjs-dist/legacy/build/pdf.mjs";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.min.mjs?url";

export default function PreviewPdf({
  base64,
  name,
}: {
  base64: string;
  name: string;
}) {
  const [document, setDocument] = useState<PDFDocumentProxy | null>(null);
  const [page, setPage] = useState(1);
  const [error, setError] = useState(false);
  const [painted, setPainted] = useState(false);
  const canvas = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    let disposed = false;
    let task: ReturnType<typeof getDocument> | undefined;
    let port: Worker | undefined;
    let worker: PDFWorker | undefined;
    const releaseWorker = () => {
      worker?.destroy();
      port?.terminate();
      worker = undefined;
      port = undefined;
    };
    void (async () => {
      const browserWorker = new Worker(workerUrl, { type: "module" });
      port = browserWorker;
      worker = PDFWorker.create({ port: browserWorker });
      const workerFailed = new Promise<never>((_, reject) => {
        browserWorker.addEventListener(
          "error",
          () => reject(new Error("PDF worker failed")),
          { once: true },
        );
      });
      task = getDocument({
        worker,
        data: Uint8Array.from(atob(base64), (character) =>
          character.charCodeAt(0),
        ),
        enableXfa: false,
        disableFontFace: true,
        useSystemFonts: true,
        useWasm: false,
        maxImageSize: 8_000_000,
        canvasMaxAreaInBytes: 32_000_000,
      });
      const loaded = await Promise.race([task.promise, workerFailed]);
      if (!disposed) setDocument(loaded);
    })().catch(() => {
      releaseWorker();
      if (!disposed) setError(true);
    });
    return () => {
      disposed = true;
      if (task && port) void task.destroy().then(releaseWorker, releaseWorker);
      else releaseWorker();
    };
  }, [base64]);

  useEffect(() => {
    const target = canvas.current;
    if (!document || !target) return;
    let disposed = false;
    let cancel: (() => void) | undefined;
    // A hidden desktop WebView can suspend animation frames indefinitely.
    // PDF.js uses its non-animation scheduler for print intent, so a bounded
    // single-page preview can finish even before the window is shown again.
    const documentWasHidden = window.document.visibilityState === "hidden";
    void (async () => {
      const source = await document.getPage(page);
      if (disposed) return;
      const size = source.getViewport({ scale: 1 });
      const viewport = source.getViewport({
        scale: Math.min(2, 1_600 / Math.max(size.width, size.height)),
      });
      target.width = Math.max(1, Math.ceil(viewport.width));
      target.height = Math.max(1, Math.ceil(viewport.height));
      const drawing = source.render({
        canvas: target,
        viewport,
        annotationMode: AnnotationMode.DISABLE,
        intent: documentWasHidden ? "print" : "display",
      });
      cancel = () => drawing.cancel();
      await drawing.promise;
      if (!disposed) setPainted(true);
    })().catch(() => {
      if (!disposed) setError(true);
    });
    return () => {
      disposed = true;
      cancel?.();
    };
  }, [document, page]);

  if (error)
    return <p role="alert">无法预览此 PDF。请确认文件可读且未加密。</p>;
  const goTo = (next: number) => {
    setPainted(false);
    setPage(next);
  };
  return (
    <div className="preview-pdf">
      {document ? (
        <div className="preview-pdf-pages">
          <button
            type="button"
            className="ghost-button"
            disabled={page === 1}
            onClick={() => goTo(page - 1)}
          >
            上一页
          </button>
          <span aria-live="polite">
            第 {page} / {document.numPages} 页
          </span>
          <button
            type="button"
            className="ghost-button"
            disabled={page === document.numPages}
            onClick={() => goTo(page + 1)}
          >
            下一页
          </button>
        </div>
      ) : null}
      {!painted ? <p role="status">正在读取 PDF…</p> : null}
      <canvas
        key={page}
        ref={canvas}
        style={{ display: painted ? "block" : "none" }}
        role="img"
        aria-label={name + "，第 " + page + " 页"}
      />
    </div>
  );
}

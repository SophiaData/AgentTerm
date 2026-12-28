import { lazy, Suspense, useState } from "react";
import AcpRichText from "../acp/AcpRichText";

export type BinaryPreview =
  | {
      media: "image";
      mime: "image/png" | "image/jpeg" | "image/gif" | "image/webp";
      base64: string;
    }
  | { media: "pdf"; base64: string };

const PreviewPdf = lazy(() => import("./PreviewPdf"));

function ImagePreview({
  image,
  name,
}: {
  image: Extract<BinaryPreview, { media: "image" }>;
  name: string;
}) {
  const [failed, setFailed] = useState(false);
  if (failed) return <p role="alert">此图片无法解码。</p>;
  return (
    <img
      className="preview-image"
      src={"data:" + image.mime + ";base64," + image.base64}
      alt={name}
      onError={() => setFailed(true)}
    />
  );
}

export function DocumentPreview({
  name,
  content,
  binary,
}: {
  name: string;
  content: string;
  binary?: BinaryPreview;
}) {
  if (binary?.media === "image") {
    return <ImagePreview key={binary.base64} image={binary} name={name} />;
  }
  if (binary?.media === "pdf") {
    return (
      <Suspense fallback={<p role="status">正在加载 PDF 预览…</p>}>
        <PreviewPdf key={binary.base64} base64={binary.base64} name={name} />
      </Suspense>
    );
  }
  if (/\.md$/i.test(name) && content) {
    return (
      <div className="preview-markdown">
        <AcpRichText text={content} />
      </div>
    );
  }
  return (
    <pre tabIndex={0} aria-label={name}>
      <code>{content || "（空文件）"}</code>
    </pre>
  );
}

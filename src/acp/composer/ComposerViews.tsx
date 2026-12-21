import type { PendingImage, SlashItem } from "./model";

export function SlashPopup({
  items,
  activeIndex,
  onSelect,
}: {
  items: SlashItem[];
  activeIndex: number;
  onSelect: (item: SlashItem) => void;
}) {
  const active = Math.min(activeIndex, items.length - 1);
  return (
    <div className="acp-popup" role="listbox" aria-label="斜杠命令补全">
      {items.map((item, index) => (
        <button
          key={item.name}
          type="button"
          role="option"
          aria-selected={index === active}
          className={`acp-popup-item${index === active ? " is-active" : ""}`}
          onMouseDown={(event) => {
            event.preventDefault();
            onSelect(item);
          }}
        >
          <span className="acp-popup-name">/{item.name}</span>
          <span className="acp-popup-desc">{item.description}</span>
        </button>
      ))}
    </div>
  );
}

export function AtPopup({
  files,
  activeIndex,
  onSelect,
}: {
  files: string[];
  activeIndex: number;
  onSelect: (filePath: string) => void;
}) {
  const active = Math.min(activeIndex, files.length - 1);
  return (
    <div className="acp-popup" role="listbox" aria-label="引用项目文件">
      {files.map((filePath, index) => (
        <button
          key={filePath}
          type="button"
          role="option"
          aria-selected={index === active}
          className={`acp-popup-item${index === active ? " is-active" : ""}`}
          onMouseDown={(event) => {
            event.preventDefault();
            onSelect(filePath);
          }}
        >
          <span className="acp-popup-name">@{filePath}</span>
        </button>
      ))}
    </div>
  );
}

export function AttachmentStrip({
  images,
  onRemove,
}: {
  images: PendingImage[];
  onRemove: (id: string) => void;
}) {
  if (images.length === 0) return null;
  return (
    <div className="acp-attachment-strip" aria-label="待发送图片">
      {images.map((img) => (
        <div key={img.id} className="acp-attachment-chip">
          {img.reading ? (
            <span>读取中…</span>
          ) : (
            <img
              src={img.previewUrl}
              alt={img.name ?? "附件图片"}
              className="acp-attachment-thumb"
            />
          )}
          <span className="acp-attachment-name">{img.name ?? "图片"}</span>
          <button
            type="button"
            className="acp-attachment-remove"
            aria-label={`移除 ${img.name ?? "图片"}`}
            onClick={() => onRemove(img.id)}
          >
            ×
          </button>
        </div>
      ))}
    </div>
  );
}

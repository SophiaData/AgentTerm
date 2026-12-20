import { memo } from "react";
import type { ReviewComment, TaskEvent } from "./types";

type TimelineItem =
  | {
      kind: "comment";
      key: string;
      createdAt: number;
      value: ReviewComment;
    }
  | {
      kind: "event";
      key: string;
      createdAt: number;
      value: TaskEvent;
    };

function TimelineCopy({ item }: { item: TimelineItem }) {
  if (item.kind === "comment") {
    const comment = item.value;
    return (
      <div className="board-timeline-copy">
        <strong>
          {comment.filePath}:{comment.line}
        </strong>
        <span className="board-timeline-role">{comment.authorRole}</span>
        <p>{comment.body}</p>
      </div>
    );
  }
  const event = item.value;
  return (
    <div className="board-timeline-copy">
      <strong>{event.kind}</strong>
      <p>{event.payload}</p>
    </div>
  );
}

function timeLabel(value: number): string {
  if (!value) return "未记录时间";
  return new Date(value).toLocaleTimeString("zh-CN", {
    hour: "2-digit",
    minute: "2-digit",
  });
}

function BoardTimeline({
  comments,
  events,
  activeWorktreeIds,
  onOpenComment,
}: {
  comments: ReviewComment[];
  events: TaskEvent[];
  activeWorktreeIds: ReadonlySet<string>;
  onOpenComment: (comment: ReviewComment) => void;
}) {
  const items: TimelineItem[] = [
    ...comments.map((comment, index) => ({
      kind: "comment" as const,
      key: `comment-${comment.id ?? `${comment.createdAt}-${index}`}`,
      createdAt: comment.createdAt,
      value: comment,
    })),
    ...events.map((event, index) => ({
      kind: "event" as const,
      key: `event-${event.id ?? `${event.createdAt}-${index}`}`,
      createdAt: event.createdAt,
      value: event,
    })),
  ].sort((left, right) => right.createdAt - left.createdAt);

  if (items.length === 0) return null;

  return (
    <ol className="board-timeline" aria-label="事件与批注时间线">
      {items.map((item) => {
        const activeComment =
          item.kind === "comment" &&
          activeWorktreeIds.has(item.value.worktreeId)
            ? item.value
            : null;
        return (
          <li key={item.key} className={`board-timeline-item is-${item.kind}`}>
            <span className="board-timeline-marker" aria-hidden="true" />
            {activeComment ? (
              <div className="board-timeline-copy">
                <button
                  type="button"
                  className="board-timeline-location"
                  aria-label={`打开 ${activeComment.filePath}:${activeComment.line} 的 Diff`}
                  onClick={() => onOpenComment(activeComment)}
                >
                  {activeComment.filePath}:{activeComment.line}
                </button>
                <span className="board-timeline-role">
                  {activeComment.authorRole}
                </span>
                <p>{activeComment.body}</p>
              </div>
            ) : (
              <TimelineCopy item={item} />
            )}
            <time
              dateTime={
                item.createdAt
                  ? new Date(item.createdAt).toISOString()
                  : undefined
              }
            >
              {timeLabel(item.createdAt)}
            </time>
          </li>
        );
      })}
    </ol>
  );
}

export default memo(BoardTimeline);

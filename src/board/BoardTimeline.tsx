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

export default function BoardTimeline({
  comments,
  events,
}: {
  comments: ReviewComment[];
  events: TaskEvent[];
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
        return (
          <li key={item.key} className={`board-timeline-item is-${item.kind}`}>
            <span className="board-timeline-marker" aria-hidden="true" />
            <TimelineCopy item={item} />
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

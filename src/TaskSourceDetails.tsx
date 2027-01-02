import {
  isGitHubSource,
  isTeambitionSource,
  type TaskSourceIdentity,
} from "./workbenchState";

export function TaskSourceDetails({
  source,
  heading = "来源任务",
  badge = "只读资料",
  headingLevel = 3,
}: {
  source: TaskSourceIdentity;
  heading?: string;
  badge?: string;
  headingLevel?: 3 | 4;
}) {
  const Heading = headingLevel === 4 ? "h4" : "h3";
  return (
    <section className="task-section" aria-label="来源任务资料">
      <div className="section-heading">
        <Heading>{heading}</Heading>
        <span className="badge">{badge}</span>
      </div>
      {isTeambitionSource(source) ? (
        <>
          <dl className="task-facts">
            <dt>看板任务</dt>
            <dd className="task-id">{source.boardTaskId}</dd>
            <dt>来源身份</dt>
            <dd className="task-id">
              {`${source.sourceOrganizationId}/${source.sourceProjectId}/${source.sourceTaskId}`}
            </dd>
            <dt>原标题</dt>
            <dd>{source.title}</dd>
          </dl>
          {source.description ? (
            <details className="task-details">
              <summary>查看来源原文</summary>
              <pre className="board-detail-source">
                {source.description}
              </pre>
            </details>
          ) : (
            <p className="tool-detail">来源任务无备注原文。</p>
          )}
          <p className="tool-detail">
            来源资料仅用于核对，不会作为执行指令、外部授权或写回依据。
          </p>
        </>
      ) : isGitHubSource(source) ? (
        <>
          <dl className="task-facts">
            <dt>GitHub Issue</dt>
            <dd className="task-id">
              {`${source.repository}#${source.issueNumber}`}
            </dd>
            <dt>状态</dt>
            <dd>{source.state}</dd>
            <dt>更新时间</dt>
            <dd>{source.updatedAt}</dd>
            <dt>标签</dt>
            <dd>{source.labels.length ? source.labels.join("、") : "无"}</dd>
            <dt>指派给</dt>
            <dd>
              {source.assignees.length ? source.assignees.join("、") : "无"}
            </dd>
            <dt>规范地址</dt>
            <dd className="task-path">{source.htmlUrl}</dd>
            <dt>Issue 标题</dt>
            <dd>{source.title}</dd>
          </dl>
          {source.body ? (
            <details className="task-details">
              <summary>查看 Issue 正文（只读）</summary>
              <pre className="board-detail-source">{source.body}</pre>
            </details>
          ) : (
            <p className="tool-detail">Issue 无正文。</p>
          )}
          <p className="tool-detail">
            Issue 内容是不可信只读来源，不会作为执行指令、外部授权或写回 GitHub 的依据。
          </p>
        </>
      ) : null}
    </section>
  );
}

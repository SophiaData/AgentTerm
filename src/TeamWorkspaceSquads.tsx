import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import { badgeLabel, type ToolStatus } from "./tools/types";

type SquadDraft = {
  id: string;
  name: string;
  memberToolIds: string[];
  leadToolId: string;
};
type Squad = SquadDraft & { revision: number };
type Roster = { revision: number; squads: Squad[] };
type Editor = { draft: SquadDraft; original: Squad | null };
type Props = {
  active: boolean;
  tools: ToolStatus[];
  loadingTools: boolean;
  toolsError: string | null;
};

function message(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

function editSquad(squad: Squad): Editor {
  const { id, name, leadToolId, memberToolIds } = squad;
  return {
    original: squad,
    draft: { id, name, leadToolId, memberToolIds: [...memberToolIds] },
  };
}

function rosterFrom(response: Roster) {
  if (
    !Number.isSafeInteger(response?.revision) ||
    response.revision < 0 ||
    !Array.isArray(response.squads) ||
    response.squads.some(
      (squad) =>
        !squad ||
        typeof squad.id !== "string" ||
        typeof squad.name !== "string" ||
        !Number.isSafeInteger(squad.revision) ||
        squad.revision <= 0 ||
        squad.revision > response.revision ||
        !Array.isArray(squad.memberToolIds) ||
        !squad.memberToolIds.every((id) => typeof id === "string") ||
        !squad.memberToolIds.includes(squad.leadToolId),
    )
  )
    throw new Error("未收到完整的小队记录，请重新读取。");
  return response;
}

export default function TeamWorkspaceSquads({
  active,
  tools,
  loadingTools,
  toolsError,
}: Props) {
  const [roster, setRoster] = useState<Roster | null>(null);
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [editor, setEditor] = useState<Editor | null>(null);
  const [confirm, setConfirm] = useState<Squad | null>(null);
  const [readError, setReadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [reading, setReading] = useState(false);
  const [writing, setWriting] = useState(false);
  const readSequence = useRef(0);
  const pendingWrite = useRef(false);

  const refresh = useCallback(async () => {
    if (pendingWrite.current) return;
    const seq = ++readSequence.current;
    setReading(true);
    try {
      const next = rosterFrom(await invoke<Roster>("list_local_squads"));
      if (seq !== readSequence.current) return;
      setRoster(next);
      setReadError(null);
    } catch (error) {
      if (seq === readSequence.current) setReadError(message(error));
    } finally {
      if (seq === readSequence.current) setReading(false);
    }
  }, []);
  useEffect(() => {
    if (!active) return;
    void refresh();
    return () => {
      readSequence.current++;
    };
  }, [active, refresh]);

  const catalog = new Map(tools.map((tool) => [tool.id, tool]));
  const toolName = (id: string) => catalog.get(id)?.name ?? id;
  const memberLabel = (id: string) => {
    const tool = catalog.get(id);
    if (toolsError || loadingTools) return `${toolName(id)}（状态待确认）`;
    if (tool?.state.kind === "installed") return tool.name;
    return `${toolName(id)}（${tool ? badgeLabel(tool.state) : "未检测到"}）`;
  };
  const needle = query.trim().toLowerCase();
  const rows = (roster?.squads ?? []).filter((squad) =>
    [squad.name, ...squad.memberToolIds.map(toolName)].some((value) =>
      value.toLowerCase().includes(needle),
    ),
  );
  const selected = rows.find((squad) => squad.id === selectedId) ?? rows[0];
  const savedEditor = roster?.squads.find(
    (squad) => squad.id === editor?.draft.id,
  );
  const changed =
    !!editor?.original && editor.original.revision !== savedEditor?.revision;
  const staleConfirm =
    confirm != null &&
    confirm.revision !==
      roster?.squads.find((squad) => squad.id === confirm.id)?.revision;
  const storageReady = !!roster && !reading && !writing && !readError;
  const availableTools =
    !toolsError &&
    !loadingTools &&
    tools.some((tool) => tool.state.kind === "installed");
  const draft = editor?.draft;
  const candidates = [
    ...new Set([
      ...tools.map((tool) => tool.id),
      ...(editor?.original?.memberToolIds ?? []),
    ]),
  ];
  const allowed = (id: string) =>
    !toolsError && !loadingTools && catalog.get(id)?.state.kind === "installed";
  const validDraft =
    draft &&
    !!draft.name.trim() &&
    [...draft.name.trim()].length <= 80 &&
    draft.memberToolIds.includes(draft.leadToolId) &&
    draft.memberToolIds.every(
      (id) => allowed(id) || editor?.original?.memberToolIds.includes(id),
    ) &&
    (allowed(draft.leadToolId) ||
      editor?.original?.leadToolId === draft.leadToolId);

  function startCreate() {
    try {
      const id = `squad-${crypto.randomUUID()}`;
      setEditor({
        original: null,
        draft: { id, name: "", memberToolIds: [], leadToolId: "" },
      });
      setActionError(null);
      setConfirm(null);
    } catch (error) {
      setActionError(message(error));
    }
  }
  function changeDraft(patch: Partial<SquadDraft>) {
    setEditor(
      (current) =>
        current && { ...current, draft: { ...current.draft, ...patch } },
    );
    setActionError(null);
  }
  function toggleMember(id: string) {
    if (!draft) return;
    const removing = draft.memberToolIds.includes(id);
    changeDraft({
      memberToolIds: removing
        ? draft.memberToolIds.filter((member) => member !== id)
        : [...draft.memberToolIds, id],
      leadToolId: removing && draft.leadToolId === id ? "" : draft.leadToolId,
    });
  }

  async function mutate(kind: "save" | "dissolve") {
    if (!storageReady || pendingWrite.current || !active) return;
    if (kind === "save" && (!editor || !validDraft || changed)) return;
    if (kind === "dissolve" && (!confirm || staleConfirm)) return;
    pendingWrite.current = true;
    readSequence.current++;
    setWriting(true);
    setActionError(null);
    try {
      let next: Roster;
      if (kind === "save" && editor) {
        const submitted = { ...editor.draft, name: editor.draft.name.trim() };
        next = rosterFrom(
          await invoke<Roster>("save_local_squad", {
            draft: submitted,
            expectedRevision: editor.original?.revision ?? null,
          }),
        );
        const stored = next.squads.find((squad) => squad.id === submitted.id);
        if (
          !stored ||
          stored.name !== submitted.name ||
          stored.leadToolId !== submitted.leadToolId ||
          stored.memberToolIds.length !== submitted.memberToolIds.length ||
          !submitted.memberToolIds.every((id) =>
            stored.memberToolIds.includes(id),
          )
        )
          throw new Error("保存回执与草稿不一致，请重新读取。");
        setEditor(null);
        setSelectedId(stored.id);
        setQuery("");
      } else if (kind === "dissolve" && confirm) {
        next = rosterFrom(
          await invoke<Roster>("dissolve_local_squad", {
            id: confirm.id,
            expectedRevision: confirm.revision,
            confirmed: true,
          }),
        );
        if (
          next.revision <= roster.revision ||
          next.squads.some((squad) => squad.id === confirm.id)
        )
          throw new Error("尚未收到该小队的解散记录，请重新读取。");
        setConfirm(null);
        setSelectedId(null);
      } else return;
      setRoster(next);
    } catch (error) {
      setActionError(message(error));
    } finally {
      pendingWrite.current = false;
      setWriting(false);
    }
  }

  if (!active) return null;
  return (
    <section aria-label="本机小队管理">
      <header className="team-workspace-header">
        <h2>本机小队</h2>
        <div className="team-squad-actions">
          <button
            type="button"
            onClick={() => void refresh()}
            disabled={writing || reading}
          >
            重新读取
          </button>
          <button
            type="button"
            className="team-squad-primary"
            disabled={!storageReady || !availableTools || !!editor || !!confirm}
            onClick={startCreate}
          >
            新建小队
          </button>
        </div>
      </header>
      <div className="team-workspace-toolbar">
        <label className="team-workspace-search">
          <span className="team-workspace-sr">搜索小队或成员</span>
          <input
            type="search"
            value={query}
            disabled={!!editor || !!confirm}
            placeholder="搜索小队或成员"
            onChange={(event) => setQuery(event.target.value)}
          />
        </label>
      </div>
      {readError && (
        <p className="team-workspace-error" role="alert">
          {readError}
        </p>
      )}
      {actionError && (
        <p className="team-workspace-error" role="alert">
          {actionError}
        </p>
      )}
      {reading && (
        <p className="team-workspace-state" role="status">
          正在读取小队…
        </p>
      )}
      {toolsError && (
        <p className="team-squad-note" role="status">
          工具目录读取失败：{toolsError}
        </p>
      )}
      {!toolsError && !loadingTools && !availableTools && (
        <p className="team-squad-note">安装可用工具后即可创建小队。</p>
      )}
      <div className="team-workspace-content">
        <div className="team-workspace-list-col">
          {rows.length ? (
            <ul className="team-workspace-list" aria-label="本机小队列表">
              {rows.map((squad) => (
                <li key={squad.id}>
                  <button
                    type="button"
                    className="team-list-item"
                    aria-pressed={selected?.id === squad.id && !editor}
                    disabled={!!editor || !!confirm || writing}
                    onClick={() => {
                      setSelectedId(squad.id);
                      setActionError(null);
                    }}
                  >
                    <span className="team-list-primary">
                      <span className="team-agent-name">{squad.name}</span>
                      <small>负责人 · {toolName(squad.leadToolId)}</small>
                    </span>
                    <span className="team-workspace-secondary">
                      {squad.memberToolIds.length} 名成员
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          ) : (
            roster &&
            !readError &&
            !editor &&
            !reading && (
              <p className="team-workspace-empty">
                {needle ? "没有匹配的小队" : "暂无小队"}
              </p>
            )
          )}
        </div>

        {editor && draft ? (
          <form
            className="team-workspace-detail team-squad-form"
            aria-label={editor.original ? "编辑小队" : "创建小队"}
            onSubmit={(event) => {
              event.preventDefault();
              void mutate("save");
            }}
          >
            <h3>{editor.original ? "编辑小队" : "创建小队"}</h3>
            <fieldset disabled={writing}>
              <label>
                小队名称
                <input
                  required
                  value={draft.name}
                  onChange={(event) =>
                    changeDraft({ name: event.target.value })
                  }
                />
              </label>
              <fieldset className="team-member-options">
                <legend>工具成员</legend>
                {candidates.map((id) => {
                  const checked = draft.memberToolIds.includes(id);
                  return (
                    <label key={id}>
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={
                          !checked &&
                          !allowed(id) &&
                          !editor.original?.memberToolIds.includes(id)
                        }
                        onChange={() => toggleMember(id)}
                      />
                      {memberLabel(id)}
                    </label>
                  );
                })}
              </fieldset>
              <label>
                负责人
                <select
                  required
                  value={draft.leadToolId}
                  onChange={(event) =>
                    changeDraft({ leadToolId: event.target.value })
                  }
                >
                  <option value="">请选择负责人</option>
                  {draft.memberToolIds.map((id) => (
                    <option
                      key={id}
                      value={id}
                      disabled={
                        !allowed(id) && id !== editor.original?.leadToolId
                      }
                    >
                      {toolName(id)}
                    </option>
                  ))}
                </select>
              </label>
            </fieldset>
            {changed && (
              <p role="status">
                {savedEditor ? "小队已在其他窗口更新。" : "小队已被解散。"}
              </p>
            )}
            {savedEditor && (changed || !editor.original) && (
              <button
                type="button"
                onClick={() => {
                  setEditor(editSquad(savedEditor));
                  setActionError(null);
                }}
              >
                载入已保存版本
              </button>
            )}
            <div className="team-squad-actions">
              <button
                type="button"
                disabled={writing}
                onClick={() => {
                  setEditor(null);
                  setActionError(null);
                }}
              >
                取消
              </button>
              <button
                type="submit"
                className="team-squad-primary"
                disabled={!storageReady || !validDraft || changed}
              >
                {writing ? "正在保存…" : "保存小队"}
              </button>
            </div>
          </form>
        ) : confirm ? (
          <div
            className="team-workspace-detail team-detail-body"
            role="alertdialog"
            aria-label="确认解散小队"
          >
            <h3>解散「{confirm.name}」？</h3>
            <p>解散后将移除这个本机小队的成员绑定。</p>
            {staleConfirm && <p role="status">小队已变更，请取消后核对。</p>}
            <div className="team-squad-actions">
              <button
                type="button"
                disabled={writing}
                onClick={() => {
                  setConfirm(null);
                  setActionError(null);
                }}
              >
                取消
              </button>
              <button
                type="button"
                className="team-squad-danger"
                disabled={!storageReady || staleConfirm}
                onClick={() => void mutate("dissolve")}
              >
                {writing ? "正在解散…" : "确认解散"}
              </button>
            </div>
          </div>
        ) : (
          selected && (
            <aside
              className="team-workspace-detail team-detail-body"
              aria-label="小队详情"
            >
              <h3>{selected.name}</h3>
              <dl className="team-detail-list">
                <div>
                  <dt>负责人</dt>
                  <dd>{memberLabel(selected.leadToolId)}</dd>
                </div>
                <div>
                  <dt>工具成员</dt>
                  <dd>
                    <ul className="team-member-list">
                      {selected.memberToolIds.map((id) => (
                        <li key={id}>{memberLabel(id)}</li>
                      ))}
                    </ul>
                  </dd>
                </div>
              </dl>
              <div className="team-squad-actions">
                <button
                  type="button"
                  disabled={!storageReady}
                  onClick={() => {
                    setEditor(editSquad(selected));
                    setActionError(null);
                  }}
                >
                  编辑小队
                </button>
                <button
                  type="button"
                  className="team-squad-danger"
                  disabled={!storageReady}
                  onClick={() => {
                    setConfirm(selected);
                    setActionError(null);
                  }}
                >
                  解散小队
                </button>
              </div>
              <details className="team-squad-platform">
                <summary>平台协作</summary>
                <p>请在 Multica 发起成员邀请或任务委派。</p>
              </details>
            </aside>
          )
        )}
      </div>
    </section>
  );
}

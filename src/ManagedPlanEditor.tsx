import { useId, type ChangeEvent, type FormEvent, type ReactNode } from "react";
import {
  newCheck,
  newItem,
  newRow,
  type DraftRow,
  type PlanDraft,
} from "./managedPlan";

function Field({
  label,
  value,
  onChange,
  required = false,
  multiline = false,
  hint,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  required?: boolean;
  multiline?: boolean;
  hint?: string;
}) {
  const description = useId();
  const props = {
    value,
    required,
    "aria-describedby": hint ? description : undefined,
    onChange: (event: ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) =>
      onChange(event.currentTarget.value),
  };
  return (
    <div>
      <label>
        <span>{label}</span>
        {multiline ? <textarea {...props} rows={2} /> : <input {...props} />}
      </label>
      {hint && <small id={description}>{hint}</small>}
    </div>
  );
}

function Lines({
  label,
  values,
  onChange,
  required,
}: {
  label: string;
  values: string[];
  onChange: (values: string[]) => void;
  required?: boolean;
}) {
  return (
    <Field
      label={label}
      value={values.join("\n")}
      onChange={(value) => onChange(value.split("\n"))}
      required={required}
      multiline
      hint="每行一项"
    />
  );
}

function Section<T>({
  heading,
  itemLabel,
  rows,
  onChange,
  create,
  limit,
  render,
}: {
  heading: string;
  itemLabel: string;
  rows: DraftRow<T>[];
  onChange: (rows: DraftRow<T>[]) => void;
  create: () => T;
  limit: number;
  render: (row: DraftRow<T>, update: (patch: Partial<T>) => void) => ReactNode;
}) {
  return (
    <fieldset className="managed-plan-group">
      <legend>{heading}</legend>
      {rows.map((row, index) => (
        <fieldset className="managed-plan-row" key={row.rowKey}>
          <legend>{`${itemLabel} ${index + 1}`}</legend>
          {render(row, (patch) =>
            onChange(
              rows.map((current) =>
                current === row ? { ...current, ...patch } : current,
              ),
            ),
          )}
          {rows.length > 1 && (
            <button
              type="button"
              className="ghost-button"
              onClick={() =>
                onChange(rows.filter((current) => current !== row))
              }
            >
              移除{itemLabel} {index + 1}
            </button>
          )}
        </fieldset>
      ))}
      <button
        type="button"
        className="ghost-button"
        disabled={rows.length >= limit}
        onClick={() => onChange([...rows, newRow(create())])}
      >
        新增{itemLabel}
      </button>
    </fieldset>
  );
}

export default function ManagedPlanEditor({
  draft,
  onChange,
  editing,
  rereadFiles,
  onRereadFiles,
  error,
  disabled,
  busy,
  onSubmit,
  onCancel,
}: {
  draft: PlanDraft;
  onChange: (draft: PlanDraft) => void;
  editing: boolean;
  rereadFiles: boolean;
  onRereadFiles: (reread: boolean) => void;
  error: string;
  disabled: boolean;
  busy: boolean;
  onSubmit: (event: FormEvent) => void;
  onCancel: () => void;
}) {
  return (
    <form
      className="task-form managed-plan-editor"
      aria-label={editing ? "编辑任务方案" : "新建任务方案"}
      onSubmit={onSubmit}
    >
      <fieldset className="managed-plan-fields" disabled={busy}>
        <Field
          label="任务标题"
          value={draft.title}
          required
          onChange={(title) => onChange({ ...draft, title })}
        />
        <Field
          label="任务目标"
          value={draft.goal}
          required
          multiline
          onChange={(goal) => onChange({ ...draft, goal })}
        />
        <Field
          label="任务范围"
          value={draft.scope}
          required
          multiline
          onChange={(scope) => onChange({ ...draft, scope })}
        />
        <Section
          heading="验收条件"
          itemLabel="条件"
          rows={draft.criteria}
          onChange={(criteria) => onChange({ ...draft, criteria })}
          create={() => ({ id: "", description: "" })}
          limit={24}
          render={(item, update) => (
            <>
              <Field
                label="条件编号"
                value={item.id}
                required
                onChange={(id) => update({ id })}
              />
              <Field
                label="通过条件"
                value={item.description}
                required
                multiline
                onChange={(description) => update({ description })}
              />
            </>
          )}
        />
        <Section
          heading="任务分工"
          itemLabel="工作项"
          rows={draft.items}
          onChange={(items) => onChange({ ...draft, items })}
          create={newItem}
          limit={8}
          render={(item, update) => (
            <>
              <Field
                label="工作项编号"
                value={item.id}
                required
                onChange={(id) => update({ id })}
              />
              <Field
                label="执行角色"
                value={item.role}
                required
                onChange={(role) => update({ role })}
              />
              <Field
                label="工作项目标"
                value={item.goal}
                required
                multiline
                onChange={(goal) => update({ goal })}
              />
              <Lines
                label="依赖的工作项编号"
                values={item.dependsOn}
                onChange={(dependsOn) => update({ dependsOn })}
              />
              <Lines
                label="允许写入的相对路径"
                values={item.writePaths}
                onChange={(writePaths) => update({ writePaths })}
              />
              <Lines
                label="产物相对路径"
                values={item.outputs}
                required
                onChange={(outputs) => update({ outputs })}
              />
              <Lines
                label="关联的条件编号"
                values={item.criterionIds}
                required
                onChange={(criterionIds) => update({ criterionIds })}
              />
            </>
          )}
        />
        <Section
          heading="验收脚本"
          itemLabel="脚本检查"
          rows={draft.checks}
          onChange={(checks) => onChange({ ...draft, checks })}
          create={newCheck}
          limit={24}
          render={(item, update) => (
            <>
              <Field
                label="脚本检查编号"
                value={item.id}
                required
                onChange={(id) => update({ id })}
              />
              <Field
                label="脚本相对路径"
                value={item.script}
                required
                hint="使用相对项目目录的路径，如 checks/verify.py"
                onChange={(script) => update({ script })}
              />
              <Field
                label="脚本断言"
                value={item.assertion}
                required
                multiline
                onChange={(assertion) => update({ assertion })}
              />
              <Lines
                label="该脚本覆盖的条件编号"
                values={item.criterionIds}
                required
                onChange={(criterionIds) => update({ criterionIds })}
              />
              <Lines
                label="依赖文件相对路径"
                values={item.dependencies}
                onChange={(dependencies) => update({ dependencies })}
              />
              <Lines
                label="基准文件相对路径"
                values={item.fixtures}
                onChange={(fixtures) => update({ fixtures })}
              />
              <label>
                <span>脚本超时秒数</span>
                <input
                  type="number"
                  required
                  min={1}
                  max={3600}
                  value={
                    Number.isNaN(item.timeoutSeconds) ? "" : item.timeoutSeconds
                  }
                  onChange={(event) =>
                    update({
                      timeoutSeconds: event.currentTarget.valueAsNumber,
                    })
                  }
                />
              </label>
            </>
          )}
        />
        {editing && (
          <label className="managed-plan-reread">
            <input
              type="checkbox"
              checked={rereadFiles}
              onChange={(event) => onRereadFiles(event.currentTarget.checked)}
            />
            重新读取验收文件摘要
          </label>
        )}
      </fieldset>
      {error && (
        <p className="inline-error" role="alert">
          {error}
        </p>
      )}
      <div className="action-row">
        <button className="primary-button" disabled={disabled || busy}>
          {busy ? "保存中…" : editing ? "保存方案修订" : "保存任务方案"}
        </button>
        <button
          type="button"
          className="ghost-button"
          disabled={busy}
          onClick={onCancel}
        >
          取消编辑
        </button>
      </div>
    </form>
  );
}

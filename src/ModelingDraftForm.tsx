import { useState } from "react";

type FieldMapping = {
  name: string;
  sourceColumn: string;
  dataType: string;
  nullable: boolean;
  description: string;
};

export type ModelingInput = {
  engine: string;
  sourceTable: string;
  targetTable: string;
  grain: string;
  keyColumns: string[];
  schedule: string;
  sourceFilter: string;
  fields: FieldMapping[];
  migration?: MigrationPlan;
};

const migrationFields = [
  ["currentNode", "现有节点（含环境和项目）"],
  ["candidateNode", "候选节点（含环境和项目）"],
  ["windowStart", "回填起始日（含）"],
  ["windowEnd", "回填结束日（不含）"],
  ["batch", "分批策略及上次成功水位"],
  ["reconciliation", "核对指标与允许偏差"],
  ["cutover", "切换窗口、上下游和通过条件"],
  ["rollback", "回滚触发条件与旧版本恢复点"],
  ["owner", "回滚负责人"],
] as const;

type MigrationPlan = Record<(typeof migrationFields)[number][0], string>;

function emptyField(): FieldMapping {
  return {
    name: "",
    sourceColumn: "",
    dataType: "",
    nullable: true,
    description: "",
  };
}

const textInputs = [
  ["sourceTable", "来源表"],
  ["targetTable", "目标表（本地候选）"],
  ["grain", "数据粒度"],
  ["schedule", "调度及水位计划"],
  ["sourceFilter", "源数据过滤条件"],
] as const;

export function ModelingDraftForm({
  busy,
  onSubmit,
}: {
  busy: boolean;
  onSubmit: (input: ModelingInput) => void;
}) {
  const [input, setInput] = useState<ModelingInput>({
    engine: "hologres",
    sourceTable: "",
    targetTable: "",
    grain: "",
    keyColumns: [],
    schedule: "",
    sourceFilter: "",
    fields: [emptyField()],
  });
  const [keyText, setKeyText] = useState("");
  const [migrating, setMigrating] = useState(false);
  const [plan, setPlan] = useState<MigrationPlan>({
    currentNode: "",
    candidateNode: "",
    windowStart: "",
    windowEnd: "",
    batch: "",
    reconciliation: "",
    cutover: "",
    rollback: "",
    owner: "",
  });
  const sameNode =
    plan.currentNode.trim().toLowerCase() ===
    plan.candidateNode.trim().toLowerCase();
  const invalidWindow = plan.windowStart >= plan.windowEnd;

  function updateField(index: number, changes: Partial<FieldMapping>) {
    setInput((previous) => ({
      ...previous,
      fields: previous.fields.map((field, position) =>
        position === index ? { ...field, ...changes } : field,
      ),
    }));
  }

  const ready =
    (!migrating ||
      (!sameNode &&
        !invalidWindow &&
        migrationFields.every(([key]) => plan[key].trim()))) &&
    textInputs.every(([key]) => input[key].trim()) &&
    keyText.trim() &&
    input.fields.every((field) =>
      [field.name, field.sourceColumn, field.dataType, field.description].every(
        (value) => value.trim(),
      ),
    );

  return (
    <details className="task-details">
      <summary>生成建模草稿</summary>
      <div className="artifact-form">
        <label>
          建模引擎
          <select
            value={input.engine}
            disabled={busy}
            onChange={(event) =>
              setInput({ ...input, engine: event.target.value })
            }
          >
            <option value="hologres">Hologres</option>
            <option value="maxcompute">MaxCompute</option>
          </select>
        </label>
        {textInputs.map(([key, label]) => (
          <label key={key}>
            {label}
            <input
              value={input[key]}
              disabled={busy}
              onChange={(event) =>
                setInput({ ...input, [key]: event.target.value })
              }
            />
          </label>
        ))}
        <label>
          主键字段（逗号分隔）
          <input
            value={keyText}
            disabled={busy}
            onChange={(event) => setKeyText(event.target.value)}
          />
        </label>
        {input.fields.map((field, index) => (
          <fieldset key={index} disabled={busy}>
            <legend>字段 {index + 1}</legend>
            <label>
              目标字段
              <input
                value={field.name}
                onChange={(event) =>
                  updateField(index, { name: event.target.value })
                }
              />
            </label>
            <label>
              来源字段
              <input
                value={field.sourceColumn}
                onChange={(event) =>
                  updateField(index, { sourceColumn: event.target.value })
                }
              />
            </label>
            <label>
              字段类型
              <input
                value={field.dataType}
                onChange={(event) =>
                  updateField(index, { dataType: event.target.value })
                }
              />
            </label>
            <label>
              字段说明
              <input
                value={field.description}
                onChange={(event) =>
                  updateField(index, { description: event.target.value })
                }
              />
            </label>
            <label>
              <input
                type="checkbox"
                checked={field.nullable}
                onChange={(event) =>
                  updateField(index, { nullable: event.target.checked })
                }
              />
              可为空
            </label>
            <button
              type="button"
              className="ghost-button"
              disabled={input.fields.length === 1}
              onClick={() =>
                setInput({
                  ...input,
                  fields: input.fields.filter(
                    (_, position) => position !== index,
                  ),
                })
              }
            >
              移除字段
            </button>
          </fieldset>
        ))}
        <button
          type="button"
          className="ghost-button"
          disabled={busy || input.fields.length >= 256}
          onClick={() =>
            setInput({ ...input, fields: [...input.fields, emptyField()] })
          }
        >
          添加字段
        </button>
        <label>
          <input
            type="checkbox"
            disabled={busy}
            checked={migrating}
            onChange={(event) => setMigrating(event.target.checked)}
          />
          附上存量迁移、切换与回滚方案
        </label>
        {migrating ? (
          <fieldset disabled={busy}>
            <legend>存量迁移 · 仅生成本地方案</legend>
            {migrationFields.map(([key, label]) => (
              <label key={key}>
                {label}
                <input
                  type={key.startsWith("window") ? "date" : "text"}
                  value={plan[key]}
                  maxLength={512}
                  onChange={(event) =>
                    setPlan({ ...plan, [key]: event.target.value })
                  }
                />
              </label>
            ))}
            {plan.candidateNode && sameNode ? (
              <p role="alert">候选节点与现有节点必须不同。</p>
            ) : null}
            {plan.windowStart && plan.windowEnd && invalidWindow ? (
              <p role="alert">回填结束日必须晚于起始日。</p>
            ) : null}
          </fieldset>
        ) : null}
        <button
          type="button"
          className="primary-button"
          disabled={busy || !ready}
          onClick={() =>
            onSubmit({
              ...input,
              ...(migrating ? { migration: plan } : {}),
              keyColumns: keyText.split(",").map((value) => value.trim()),
            })
          }
        >
          校验词根并生成本地交付包
        </button>
      </div>
    </details>
  );
}

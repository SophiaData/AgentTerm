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
};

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

  function updateField(index: number, changes: Partial<FieldMapping>) {
    setInput((previous) => ({
      ...previous,
      fields: previous.fields.map((field, position) =>
        position === index ? { ...field, ...changes } : field,
      ),
    }));
  }

  const ready =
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
        <button
          type="button"
          className="primary-button"
          disabled={busy || !ready}
          onClick={() =>
            onSubmit({
              ...input,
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

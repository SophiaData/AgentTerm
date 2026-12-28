//! Generate a version-bound local modeling pack from one explicit field mapping.

use crate::task_document::DocumentStore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelingInput {
    engine: String,
    source_table: String,
    target_table: String,
    grain: String,
    key_columns: Vec<String>,
    schedule: String,
    source_filter: String,
    fields: Vec<FieldMapping>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    migration: Option<MigrationPlan>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MigrationPlan {
    current_node: String,
    candidate_node: String,
    window_start: String,
    window_end: String,
    batch: String,
    reconciliation: String,
    cutover: String,
    rollback: String,
    owner: String,
}

impl MigrationPlan {
    fn validate(&self) -> Result<(), String> {
        let fields = [
            &self.current_node,
            &self.candidate_node,
            &self.batch,
            &self.reconciliation,
            &self.cutover,
            &self.rollback,
            &self.owner,
        ];
        if fields.iter().any(|value| !draft_text(value, 512))
            || self
                .current_node
                .trim()
                .eq_ignore_ascii_case(self.candidate_node.trim())
        {
            return Err("请区分新旧节点，并填写批次、对账、切换、回滚与负责人".into());
        }
        let date = |value: &str| {
            let parsed = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .map_err(|_| "回填日期无效".to_string())?;
            if parsed.to_string() != value || value.len() != 10 {
                return Err("回填日期须为 YYYY-MM-DD".to_string());
            }
            Ok(parsed)
        };
        if date(&self.window_start)? >= date(&self.window_end)? {
            return Err("回填起始日必须早于结束日".into());
        }
        Ok(())
    }

    fn render(&self, model: &ModelingInput, manifest: &str) -> String {
        let replay = if model.engine == "maxcompute" {
            "逐日确认静态分区与回填日相符，只核对本批分区，禁止扩大覆盖范围。"
        } else {
            "草稿使用追加写入。先按主键核实已有记录和冲突策略，结果未知时禁止重跑。"
        };
        format!(
            "# 存量迁移方案 · 本地草稿\n\n待独立复核及对象授权，尚未执行。\n\n\
             - 引擎：{} · 来源：{} · 目标：{}\n\
             - 旧节点：{} · 候选节点：{} · 回滚负责人：{}\n\
             - 数据粒度：{} · 主键：{}\n\n\
             ## 回填与对账\n\n\
             1. 保存旧脚本版本、依赖、消费者、调度和上次成功水位。原节点继续供数。\n\
             2. 按 [{}, {}) 分批回填候选。分批策略：{}。{replay}\n\
             3. 固定同一水位，核对双向缺失、主键重复、空值、行数与业务指标。通过条件：{}。逐批留存实例、范围、差异与复核结论。\n\n\
             ## 切换\n\n\
             仅在取得精确对象、范围、动作和当前版本授权后操作。切换条件与窗口：{}。\n\
             冻结旧写入、追平尾差并复核后切换消费者；回读节点版本，核对首周期实例与业务指标。\n\n\
             ## 回滚\n\n\
             触发条件与恢复点：{}。停止后续批次，查清在途实例，取得回滚授权后恢复原消费者、版本、调度与水位。核对缺口、补数结果与对账记录。\n\n\
             ## 任务与产物绑定\n\n{manifest}\n",
            model.engine,
            model.source_table,
            model.target_table,
            self.current_node,
            self.candidate_node,
            self.owner,
            model.grain,
            model.key_columns.join(", "),
            self.window_start,
            self.window_end,
            self.batch,
            self.reconciliation,
            self.cutover,
            self.rollback,
        )
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FieldMapping {
    name: String,
    source_column: String,
    data_type: String,
    nullable: bool,
    description: String,
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.as_bytes()[0].is_ascii_alphabetic()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn table_name(value: &str) -> bool {
    let parts = value.split('.').collect::<Vec<_>>();
    (1..=3).contains(&parts.len()) && parts.iter().all(|part| identifier(part))
}

fn draft_text(value: &str, limit: usize) -> bool {
    !value.trim().is_empty() && value.len() <= limit && !value.chars().any(char::is_control)
}

fn type_name(engine: &str, value: &str) -> bool {
    let upper = value.to_ascii_uppercase();
    let supported: &[&str] = if engine == "hologres" {
        &[
            "TEXT",
            "BIGINT",
            "INTEGER",
            "NUMERIC",
            "DATE",
            "TIMESTAMP",
            "TIMESTAMPTZ",
            "BOOLEAN",
            "DOUBLE PRECISION",
        ]
    } else {
        &[
            "STRING",
            "BIGINT",
            "INT",
            "DECIMAL",
            "DATETIME",
            "DATE",
            "TIMESTAMP",
            "BOOLEAN",
            "DOUBLE",
        ]
    };
    if supported.contains(&upper.as_str()) {
        return true;
    }
    let prefix = if engine == "hologres" {
        "NUMERIC("
    } else {
        "DECIMAL("
    };
    let Some(precision_scale) = upper
        .strip_prefix(prefix)
        .and_then(|value| value.strip_suffix(')'))
    else {
        return false;
    };
    let Some((precision, scale)) = precision_scale.split_once(',') else {
        return false;
    };
    matches!((precision.trim().parse::<u8>(), scale.trim().parse::<u8>()), (Ok(p), Ok(s)) if (1..=38).contains(&p) && s <= p)
}

fn quoted_csv(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

impl ModelingInput {
    fn validate(&self) -> Result<(), String> {
        if let Some(migration) = &self.migration {
            migration.validate()?;
        }
        if !matches!(self.engine.as_str(), "hologres" | "maxcompute")
            || !table_name(&self.source_table)
            || !table_name(&self.target_table)
            || self.source_table.eq_ignore_ascii_case(&self.target_table)
            || !draft_text(&self.grain, 512)
            || !draft_text(&self.schedule, 512)
            || !draft_text(&self.source_filter, 2048)
            || self.source_filter.contains(';')
            || self.source_filter.contains("--")
            || self.source_filter.contains("/*")
            || self.fields.is_empty()
            || self.fields.len() > 256
            || self.key_columns.is_empty()
        {
            return Err(
                "请填写有效的建模引擎、来源、目标、粒度、主键、计划、过滤条件及字段映射".into(),
            );
        }
        let mut names = HashSet::new();
        for field in &self.fields {
            if !identifier(&field.name)
                || !identifier(&field.source_column)
                || !type_name(&self.engine, &field.data_type)
                || !draft_text(&field.description, 512)
                || !names.insert(field.name.to_ascii_lowercase())
                || (self.engine == "maxcompute" && field.name.eq_ignore_ascii_case("dt"))
            {
                return Err(format!("字段映射无效或重复：{}", field.name));
            }
        }
        let mut keys = HashSet::new();
        for key in &self.key_columns {
            if !keys.insert(key.to_ascii_lowercase())
                || !self
                    .fields
                    .iter()
                    .any(|field| field.name == *key && !field.nullable)
            {
                return Err(format!("主键必须唯一且映射为非空字段：{key}"));
            }
        }
        Ok(())
    }

    fn ddl(&self) -> String {
        let columns = self
            .fields
            .iter()
            .map(|field| {
                let data_type = field.data_type.to_ascii_uppercase();
                if self.engine == "hologres" {
                    format!(
                        "  {} {}{}",
                        field.name,
                        data_type,
                        if field.nullable { "" } else { " NOT NULL" }
                    )
                } else {
                    format!(
                        "  {} {} COMMENT '{}'",
                        field.name,
                        data_type,
                        field.description.replace('\'', "''")
                    )
                }
            })
            .collect::<Vec<_>>()
            .join(",\n");
        let partition = if self.engine == "maxcompute" {
            " PARTITIONED BY (dt STRING)"
        } else {
            ""
        };
        format!(
            "CREATE TABLE {} (\n{columns}\n){partition};\n",
            self.target_table
        )
    }

    fn dml(&self) -> String {
        let names = self
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let columns = self
            .fields
            .iter()
            .map(|field| {
                format!(
                    "  CAST({} AS {}) AS {}",
                    field.source_column,
                    field.data_type.to_ascii_uppercase(),
                    field.name
                )
            })
            .collect::<Vec<_>>()
            .join(",\n");
        let insert = if self.engine == "maxcompute" {
            format!(
                "INSERT OVERWRITE TABLE {} PARTITION (dt = '<dt>')",
                self.target_table
            )
        } else {
            format!("INSERT INTO {} ({names})", self.target_table)
        };
        format!(
            "-- 本地候选；执行和重跑策略须经核对及授权。\n{insert}\nSELECT\n{columns}\nFROM {}\nWHERE {};\n",
            self.source_table, self.source_filter
        )
    }

    fn check_roots(&self, result: &Value) -> Result<(), String> {
        let mut expected: HashSet<&str> = self
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .collect();
        if self.engine == "maxcompute" {
            expected.insert("dt");
        }
        let rows = result["results"].as_array().ok_or("词根检查缺少逐列回执")?;
        let mut covered = HashSet::new();
        for row in rows {
            let name = row["field_name"].as_str().ok_or("词根检查缺少字段名")?;
            if !expected.contains(name) || !covered.insert(name) || row["is_valid"] != true {
                return Err(format!("词根检查未通过：{name}"));
            }
        }
        if covered != expected {
            return Err("词根检查回执未覆盖全部建模字段".into());
        }
        Ok(())
    }

    pub(super) fn write(&self, store: &DocumentStore) -> Result<(), String> {
        self.validate()?;
        let ddl = self.ddl();
        let roots = crate::data_mcp::check_model_roots(&self.engine, &ddl)?;
        self.check_roots(&roots)?;
        let root_receipt = serde_json::json!({
            "engine": self.engine,
            "ddlSha256": format!("{:x}", Sha256::digest(ddl.as_bytes())),
            "fields": roots["results"].as_array().ok_or("词根检查缺少逐列回执")?
                .iter().map(|row| serde_json::json!({
                    "fieldName": row["field_name"],
                    "valid": true,
                })).collect::<Vec<_>>(),
        });
        let input_json =
            serde_json::to_vec(&(self, &root_receipt)).map_err(|error| error.to_string())?;
        let version = format!("{:x}", Sha256::digest(&input_json));
        let prefix = format!("agentterm-model-{}", &version[..16]);
        let design = format!(
            "# 建模设计草稿\n\n- 引擎：{}\n- 来源：{}\n- 目标：{}\n- 粒度：{}\n- 主键候选：{}\n- 字段清单：{prefix}-fields.csv\n- 调度：{prefix}-schedule.md\n- SQL：{prefix}-ddl.sql、{prefix}-dml.sql\n- 词根回执：{prefix}-roots.json\n\n提交前核实来源字段、主键唯一性、时间窗口、回滚与生产授权。\n",
            self.engine,
            self.source_table,
            self.target_table,
            self.grain,
            self.key_columns.join(", ")
        );
        let schedule = format!(
            "# 调度计划草稿\n\n- 上游：{}\n- 计划：{}\n- 过滤窗口：{}\n- 失败处理：保留执行证据，核对目标数据及重跑策略。\n",
            self.source_table, self.schedule, self.source_filter
        );
        let mut fields = String::from(
            "column_name,data_type,is_nullable,description,source_column,root_check\n",
        );
        for field in &self.fields {
            fields.push_str(&format!(
                "{},{},{},{},{},pass\n",
                field.name,
                quoted_csv(&field.data_type.to_ascii_uppercase()),
                field.nullable,
                quoted_csv(&field.description),
                field.source_column
            ));
        }
        if self.engine == "maxcompute" {
            fields.push_str("dt,STRING,false,静态日分区,<dt>,pass\n");
        }
        let receipt =
            serde_json::to_string_pretty(&root_receipt).map_err(|error| error.to_string())?;
        let parts = [
            ("fields.csv", "建模字段清单", fields),
            ("schedule.md", "建模调度计划", schedule),
            ("ddl.sql", "建模 DDL 草稿", ddl),
            ("dml.sql", "建模 DML 草稿", self.dml()),
            ("roots.json", "建模词根校验", receipt),
            ("design.md", "建模设计草稿", design),
        ];
        let plan = store.snapshot()?.plan;
        let mut manifest = format!(
            "- 任务 {} · 代次 {} · 建模版本 {version}\n",
            plan.task_id, plan.generation
        );
        for (suffix, label, content) in parts {
            let path = format!("{prefix}-{suffix}");
            let digest = format!("{:x}", Sha256::digest(content.as_bytes()));
            let document = store.write_text_artifact(&path, label, &content)?;
            let artifact = document
                .artifacts
                .iter()
                .find(|item| item.relative_path == path && item.sha256 == digest)
                .ok_or("文件内容发生变化，无法登记方案")?;
            manifest.push_str(&format!("- {path} · v{} · {digest}\n", artifact.version));
        }
        if let Some(migration) = &self.migration {
            let content = migration.render(self, &manifest);
            store.write_text_artifact(
                &format!("{prefix}-migration.md"),
                "迁移、切换与回滚方案",
                &content,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn input() -> ModelingInput {
        serde_json::from_value(json!({
            "engine": "hologres",
            "sourceTable": "cda.ods_hl_gimp__gk_order_info_min",
            "targetTable": "agentterm_order_draft",
            "grain": "每条源订单记录",
            "keyColumns": ["order_id"],
            "schedule": "日调度，重跑窗口待核对",
            "sourceFilter": "order_create_time >= '<start>' AND order_create_time < '<end>'",
            "fields": [
                {"name":"order_id","sourceColumn":"order_id","dataType":"TEXT","nullable":false,"description":"订单标识"},
                {"name":"order_create_time","sourceColumn":"order_create_time","dataType":"TEXT","nullable":false,"description":"订单创建时间"},
                {"name":"order_amt","sourceColumn":"order_amt","dataType":"NUMERIC","nullable":true,"description":"订单金额"}
            ]
        })).unwrap()
    }

    #[test]
    fn migration_checks_window_and_separates_draft_from_execution() {
        let mut model = input();
        let mut migration: MigrationPlan = serde_json::from_value(json!({
            "currentNode":"daily_old", "candidateNode":"daily_new",
            "windowStart":"2026-03-01", "windowEnd":"2026-04-01",
            "batch":"按日", "reconciliation":"差异为零", "cutover":"次日零时",
            "rollback":"任一主键缺失时恢复旧节点", "owner":"值班人"
        }))
        .unwrap();
        assert!(migration.validate().is_ok());
        let plan = migration.render(&model, "binding");
        assert!(plan.contains("[2026-03-01, 2026-04-01)"));
        assert!(plan.contains("尚未执行") && plan.contains("binding"));
        assert!(plan.contains("追加写入"));
        model.engine = "maxcompute".into();
        assert!(migration.render(&model, "binding").contains("静态分区"));
        migration.window_end = migration.window_start.clone();
        assert!(migration.validate().is_err());
        migration.window_end = "2026-02-30".into();
        assert!(migration.validate().is_err());
        migration.window_end = "2026-03-31".into();
        migration.candidate_node = "DAILY_OLD".into();
        assert!(migration.validate().is_err());
        model.migration = Some(migration);
        assert!(model.validate().is_err());
    }

    #[test]
    fn real_mapping_generates_matching_ddl_and_dml() {
        let input = input();
        assert!(input.validate().is_ok());
        let ddl = input.ddl();
        let dml = input.dml();
        assert!(ddl.contains("order_id TEXT NOT NULL"));
        assert!(ddl.contains("order_create_time TEXT NOT NULL"));
        assert!(ddl.contains("order_amt NUMERIC"));
        assert!(dml.contains("(order_id, order_create_time, order_amt)"));
        assert!(dml.contains("CAST(order_amt AS NUMERIC) AS order_amt"));
        assert!(dml.contains("FROM cda.ods_hl_gimp__gk_order_info_min"));
    }

    #[test]
    fn rejects_incomplete_or_failed_root_receipts() {
        let input = input();
        let mut roots = json!({"results":[
            {"field_name":"order_id","is_valid":true},
            {"field_name":"order_create_time","is_valid":true},
            {"field_name":"order_amt","is_valid":true}
        ]});
        assert!(input.check_roots(&roots).is_ok());
        roots["results"][2]["is_valid"] = json!(false);
        assert!(input.check_roots(&roots).is_err());
        roots["results"].as_array_mut().unwrap().pop();
        assert!(input.check_roots(&roots).is_err());
    }

    #[test]
    fn maxcompute_static_partition_requires_its_own_root_receipt() {
        let mut input = input();
        input.engine = "maxcompute".into();
        input.fields[0].data_type = "STRING".into();
        input.fields[1].data_type = "STRING".into();
        input.fields[2].data_type = "DECIMAL(18,2)".into();
        assert!(input.validate().is_ok());
        assert!(input.ddl().contains("PARTITIONED BY (dt STRING)"));
        assert!(input.dml().contains("PARTITION (dt = '<dt>')"));
        let mut roots = json!({"results":[
            {"field_name":"order_id","is_valid":true},
            {"field_name":"order_create_time","is_valid":true},
            {"field_name":"order_amt","is_valid":true}
        ]});
        assert!(input.check_roots(&roots).is_err());
        roots["results"]
            .as_array_mut()
            .unwrap()
            .push(json!({"field_name":"dt","is_valid":true}));
        assert!(input.check_roots(&roots).is_ok());
    }
}

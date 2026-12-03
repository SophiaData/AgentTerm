use super::invocation::{self, Invocation};
use super::response::{Assertion, Identity, validate};
use super::verdict::{CheckStatus, aggregate};
use super::{bytes, ensure_directory, install_exact, regular_bytes, timestamp};
use crate::task_acceptance::{
    FileReference, ScriptCheck, ScriptContract, file_digest, hash, no_link, relative_path,
};
use crate::task_document::ProcessIdentity;
use crate::task_process::{ProcessSpec, run_tracked};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CheckReceipt {
    pub check_id: String,
    pub status: CheckStatus,
    pub started_at: String,
    pub finished_at: String,
    pub process: Option<ProcessIdentity>,
    pub invocation: Option<Invocation>,
    pub exit_confirmed: bool,
    pub exit_code: Option<i32>,
    pub stdout_sha256: Option<String>,
    pub assertions: Vec<Assertion>,
    pub diagnostic: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct AcceptanceReport {
    pub identity: Identity,
    pub status: CheckStatus,
    pub checks: Vec<CheckReceipt>,
}

fn references(check: &ScriptCheck) -> impl Iterator<Item = &FileReference> {
    std::iter::once(&check.script)
        .chain(&check.dependencies)
        .chain(&check.fixtures)
}

fn copy_reference(root: &Path, trusted: &Path, file: &FileReference) -> Result<(), String> {
    if file_digest(root, &file.path)? != file.sha256 {
        return Err("验收来源摘要已变化".into());
    }
    let raw = regular_bytes(&root.join(&file.path), 1024 * 1024)?;
    if hash(&raw) != file.sha256 {
        return Err("读取期间验收来源发生变化".into());
    }
    let mut path = trusted.to_path_buf();
    let mut parts = file.path.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        if parts.peek().is_some() {
            ensure_directory(&path)?;
        }
    }
    install_exact(&path, &raw)
}

fn run_check(
    check: &ScriptCheck,
    project: &Path,
    directory: &Path,
    candidate: &Path,
    identity: &Identity,
    python: &Result<PathBuf, String>,
) -> CheckReceipt {
    let check_dir = directory.join(&check.id);
    let trusted = check_dir.join("trusted");
    let mut receipt = CheckReceipt {
        check_id: check.id.clone(),
        status: CheckStatus::Blocked,
        started_at: timestamp(),
        finished_at: String::new(),
        process: None,
        invocation: None,
        exit_confirmed: true,
        exit_code: None,
        stdout_sha256: None,
        assertions: Vec::new(),
        diagnostic: None,
    };
    let result = (|| -> Result<_, String> {
        if !check.script.path.ends_with(".py") {
            return Err("本版验收运行器支持 Python 脚本，请核对脚本类型".into());
        }
        let binary = python.as_ref().map_err(Clone::clone)?.clone();
        ensure_directory(&check_dir)?;
        ensure_directory(&trusted)?;
        let input = check_dir.join("input");
        ensure_directory(&input)?;
        for file in references(check) {
            copy_reference(project, &trusted, file)?;
        }
        let request_path = input.join("request.json");
        let request = serde_json::json!({
            "schemaVersion":1, "identity":identity, "checkId":check.id,
            "criterionIds":check.criterion_ids, "candidateDir":candidate,
        });
        install_exact(&request_path, &bytes(&request)?)?;
        let call = invocation::create(&binary, &trusted, &check.script.path, &request_path)?;
        install_exact(&check_dir.join("invocation.json"), &bytes(&call)?)?;
        receipt.invocation = Some(call.clone());
        // Isolated Python imports only the frozen script's local dependencies
        // and installed standard packages, with no current-directory injection.
        receipt.exit_confirmed = false;
        let output = run_tracked(
            ProcessSpec {
                binary: call.binary,
                args: call.args,
                env: vec![],
                cwd: call.cwd,
                input: vec![],
                settle_helpers: false,
            },
            Duration::from_secs(u64::from(check.timeout_seconds)),
            || false,
            |process| {
                if bytes(&process)
                    .and_then(|raw| install_exact(&check_dir.join("process.json"), &raw))
                    .is_err()
                {
                    return false;
                }
                receipt.process = Some(process);
                true
            },
            || true,
        )
        .map_err(|reason| format!("验收进程未取得完整回执（{reason:?}）"))?;
        receipt.exit_confirmed = true;
        receipt.exit_code = Some(output.exit_code);
        receipt.stdout_sha256 = Some(hash(&output.output));
        install_exact(&check_dir.join("stdout.json"), &output.output)?;
        let checked = validate(
            &output.output,
            identity,
            &check.id,
            &check.criterion_ids,
            output.exit_code,
        )?;
        for assertion in &checked.assertions {
            for evidence in &assertion.evidence_refs {
                file_digest(candidate, evidence)?;
            }
        }
        for file in references(check) {
            if file_digest(&trusted, &file.path)? != file.sha256
                || file_digest(project, &file.path)? != file.sha256
            {
                return Err("验收脚本、依赖或基准在运行期间改变".into());
            }
        }
        Ok(checked)
    })();
    match result {
        Ok(checked) => {
            receipt.status = checked.status;
            receipt.assertions = checked.assertions;
        }
        Err(reason) => receipt.diagnostic = Some(reason),
    }
    receipt.finished_at = timestamp();
    receipt
}

/// The caller freezes and rechecks the candidate, documents and execution logs.
pub(super) fn run_contract(
    contract: &ScriptContract,
    project: &Path,
    directory: &Path,
    candidate: &Path,
    identity: Identity,
) -> Result<AcceptanceReport, String> {
    no_link(directory, true)?;
    no_link(candidate, true)?;
    let directory = directory.canonicalize().map_err(|_| "验收目录不可访问")?;
    let candidate = candidate.canonicalize().map_err(|_| "候选目录不可访问")?;
    let project = project.canonicalize().map_err(|_| "项目目录不可访问")?;
    let criteria: BTreeSet<_> = contract
        .checks
        .iter()
        .flat_map(|check| check.criterion_ids.clone())
        .collect();
    contract.validate(&criteria.into_iter().collect::<Vec<_>>())?;
    let mut names = BTreeSet::new();
    if contract
        .checks
        .iter()
        .any(|check| !relative_path(&check.id) || !names.insert(check.id.to_lowercase()))
        || identity.contract_revision != contract.revision
    {
        return Err("验收检查编号或契约版本无效".into());
    }
    contract.verify_files(&project)?;
    let python = crate::delivery::managed_script_binary();
    let mut checks = Vec::new();
    for check in &contract.checks {
        let receipt = run_check(check, &project, &directory, &candidate, &identity, &python);
        let check_dir = directory.join(&check.id);
        ensure_directory(&check_dir)?;
        install_exact(&check_dir.join("receipt.json"), &bytes(&receipt)?)?;
        checks.push(receipt);
    }
    let statuses: Vec<_> = checks.iter().map(|receipt| receipt.status).collect();
    let mut status = aggregate(0, &statuses);
    if contract.verify_files(&project).is_err() {
        status = CheckStatus::Blocked;
    }
    for check in &contract.checks {
        if references(check).any(|file| {
            file_digest(&directory.join(&check.id).join("trusted"), &file.path)
                .ok()
                .as_deref()
                != Some(file.sha256.as_str())
        }) {
            status = CheckStatus::Blocked;
        }
    }
    let report = AcceptanceReport {
        identity,
        status,
        checks,
    };
    let encoded = bytes(&report)?;
    if encoded.len() > 1024 * 1024 {
        return Err("验收结果超过记录容量，请缩减脚本输出".into());
    }
    install_exact(&directory.join("report.json"), &encoded)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task_acceptance::FileReference;

    #[test]
    fn actual_script_failure_with_zero_exit_blocks_delivery_and_evidence_must_exist() {
        let fixture = tempfile::tempdir().unwrap();
        let project = fixture.path().join("project");
        let candidate = fixture.path().join("candidate");
        std::fs::create_dir(&project).unwrap();
        std::fs::create_dir(&candidate).unwrap();
        std::fs::write(
            candidate.join("json.py"),
            "raise RuntimeError('candidate import must not run')\n",
        )
        .unwrap();
        let script = "import json,sys\nfrom pathlib import Path\nr=json.loads(Path(sys.argv[1]).read_text())\nv=int((Path(r['candidateDir'])/'result.txt').read_text())\na={'criterionId':'TOTAL','status':'passed' if v==25 else 'failed','observed':v,'expected':25,'evidenceRefs':['result.txt'],'message':'total'}\nprint(json.dumps({'schemaVersion':1,'identity':r['identity'],'checkId':r['checkId'],'assertions':[a]}))\n";
        std::fs::write(project.join("check.py"), script).unwrap();
        let mut contract = ScriptContract {
            revision: 1,
            checks: vec![ScriptCheck {
                id: "check".into(),
                criterion_ids: vec!["TOTAL".into()],
                assertion: "Total equals25".into(),
                script: FileReference {
                    path: "check.py".into(),
                    sha256: hash(script.as_bytes()),
                },
                dependencies: vec![],
                fixtures: vec![],
                timeout_seconds: 10,
            }],
        };
        let identity = Identity {
            run_id: "run-one".into(),
            task_id: "task-one".into(),
            generation: 1,
            plan_revision: 1,
            plan_digest: "a".repeat(64),
            candidate_digest: "b".repeat(64),
            contract_revision: 1,
        };
        for (number, expected) in [(24, CheckStatus::Failed), (25, CheckStatus::Passed)] {
            std::fs::write(candidate.join("result.txt"), number.to_string()).unwrap();
            let directory = fixture.path().join(number.to_string());
            std::fs::create_dir(&directory).unwrap();
            let result = run_contract(
                &contract,
                &project,
                &directory,
                &candidate,
                identity.clone(),
            )
            .unwrap();
            assert_eq!(result.status, expected);
            assert_eq!(result.checks[0].exit_code, Some(0));
            assert!(result.checks[0].process.is_some());
            let check_dir = directory.canonicalize().unwrap().join("check");
            invocation::verify(
                result.checks[0].invocation.as_ref().unwrap(),
                &contract.checks[0],
                &check_dir,
                result.checks[0].process.as_ref().unwrap(),
            )
            .unwrap();
        }
        let invalid = script.replace(
            "'evidenceRefs':['result.txt']",
            "'evidenceRefs':['missing.txt']",
        );
        std::fs::write(project.join("check.py"), &invalid).unwrap();
        contract.checks[0].script.sha256 = hash(invalid.as_bytes());
        let directory = fixture.path().join("bad-evidence");
        std::fs::create_dir(&directory).unwrap();
        let result = run_contract(&contract, &project, &directory, &candidate, identity).unwrap();
        assert_eq!(result.status, CheckStatus::Blocked);
    }
}

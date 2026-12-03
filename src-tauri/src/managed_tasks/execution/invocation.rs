//! 受管任务执行调用的构造与主机侧复核。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub(super) const PYTHON_ENTRY: &str = "import runpy,sys,pathlib; p=sys.argv.pop(1); sys.path.insert(0,str(pathlib.Path(p).parent)); runpy.run_path(p,run_name='__main__')";

const SCHEMA_VERSION: u32 = 1;
const MAX_REQUEST_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Invocation {
    pub schema_version: u32,
    pub binary: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub request_digest: String,
}

pub(super) fn create(
    binary: &Path,
    trusted: &Path,
    script_relative: &str,
    request: &Path,
) -> Result<Invocation, String> {
    crate::task_acceptance::no_link(binary, false)
        .map_err(|error| format!("解释器路径无效: {error}"))?;
    crate::task_acceptance::no_link(trusted, true)
        .map_err(|error| format!("受信任目录无效: {error}"))?;
    if !crate::task_acceptance::relative_path(script_relative) {
        return Err("脚本路径必须是受信任目录内的普通相对路径".to_owned());
    }
    if !script_relative.to_ascii_lowercase().ends_with(".py") {
        return Err("脚本文件必须以 .py 结尾".to_owned());
    }
    crate::task_acceptance::file_digest(trusted, script_relative)
        .map_err(|error| format!("脚本文件校验失败: {error}"))?;
    let request_bytes = super::regular_bytes(request, MAX_REQUEST_BYTES)
        .map_err(|error| format!("请求文件无效: {error}"))?;
    let request_digest = crate::task_acceptance::hash(&request_bytes);
    let binary = binary
        .canonicalize()
        .map_err(|error| format!("无法规范化解释器路径: {error}"))?;
    let trusted = trusted
        .canonicalize()
        .map_err(|error| format!("无法规范化受信任目录: {error}"))?;
    let request = request
        .canonicalize()
        .map_err(|error| format!("无法规范化请求文件路径: {error}"))?;
    let script = trusted.join(script_relative);
    Ok(Invocation {
        schema_version: SCHEMA_VERSION,
        binary,
        args: vec![
            "-I".to_owned(),
            "-B".to_owned(),
            "-c".to_owned(),
            PYTHON_ENTRY.to_owned(),
            script.to_string_lossy().into_owned(),
            request.to_string_lossy().into_owned(),
        ],
        cwd: trusted,
        request_digest,
    })
}

pub(super) fn verify(
    record: &Invocation,
    check: &crate::task_acceptance::ScriptCheck,
    check_dir: &Path,
    process: &crate::task_document::ProcessIdentity,
) -> Result<(), String> {
    if record.schema_version != SCHEMA_VERSION {
        return Err(format!("不支持的调用记录版本: {}", record.schema_version));
    }
    if record.binary != PathBuf::from(&process.executable) {
        return Err("调用记录中的解释器与主机进程不一致".to_owned());
    }
    let expected = create(
        Path::new(&process.executable),
        &check_dir.join("trusted"),
        &check.script.path,
        &check_dir.join("input/request.json"),
    )?;
    if &expected != record {
        return Err("调用记录与主机复核结果不一致".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        dir: tempfile::TempDir,
        record: Invocation,
        check: crate::task_acceptance::ScriptCheck,
        process: crate::task_document::ProcessIdentity,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let trusted = root.join("trusted");
        let input = root.join("input");
        std::fs::create_dir_all(&trusted).unwrap();
        std::fs::create_dir_all(&input).unwrap();
        let binary = root.join(if cfg!(windows) {
            "python.exe"
        } else {
            "python"
        });
        std::fs::write(&binary, b"dummy interpreter").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = std::fs::metadata(&binary).unwrap().permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(&binary, permissions).unwrap();
        }
        std::fs::write(trusted.join("task.py"), b"assert True\n").unwrap();
        let request = input.join("request.json");
        std::fs::write(&request, b"{}").unwrap();
        let record = create(&binary, &trusted, "task.py", &request).unwrap();
        let process = crate::task_document::ProcessIdentity {
            pid: 1,
            executable: record.binary.to_string_lossy().into_owned(),
            start_token: None,
        };
        let check = crate::task_acceptance::ScriptCheck {
            id: "check".into(),
            criterion_ids: vec!["C1".into()],
            assertion: "fixture".into(),
            script: crate::task_acceptance::FileReference {
                path: "task.py".into(),
                sha256: crate::task_acceptance::hash(b"assert True\n"),
            },
            dependencies: vec![],
            fixtures: vec![],
            timeout_seconds: 10,
        };
        Fixture {
            dir,
            record,
            check,
            process,
        }
    }

    #[test]
    fn accepts_matching_invocation() {
        let fixture = fixture();
        verify(
            &fixture.record,
            &fixture.check,
            fixture.dir.path(),
            &fixture.process,
        )
        .unwrap();
    }

    #[test]
    fn rejects_tampered_invocation_and_request() {
        let fixture = fixture();
        let check_dir = fixture.dir.path();

        let mut changed = fixture.record.clone();
        changed.cwd = check_dir.join("candidate");
        assert!(verify(&changed, &fixture.check, check_dir, &fixture.process).is_err());

        let mut changed = fixture.record.clone();
        changed.args.remove(0);
        assert!(verify(&changed, &fixture.check, check_dir, &fixture.process).is_err());

        std::fs::write(check_dir.join("input/request.json"), b"{\"tampered\":true}").unwrap();
        assert!(verify(&fixture.record, &fixture.check, check_dir, &fixture.process).is_err());
    }
}

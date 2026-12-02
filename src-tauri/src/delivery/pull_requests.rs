use super::{Delivery, external, model};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const CHANGED: &str = "关联 PR 或提交已变化，请重新读取。";
const INVALID: &str = "GitHub 返回的关联记录不完整，请重新读取。";
const LINKS: &str = r#"query($owner:String!, $repo:String!, $issue:Int!, $after:String) {
  repository(owner:$owner,name:$repo) { nameWithOwner issue(number:$issue) { number title
    refs:closedByPullRequestsReferences(first:50,after:$after,includeClosedPrs:true) {
      totalCount pageInfo { hasNextPage endCursor }
      nodes { id number title state headRefOid repository { nameWithOwner } }
    }
  } }
}"#;

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    name_with_owner: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Pull {
    id: String,
    number: u64,
    title: String,
    state: String,
    head_ref_oid: String,
    repository: Repository,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Tab {
    Checks,
    Reviews,
    Comments,
}

#[derive(Deserialize)]
pub(crate) struct Selection {
    id: String,
    head: String,
    tab: Tab,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    id: String,
    label: String,
    state: Option<String>,
    commit: Option<String>,
    at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
struct Section {
    id: String,
    head: String,
    tab: Tab,
    rows: Vec<Row>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    scope: String,
    task_id: String,
    issue: u64,
    pulls: Vec<Pull>,
    section: Option<Section>,
    checked_at: DateTime<Utc>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    nodes: Vec<Value>,
    total_count: usize,
    page_info: PageInfo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

fn page(value: &Value) -> Result<Page, String> {
    serde_json::from_value(value.clone()).map_err(|_| INVALID.into())
}

fn pages(mut read: impl FnMut(Option<&str>) -> Result<Page, String>) -> Result<Vec<Value>, String> {
    let mut result = Vec::new();
    let mut ids = HashSet::new();
    let mut cursors = HashSet::new();
    let mut after: Option<String> = None;
    let mut count = None;
    for _ in 0..20 {
        let p = read(after.as_deref())?;
        if count.is_some_and(|previous| previous != p.total_count) || p.nodes.len() > 50 {
            return Err(CHANGED.into());
        }
        count = Some(p.total_count);
        if p.page_info.has_next_page && p.nodes.is_empty() {
            return Err(INVALID.into());
        }
        for node in p.nodes {
            let id = field(&node, "id")?;
            if !ids.insert(id.to_owned()) {
                return Err(CHANGED.into());
            }
            result.push(node);
        }
        if !p.page_info.has_next_page {
            return if result.len() == p.total_count {
                Ok(result)
            } else {
                Err(INVALID.into())
            };
        }
        let cursor = p
            .page_info
            .end_cursor
            .filter(|c| !c.is_empty())
            .ok_or(INVALID)?;
        if result.len() >= p.total_count || !cursors.insert(cursor.clone()) {
            return Err(INVALID.into());
        }
        after = Some(cursor);
    }
    Err("记录超过单次核对上限，请在 GitHub 查看完整 PR。".into())
}

fn field<'a>(node: &'a Value, key: &str) -> Result<&'a str, String> {
    node[key]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| INVALID.into())
}

fn graphql(api: &external::Sources<'_>, query: &str, variables: Value) -> Result<Value, String> {
    let input =
        serde_json::to_vec(&json!({"query":query, "variables":variables})).map_err(|_| INVALID)?;
    let bytes = external::call(
        "gh",
        external::strings(&["api", "graphql", "--hostname", "github.com", "--input", "-"]),
        input,
        api.cwd,
        api.cancelled,
    )?;
    let mut result: Value = external::parse(&bytes, "GitHub PR")?;
    if !result["errors"].is_null() || !result["data"].is_object() {
        return Err(INVALID.into());
    }
    Ok(result["data"].take())
}

fn linked(api: &external::Sources<'_>, issue: u64, task: &str) -> Result<Vec<Pull>, String> {
    let repository = &api.config.github_repo;
    let (owner, name) = repository.split_once('/').ok_or(INVALID)?;
    let marker = format!("[TB:{task}]");
    let nodes = pages(|after| {
        let data = graphql(
            api,
            LINKS,
            json!({"owner":owner,"repo":name,"issue":issue,"after":after}),
        )?;
        let repo = &data["repository"];
        let source = &repo["issue"];
        if !field(repo, "nameWithOwner")?.eq_ignore_ascii_case(repository)
            || source["number"].as_u64() != Some(issue)
            || !field(source, "title")?
                .get(..marker.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(&marker))
        {
            return Err("GitHub Issue 与当前钉钉子单不匹配。".into());
        }
        page(&source["refs"])
    })?;
    nodes
        .into_iter()
        .map(|node| {
            let p: Pull = serde_json::from_value(node).map_err(|_| INVALID)?;
            if p.number == 0
                || p.title.trim().is_empty()
                || !model::sha(&p.head_ref_oid)
                || !matches!(p.state.as_str(), "OPEN" | "MERGED" | "CLOSED")
                || !p
                    .repository
                    .name_with_owner
                    .split_once('/')
                    .is_some_and(|(a, b)| model::slug(a) && model::slug(b))
            {
                return Err(INVALID.into());
            }
            Ok(p)
        })
        .collect()
}

impl Tab {
    fn fields(self) -> &'static str {
        match self {
            Self::Checks => {
                r#"commits(last:1){nodes{commit{oid statusCheckRollup{items:contexts(first:50,after:$after){
                totalCount pageInfo{hasNextPage endCursor} nodes{__typename
                ... on CheckRun{id name status conclusion checkSuite{commit{oid}}}
                ... on StatusContext{id context state commit{oid}}}
            }}}}}"#
            }
            Self::Reviews => {
                "items:reviews(first:50,after:$after){totalCount pageInfo{hasNextPage endCursor} nodes{id state submittedAt bodyText commit{oid}}}"
            }
            Self::Comments => {
                "items:comments(first:50,after:$after){totalCount pageInfo{hasNextPage endCursor} nodes{id createdAt bodyText}}"
            }
        }
    }
}

fn section_page(data: &Value, selected: &Selection) -> Result<Page, String> {
    let pr = &data["node"];
    if field(pr, "id")? != selected.id || field(pr, "headRefOid")? != selected.head {
        return Err(CHANGED.into());
    }
    if !matches!(selected.tab, Tab::Checks) {
        return page(&pr["items"]);
    }
    let commit = &pr["commits"]["nodes"][0]["commit"];
    if field(commit, "oid")? != selected.head {
        return Err(CHANGED.into());
    }
    match commit.get("statusCheckRollup") {
        Some(Value::Null) => Ok(Page {
            nodes: vec![],
            total_count: 0,
            page_info: PageInfo {
                has_next_page: false,
                end_cursor: None,
            },
        }),
        Some(rollup) => page(&rollup["items"]),
        None => Err(INVALID.into()),
    }
}

fn row(node: Value, selected: &Selection) -> Result<Row, String> {
    let id = field(&node, "id")?.to_owned();
    let mut row = Row {
        id,
        label: String::new(),
        state: None,
        commit: None,
        at: None,
    };
    match selected.tab {
        Tab::Checks => {
            let (label, state, commit) = match field(&node, "__typename")? {
                "CheckRun" => {
                    let status = field(&node, "status")?;
                    let state = if status == "COMPLETED" {
                        field(&node, "conclusion")?
                    } else {
                        status
                    };
                    (field(&node, "name")?, state, &node["checkSuite"]["commit"])
                }
                "StatusContext" => (
                    field(&node, "context")?,
                    field(&node, "state")?,
                    &node["commit"],
                ),
                _ => return Err(INVALID.into()),
            };
            if field(commit, "oid")? != selected.head {
                return Err(CHANGED.into());
            }
            row.label = label.into();
            row.state = Some(state.into());
            row.commit = Some(selected.head.clone());
        }
        Tab::Reviews | Tab::Comments => {
            row.label = node["bodyText"].as_str().ok_or(INVALID)?.to_owned();
            let time = if matches!(selected.tab, Tab::Reviews) {
                row.state = Some(field(&node, "state")?.into());
                if !node["commit"].is_null() {
                    let sha = field(&node["commit"], "oid")?;
                    if !model::sha(sha) {
                        return Err(INVALID.into());
                    }
                    row.commit = Some(sha.into());
                }
                "submittedAt"
            } else {
                "createdAt"
            };
            row.at = serde_json::from_value(node[time].clone()).map_err(|_| INVALID)?;
        }
    }
    Ok(row)
}

fn section(api: &external::Sources<'_>, selected: &Selection) -> Result<Section, String> {
    let query = format!(
        "query($id:ID!, $after:String) {{node(id:$id) {{ ... on PullRequest {{ id headRefOid {} }} }} }}",
        selected.tab.fields()
    );
    let rows = pages(|after| {
        let data = graphql(api, &query, json!({"id":selected.id,"after":after}))?;
        section_page(&data, selected)
    })?
    .into_iter()
    .map(|node| row(node, selected))
    .collect::<Result<_, _>>()?;
    Ok(Section {
        id: selected.id.clone(),
        head: selected.head.clone(),
        tab: selected.tab,
        rows,
    })
}

fn current(pulls: &[Pull], selected: &Selection) -> Result<(), String> {
    if pulls
        .iter()
        .any(|p| p.id == selected.id && p.head_ref_oid == selected.head)
    {
        Ok(())
    } else {
        Err(CHANGED.into())
    }
}

fn source(
    delivery: &Delivery,
    scope: &str,
    task_id: &str,
    expected: u64,
) -> Result<model::Config, String> {
    let config = delivery.config()?.ok_or("请先配置接单来源")?;
    if expected == 0 || !model::tb_id(task_id) || config.identity()? != scope {
        return Err(CHANGED.into());
    }
    let db = model::load_db(&delivery.root()?.join(model::STATE_FILE))?;
    if delivery.issue_number(&db, &config, task_id)? != expected {
        return Err(CHANGED.into());
    }
    Ok(config)
}

#[tauri::command(async)]
pub(crate) fn open_delivery_pull_request(
    window: tauri::WebviewWindow,
    delivery: tauri::State<'_, Delivery>,
    scope: String,
    task_id: String,
    issue: u64,
    id: String,
    head: String,
) -> Result<(), String> {
    super::require_window(&window)?;
    let config = source(&delivery, &scope, &task_id, issue)?;
    let start = Instant::now();
    let api = external::Sources {
        config: &config,
        cwd: delivery.root()?,
        cancelled: &|| {
            delivery.stopping.load(Ordering::Acquire) || start.elapsed() > Duration::from_secs(90)
        },
    };
    let pr = linked(&api, issue, &task_id)?
        .into_iter()
        .find(|pr| pr.id == id && pr.head_ref_oid == head)
        .ok_or(CHANGED)?;
    source(&delivery, &scope, &task_id, issue)?;
    super::open_https(&format!(
        "https://github.com/{}/pull/{}",
        pr.repository.name_with_owner, pr.number
    ))
}

#[tauri::command(async)]
pub(crate) fn delivery_pull_requests(
    window: tauri::WebviewWindow,
    delivery: tauri::State<'_, Delivery>,
    scope: String,
    task_id: String,
    issue: u64,
    selection: Option<Selection>,
) -> Result<Snapshot, String> {
    super::require_window(&window)?;
    let config = source(&delivery, &scope, &task_id, issue)?;
    let start = Instant::now();
    let api = external::Sources {
        config: &config,
        cwd: delivery.root()?,
        cancelled: &|| {
            delivery.stopping.load(Ordering::Acquire) || start.elapsed() > Duration::from_secs(90)
        },
    };
    let mut pulls = linked(&api, issue, &task_id)?;
    let section = if let Some(selected) = selection {
        current(&pulls, &selected)?;
        let details = section(&api, &selected)?;
        pulls = linked(&api, issue, &task_id)?;
        current(&pulls, &selected)?;
        Some(details)
    } else {
        None
    };
    source(&delivery, &scope, &task_id, issue)?;
    Ok(Snapshot {
        scope,
        task_id,
        issue,
        pulls,
        section,
        checked_at: Utc::now(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection(ids: &[&str], count: usize, next: Option<&str>) -> Page {
        page(&json!({
            "nodes": ids.iter().map(|id| json!({"id":id})).collect::<Vec<_>>(),
            "totalCount":count,"pageInfo":{"hasNextPage":next.is_some(),"endCursor":next}
        }))
        .unwrap()
    }

    #[test]
    fn follows_each_cursor_and_rejects_duplicate_or_missing_records() {
        let gather = |second| {
            pages(|after| match after {
                None => Ok(connection(&["one"], 2, Some("next"))),
                Some("next") => Ok(connection(second, 2, None)),
                _ => panic!("unexpected cursor"),
            })
        };
        assert_eq!(gather(&["two"]).unwrap().len(), 2);
        assert!(gather(&["one"]).is_err());
        assert!(gather(&[]).is_err());
        assert!(pages(|_| Ok(connection(&[], 2, Some("cursor")))).is_err());
        assert!(
            pages(|after| if after.is_none() {
                Ok(connection(&["one"], 2, Some("next")))
            } else {
                Ok(connection(&["two", "three"], 3, None))
            })
            .is_err()
        );
    }

    #[test]
    fn checks_must_belong_to_the_selected_pull_and_head() {
        let selected = Selection {
            id: "PR_one".into(),
            head: "a".repeat(40),
            tab: Tab::Checks,
        };
        let mut data = json!({"node":{"id":"PR_one","headRefOid":selected.head,
            "commits":{"nodes":[{"commit":{"oid":selected.head,"statusCheckRollup":null}}]}}});
        assert!(section_page(&data, &selected).unwrap().nodes.is_empty());
        data["node"]["commits"]["nodes"][0]["commit"]["oid"] = json!("b".repeat(40));
        assert!(section_page(&data, &selected).is_err());
        data["node"]["headRefOid"] = json!("c".repeat(40));
        assert!(section_page(&data, &selected).is_err());
        let mut check = json!({"id":"r","__typename":"CheckRun","name":"unit","status":"COMPLETED",
            "conclusion":"SKIPPED","checkSuite":{"commit":{"oid":selected.head}}});
        assert_eq!(
            row(check.clone(), &selected).unwrap().state.as_deref(),
            Some("SKIPPED")
        );
        check["checkSuite"]["commit"]["oid"] = json!("d".repeat(40));
        assert!(row(check, &selected).is_err());
        let pr = Pull {
            id: "PR_one".into(),
            head_ref_oid: "d".repeat(40),
            number: 1,
            title: "Test".into(),
            state: "OPEN".into(),
            repository: Repository {
                name_with_owner: "a/b".into(),
            },
        };
        assert!(current(&[pr], &selected).is_err());
    }

    #[test]
    fn review_exposes_its_own_commit_even_if_it_predates_the_pull_head() {
        let selected = Selection {
            id: "PR_one".into(),
            head: "a".repeat(40),
            tab: Tab::Reviews,
        };
        let old = "b".repeat(40);
        let review = row(
            json!({"id":"review","bodyText":"","state":"APPROVED",
            "submittedAt":"2026-12-01T00:00:00Z","commit":{"oid":old}}),
            &selected,
        )
        .unwrap();
        assert_eq!(review.commit.as_deref(), Some(old.as_str()));
        assert_eq!(review.state.as_deref(), Some("APPROVED"));
    }
}

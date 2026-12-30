use std::collections::{BTreeMap, HashSet};

use application::{
    account::{ActorVia, NewEntry, Place, Snapshot, SubjectKind, changes},
    registry::{Actor, Via},
};
use axum::{
    body::{Body, Bytes, to_bytes},
    extract::{FromRequestParts, MatchedPath, RawPathParams, Request, State},
    http::{Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use domain::{
    account::{CanvasId, LabelId, Owner, TeamId, UserId},
    eth::SourceKind,
};
use serde_json::{Value, json};

use crate::{
    auth::CurrentUser,
    routes::ApiError,
    state::{Accounts, AppState},
};

const EXCHANGE_ADDRESSES: &str = "entity.exchange_addresses";
const MAX_BULK_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy)]
enum Subject {
    Path(SubjectKind, &'static str),
    Made(SubjectKind, &'static str),
    Labels,
    Bulk,
}

#[derive(Clone, Copy)]
struct Rule {
    action: &'static str,
    subject: Subject,
    within: Option<(SubjectKind, &'static str)>,
    keep: &'static [&'static str],
}

impl Rule {
    const fn on(action: &'static str, kind: SubjectKind, param: &'static str) -> Self {
        Self {
            action,
            subject: Subject::Path(kind, param),
            within: None,
            keep: &[],
        }
    }

    const fn made(action: &'static str, kind: SubjectKind, pointer: &'static str) -> Self {
        Self {
            action,
            subject: Subject::Made(kind, pointer),
            within: None,
            keep: &[],
        }
    }

    const fn within(self, kind: SubjectKind, param: &'static str) -> Self {
        Self {
            within: Some((kind, param)),
            ..self
        }
    }

    const fn keep(self, keep: &'static [&'static str]) -> Self {
        Self { keep, ..self }
    }
}

fn rule(method: &Method, path: &str) -> Option<Rule> {
    use SubjectKind as K;
    Some(match (method.as_str(), path) {
        ("POST", "/cases") => Rule::made("case.create", K::Case, "/id"),
        ("PATCH", "/cases/{case_id}") => Rule::on("case.update", K::Case, "case_id"),
        ("DELETE", "/cases/{case_id}") => Rule::on("case.delete", K::Case, "case_id"),
        ("PUT", "/cases/{case_id}/canvases/{canvas_id}") => {
            Rule::on("case.canvas_add", K::Canvas, "canvas_id").within(K::Case, "case_id")
        }
        ("DELETE", "/cases/{case_id}/canvases/{canvas_id}") => {
            Rule::on("case.canvas_remove", K::Canvas, "canvas_id").within(K::Case, "case_id")
        }
        ("POST", "/cases/{case_id}/comments") => Rule::made("comment.create", K::Comment, "/id"),
        ("PATCH", "/cases/{case_id}/comments/{comment_id}") => {
            Rule::on("comment.update", K::Comment, "comment_id")
        }
        ("DELETE", "/cases/{case_id}/comments/{comment_id}") => {
            Rule::on("comment.delete", K::Comment, "comment_id")
        }
        ("POST", "/cases/{case_id}/watches") => {
            Rule::on("case.watch_add", K::Case, "case_id").keep(&["added", "addresses"])
        }
        ("DELETE", "/cases/{case_id}/watches/{watch_id}") => {
            Rule::on("case.watch_remove", K::Case, "case_id")
        }
        ("POST", "/teams/{team_id}/risk-rules") => {
            Rule::on("team.risk_rules", K::Team, "team_id").keep(&["name", "version"])
        }
        ("POST", "/canvases") => Rule::made("canvas.create", K::Canvas, "/id"),
        ("PATCH", "/canvases/{canvas_id}") => Rule::on("canvas.save", K::Canvas, "canvas_id"),
        ("DELETE", "/canvases/{canvas_id}") => Rule::on("canvas.delete", K::Canvas, "canvas_id"),
        ("DELETE", "/canvases/{canvas_id}/versions/{version_id}") => {
            Rule::on("canvas.version_delete", K::Canvas, "canvas_id")
        }
        ("PUT", "/cases/{case_id}/guests") => Rule::made("case.guest_add", K::User, "/user/id")
            .within(K::Case, "case_id")
            .keep(&["access"]),
        ("DELETE", "/cases/{case_id}/guests/{user_id}") => {
            Rule::on("case.guest_remove", K::User, "user_id").within(K::Case, "case_id")
        }
        ("POST", "/canvases/{canvas_id}/transfer") => {
            Rule::on("canvas.transfer", K::Canvas, "canvas_id")
        }
        ("PUT", "/canvases/{canvas_id}/shares") => Rule::made("access.share", K::User, "/user/id")
            .within(K::Canvas, "canvas_id")
            .keep(&["access"]),
        ("DELETE", "/canvases/{canvas_id}/shares/{user_id}") => {
            Rule::on("access.unshare", K::User, "user_id").within(K::Canvas, "canvas_id")
        }
        ("POST", "/canvases/{canvas_id}/links") => {
            Rule::on("access.link_create", K::Canvas, "canvas_id")
        }
        ("DELETE", "/canvases/{canvas_id}/links/{link_id}") => {
            Rule::on("access.link_revoke", K::Canvas, "canvas_id")
        }
        ("POST", "/canvases/{canvas_id}/exports") => {
            Rule::on("report.export", K::Canvas, "canvas_id")
        }
        ("POST", "/teams") => Rule::made("team.create", K::Team, "/id"),
        ("PATCH", "/teams/{team_id}") => Rule::on("team.update", K::Team, "team_id"),
        ("DELETE", "/teams/{team_id}") => Rule::on("team.delete", K::Team, "team_id"),
        ("POST", "/teams/{team_id}/members") => Rule::made("member.add", K::User, "/user/id")
            .within(K::Team, "team_id")
            .keep(&["role"]),
        ("PATCH", "/teams/{team_id}/members/{user_id}") => {
            Rule::on("member.role", K::User, "user_id").within(K::Team, "team_id")
        }
        ("DELETE", "/teams/{team_id}/members/{user_id}") => {
            Rule::on("member.remove", K::User, "user_id").within(K::Team, "team_id")
        }
        ("POST", "/labels") => Rule::made("label.create", K::Label, "/id"),
        ("PATCH", "/labels/{label_id}") => Rule::on("label.update", K::Label, "label_id"),
        ("DELETE", "/labels/{label_id}") => Rule::on("label.delete", K::Label, "label_id"),
        ("DELETE", "/labels/{label_id}/versions/{version_id}") => {
            Rule::on("label.version_delete", K::Label, "label_id")
        }
        ("POST", "/labels/batch") => Rule {
            action: "label.batch",
            subject: Subject::Labels,
            within: None,
            keep: &[],
        },
        ("POST", "/label-table/bulk") => Rule {
            action: "label.bulk",
            subject: Subject::Bulk,
            within: None,
            keep: &[],
        },
        ("POST", "/entities") => Rule::made("entity.create", K::Entity, "/id"),
        ("PATCH", "/entities/{entity_id}") => Rule::on("entity.update", K::Entity, "entity_id"),
        ("POST", "/entities/{entity_id}/addresses") => {
            Rule::on("entity.addresses", K::Entity, "entity_id").keep(&["attributed"])
        }
        ("POST", "/entities/exchange-addresses") => {
            Rule::made(EXCHANGE_ADDRESSES, K::Entity, "/entity/id").keep(&["attributed"])
        }
        ("POST", "/entities/{entity_id}/facts") => Rule::made("fact.create", K::Fact, "/id"),
        ("DELETE", "/entities/{entity_id}/facts/{fact_id}") => {
            Rule::on("fact.retire", K::Fact, "fact_id")
        }
        ("POST", "/entities/{entity_id}/relations") => {
            Rule::made("relation.create", K::Relation, "/id")
        }
        ("DELETE", "/entities/{entity_id}/relations/{relation_id}") => {
            Rule::on("relation.retire", K::Relation, "relation_id")
        }
        ("POST", "/attributions") => {
            Rule::made("attribution.create", K::Attribution, "/attribution/id")
        }
        ("DELETE", "/attributions/{attribution_id}") => {
            Rule::on("attribution.retire", K::Attribution, "attribution_id")
        }
        ("POST", "/clusters") => Rule::made("cluster.create", K::Cluster, "/cluster/id"),
        ("POST", "/clusters/{cluster_id}/addresses") => {
            Rule::on("cluster.add", K::Cluster, "cluster_id")
        }
        ("POST", "/clusters/merge") => Rule::made("cluster.merge", K::Cluster, "/cluster/id"),
        ("POST", "/clusters/{cluster_id}/split") => {
            Rule::made("cluster.split", K::Cluster, "/cluster/id")
        }
        ("POST", "/clusters/operations/{op_id}/revert") => {
            Rule::made("cluster.revert", K::Cluster, "/cluster_ids/0")
        }
        _ => return None,
    })
}

struct Seen {
    actor: Actor,
    canvas: Option<CanvasId>,
    params: BTreeMap<String, String>,
}

impl Seen {
    fn entry(&self, action: &str) -> NewEntry {
        let (via, via_name) = match &self.actor.via {
            Via::Session => (ActorVia::Session, None),
            Via::Key(key) if key.source_kind == SourceKind::Agent => {
                (ActorVia::Agent, Some(key.name.clone()))
            }
            Via::Key(key) => (ActorVia::Key, Some(key.name.clone())),
        };
        NewEntry {
            actor: self.actor.user.id,
            actor_name: self.actor.user.name.as_str().to_owned(),
            via,
            via_name,
            action: action.to_owned(),
            subject: None,
            title: None,
            details: json!({}),
            place: Place::default(),
        }
    }
}

async fn snapshot(
    accounts: &Accounts,
    kind: SubjectKind,
    id: Option<&str>,
) -> Result<Option<Snapshot>, std::io::Error> {
    match id {
        Some(id) => accounts.journal.snapshot(kind, id).await,
        None => Ok(None),
    }
}

async fn role(accounts: &Accounts, seen: &Seen) -> Result<Option<String>, std::io::Error> {
    let id = |name: &str| seen.params.get(name);
    let (Some(team), Some(user)) = (
        id("team_id").and_then(|raw| raw.parse::<TeamId>().ok()),
        id("user_id").and_then(|raw| raw.parse::<UserId>().ok()),
    ) else {
        return Ok(None);
    };
    accounts.journal.member_role(team, user).await
}

async fn settled(
    accounts: &Accounts,
    seen: &Seen,
    mut place: Place,
) -> Result<Place, std::io::Error> {
    if let Some(case) = place.case {
        if place.owner.is_none()
            && let Some(found) = accounts
                .journal
                .snapshot(SubjectKind::Case, &case.to_string())
                .await?
        {
            place.owner = found.place.owner;
            place.canvas = place.canvas.or(seen.canvas);
        }
        return Ok(place);
    }
    if let Some(canvas) = place.canvas {
        return Ok(accounts
            .journal
            .canvas_place(canvas)
            .await?
            .unwrap_or(place));
    }
    let (Some(Owner::Team(_) | Owner::User(_)), Some(canvas)) = (place.owner, seen.canvas) else {
        return Ok(place);
    };
    if let Some(open) = accounts.journal.canvas_place(canvas).await?
        && open.owner == place.owner
    {
        place.canvas = Some(canvas);
        place.case = open.case;
    }
    Ok(place)
}

struct Before {
    subject: Option<Snapshot>,
    within: Option<Snapshot>,
    role: Option<String>,
    labels: Vec<(LabelId, Place)>,
}

async fn before(
    accounts: &Accounts,
    seen: &Seen,
    rule: &Rule,
    request: Option<&Value>,
) -> Result<Before, std::io::Error> {
    let param = |name: &str| seen.params.get(name).map(String::as_str);
    let subject = match rule.subject {
        Subject::Path(kind, name) => snapshot(accounts, kind, param(name)).await?,
        _ => None,
    };
    let within = match rule.within {
        Some((kind, name)) => snapshot(accounts, kind, param(name)).await?,
        None => None,
    };
    Ok(Before {
        subject,
        within,
        role: role(accounts, seen).await?,
        labels: match request {
            Some(request) => accounts.journal.label_places(&bulk_ids(request)).await?,
            None => Vec::new(),
        },
    })
}

fn bulk_ids(request: &Value) -> Vec<LabelId> {
    request["ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str()?.parse().ok())
        .collect()
}

fn kept(value: &Value) -> Value {
    match value {
        Value::Array(items) => json!(items.len()),
        other => other.clone(),
    }
}

async fn write(
    accounts: &Accounts,
    seen: &Seen,
    rule: &Rule,
    before: Before,
    request: Option<&Value>,
    answer: &Value,
) -> Result<(), std::io::Error> {
    let (kind, id) = match rule.subject {
        Subject::Path(kind, name) => (kind, seen.params.get(name).cloned()),
        Subject::Made(kind, pointer) => (
            kind,
            answer
                .pointer(pointer)
                .and_then(Value::as_str)
                .map(str::to_owned),
        ),
        Subject::Labels => return write_batch(accounts, seen, rule, answer).await,
        Subject::Bulk => {
            return write_bulk(accounts, seen, rule, before.labels, request, answer).await;
        }
    };
    if rule.action == EXCHANGE_ADDRESSES && id.is_none() {
        return Ok(());
    }
    let after = snapshot(accounts, kind, id.as_deref()).await?;
    let mut details = serde_json::Map::new();
    match (&before.subject, &after) {
        (Some(old), Some(new)) => {
            details.insert(
                "changes".to_owned(),
                Value::Object(changes(&old.fields, &new.fields)),
            );
        }
        (None, Some(one)) | (Some(one), None) if !one.fields.is_empty() => {
            let fields: serde_json::Map<_, _> = one
                .fields
                .iter()
                .filter(|(_, value)| !value.is_null() && value.as_str() != Some(""))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            details.insert("fields".to_owned(), Value::Object(fields));
        }
        _ => {}
    }
    for key in rule.keep {
        details.insert((*key).to_owned(), kept(&answer[*key]));
    }
    let role = role(accounts, seen).await?;
    if role != before.role {
        details.insert("changes".to_owned(), json!({ "role": [before.role, role] }));
    }
    if let Some(within) = &before.within {
        details.insert("within".to_owned(), json!(within.title));
    }

    let mut action = rule.action;
    if action == "canvas.save"
        && details["changes"]
            .as_object()
            .is_some_and(|changes| changes.contains_key("title") || changes.contains_key("opening"))
    {
        action = "canvas.update";
    }

    let subject = after.as_ref().or(before.subject.as_ref());
    let anchor = before.within.as_ref().or(subject);
    let mut place = match anchor {
        Some(anchor) => settled(accounts, seen, anchor.place).await?,
        None => Place::default(),
    };
    if rule.action.starts_with("access.") {
        place.case = None;
    }
    if place.canvas.is_none()
        && let (SubjectKind::Canvas, Some(raw)) = (kind, &id)
    {
        place.canvas = raw.parse().ok();
    }
    let entry = NewEntry {
        title: subject.map(|subject| subject.title.clone()),
        subject: id.map(|id| (kind, id)),
        details: Value::Object(details),
        place,
        ..seen.entry(action)
    };
    accounts.journal.append(&[entry]).await
}

async fn write_batch(
    accounts: &Accounts,
    seen: &Seen,
    rule: &Rule,
    answer: &Value,
) -> Result<(), std::io::Error> {
    let created = answer["created"].as_array().map_or(0, Vec::len);
    let Some(first) = answer
        .pointer("/created/0/id")
        .and_then(Value::as_str)
        .filter(|_| created > 0)
    else {
        return Ok(());
    };
    let Some(label) = accounts.journal.snapshot(SubjectKind::Label, first).await? else {
        return Ok(());
    };
    let entry = NewEntry {
        subject: None,
        title: Some(label.title),
        details: json!({ "count": created }),
        place: settled(accounts, seen, label.place).await?,
        ..seen.entry(rule.action)
    };
    accounts.journal.append(&[entry]).await
}

async fn write_bulk(
    accounts: &Accounts,
    seen: &Seen,
    rule: &Rule,
    labels: Vec<(LabelId, Place)>,
    request: Option<&Value>,
    answer: &Value,
) -> Result<(), std::io::Error> {
    let refused: HashSet<LabelId> = answer["failed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|failure| failure["id"].as_str()?.parse().ok())
        .collect();
    let mut done: Vec<(LabelId, Place)> = labels
        .into_iter()
        .filter(|(id, _)| !refused.contains(id))
        .collect();
    let ids: Vec<LabelId> = done.iter().map(|(id, _)| *id).collect();
    for moved in accounts.journal.label_places(&ids).await? {
        if !done.contains(&moved) {
            done.push(moved);
        }
    }
    let mut groups: Vec<(Place, usize)> = Vec::new();
    for (_, place) in done {
        match groups.iter_mut().find(|(known, _)| *known == place) {
            Some((_, count)) => *count += 1,
            None => groups.push((place, 1)),
        }
    }
    let what = request
        .and_then(|request| request.pointer("/action/type"))
        .cloned()
        .unwrap_or(Value::Null);
    let mut entries = Vec::with_capacity(groups.len());
    for (place, count) in groups {
        entries.push(NewEntry {
            details: json!({ "count": count, "what": what }),
            place: settled(accounts, seen, place).await?,
            ..seen.entry(rule.action)
        });
    }
    accounts.journal.append(&entries).await
}

pub async fn record(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let Some(accounts) = state.accounts().cloned() else {
        return next.run(request).await;
    };
    let Some(rule) = request
        .extensions()
        .get::<MatchedPath>()
        .and_then(|path| rule(request.method(), path.as_str()))
    else {
        return next.run(request).await;
    };

    let (mut parts, body) = request.into_parts();
    let Ok(current) = CurrentUser::from_request_parts(&mut parts, &state).await else {
        return next.run(Request::from_parts(parts, body)).await;
    };
    let params = RawPathParams::from_request_parts(&mut parts, &state)
        .await
        .map(|params| {
            params
                .iter()
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect()
        })
        .unwrap_or_default();
    let seen = Seen {
        canvas: current.actor.canvas,
        actor: current.actor,
        params,
    };

    let (body, sent) = if matches!(rule.subject, Subject::Bulk) {
        match to_bytes(body, MAX_BULK_BYTES).await {
            Ok(bytes) => {
                let sent = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
                (Body::from(bytes), Some(sent))
            }
            Err(_) => {
                return ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "the request is too large")
                    .into_response();
            }
        }
    } else {
        (body, None)
    };

    let before = match before(&accounts, &seen, &rule, sent.as_ref()).await {
        Ok(before) => before,
        Err(error) => {
            tracing::error!("activity log is unavailable: {error}");
            return ApiError::unavailable("the activity log is unavailable, nothing was changed")
                .into_response();
        }
    };

    let response = next.run(Request::from_parts(parts, body)).await;
    if !response.status().is_success() {
        return response;
    }
    let (parts, body) = response.into_parts();
    let bytes = match to_bytes(body, usize::MAX).await {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::error!("could not read an answer for the activity log: {error}");
            Bytes::new()
        }
    };
    let answer = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
    let task = tokio::spawn(async move {
        if let Err(error) = write(&accounts, &seen, &rule, before, sent.as_ref(), &answer).await {
            tracing::error!(
                "could not write {} to the activity log: {error}",
                rule.action
            );
        }
    });
    if let Err(error) = task.await {
        tracing::error!("the activity log writer stopped: {error}");
    }
    Response::from_parts(parts, Body::from(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::openapi::ApiDoc;
    use utoipa::OpenApi;

    const QUIET: [&str; 6] = [
        "/canvases/{canvas_id}/autosaves",
        "/label-marks",
        "/label-marks/versions/{version_id}",
        "/label-sources/fetch",
        "/label-sources/labels",
        "/label-sources/control",
    ];

    #[test]
    fn every_change_of_shared_work_is_logged() {
        let spec = serde_json::to_value(ApiDoc::openapi()).unwrap();
        let logged = [
            "/cases",
            "/canvases",
            "/teams",
            "/labels",
            "/label-",
            "/entities",
            "/attributions",
            "/clusters",
        ];
        for (path, operations) in spec["paths"].as_object().unwrap() {
            if QUIET.contains(&path.as_str()) || !logged.iter().any(|root| path.starts_with(root)) {
                continue;
            }
            for method in ["post", "put", "patch", "delete"] {
                if operations.get(method).is_some() {
                    let method = Method::from_bytes(method.to_uppercase().as_bytes()).unwrap();
                    assert!(
                        rule(&method, path).is_some(),
                        "{method} {path} is not logged"
                    );
                }
            }
        }
    }
}

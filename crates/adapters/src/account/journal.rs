use std::{collections::BTreeMap, io};

use application::account::{
    JournalPage, JournalStore, LogEntry, NewEntry, Place, Snapshot, SubjectKind,
};
use domain::account::{CanvasId, CaseId, LabelId, Owner, TeamId, UserId};
use serde_json::Value;
use sqlx::{AssertSqlSafe, postgres::PgRow, types::Json};
use uuid::Uuid;

use crate::{
    account::PgAccounts,
    pg::{QueryExt, ResultExt, RowExt, column, scope::owner_columns},
};

fn snapshot_sql(kind: SubjectKind) -> &'static str {
    match kind {
        SubjectKind::Canvas => {
            "select title, owner_user_id, owner_team_id, id as canvas_id, case_id, \
             jsonb_build_object('title', title, 'opening', opening, 'version', version) as fields \
             from canvases where id = $1"
        }
        SubjectKind::Team => {
            "select name as title, null::uuid as owner_user_id, id as owner_team_id, \
             null::uuid as canvas_id, null::uuid as case_id, \
             jsonb_build_object('name', name) as fields from teams where id = $1"
        }
        SubjectKind::Case => {
            "select k.title, k.owner_user_id, k.owner_team_id, null::uuid as canvas_id, \
             k.id as case_id, jsonb_build_object('title', k.title, 'description', k.description, \
             'status', k.status, 'priority', k.priority, 'resolution', k.resolution, \
             'assignee', u.name, 'due_on', k.due_on) as fields \
             from cases k left join users u on u.id = k.assignee_id where k.id = $1"
        }
        SubjectKind::Comment => {
            "select left(n.body, 80) as title, k.owner_user_id, k.owner_team_id, n.canvas_id, \
             k.id as case_id, jsonb_build_object('body', n.body, 'check', n.check_state, \
             'address', '0x' || encode(n.address, 'hex'), 'tx_hash', '0x' || encode(n.tx_hash, 'hex'), \
             'chain_id', n.chain_id) as fields \
             from case_comments n join cases k on k.id = n.case_id where n.id = $1"
        }
        SubjectKind::Label => {
            "select value as title, owner_user_id, owner_team_id, canvas_id, case_id, \
             jsonb_build_object('value', value, 'note', note, 'chain_id', chain_id, \
             'address', '0x' || encode(address, 'hex'), 'source_kind', source_kind, \
             'source_name', source_name) as fields from labels where id = $1"
        }
        SubjectKind::Entity => {
            "select e.name as title, e.owner_user_id, e.owner_team_id, e.canvas_id, \
             e.case_id, jsonb_build_object('name', e.name, 'kind', e.kind, \
             'aliases', to_jsonb(e.aliases), 'jurisdiction', e.jurisdiction, 'website', e.website, \
             'description', e.description, 'risk', e.risk_override, \
             'shared_with', to_jsonb(e.shared_team_ids)) as fields \
             from registry_entities e where e.id = $1"
        }
        SubjectKind::Attribution => {
            "select e.name as title, a.owner_user_id, a.owner_team_id, a.canvas_id, \
             a.case_id, jsonb_build_object('entity', e.name, 'role', a.role, \
             'method', a.method, 'evidence', a.evidence, 'chain_id', a.chain_id, \
             'address', '0x' || encode(a.address, 'hex')) as fields \
             from registry_attributions a join registry_entities e on e.id = a.entity_id \
             where a.id = $1"
        }
        SubjectKind::Fact => {
            "select e.name as title, f.owner_user_id, f.owner_team_id, f.canvas_id, \
             f.case_id, jsonb_build_object('entity', e.name, 'field', f.field_key, \
             'method', f.method) as fields \
             from identity_facts f join registry_entities e on e.id = f.entity_id where f.id = $1"
        }
        SubjectKind::Relation => {
            "select a.name || ' → ' || b.name as title, r.owner_user_id, r.owner_team_id, \
             r.canvas_id, r.case_id, jsonb_build_object('from', a.name, 'to', b.name, \
             'kind', r.kind, 'method', r.method) as fields from identity_relations r \
             join registry_entities a on a.id = r.from_entity \
             join registry_entities b on b.id = r.to_entity where r.id = $1"
        }
        SubjectKind::Cluster => {
            "select '' as title, owner_user_id, owner_team_id, canvas_id, case_id, \
             jsonb_build_object('size', size, 'chain_id', chain_id) as fields \
             from registry_clusters where id = $1"
        }
        SubjectKind::User => {
            "select name as title, null::uuid as owner_user_id, null::uuid as owner_team_id, \
             null::uuid as canvas_id, null::uuid as case_id, '{}'::jsonb as fields \
             from users where id = $1"
        }
    }
}

fn place_of(row: &PgRow) -> Result<Place, io::Error> {
    let id = |name: &str| row.got::<Option<Uuid>>(name);
    let user = id("owner_user_id")?.map(|user| Owner::User(UserId::from_uuid(user)));
    let team = id("owner_team_id")?.map(|team| Owner::Team(TeamId::from_uuid(team)));
    Ok(Place {
        owner: team.or(user),
        canvas: id("canvas_id")?.map(CanvasId::from_uuid),
        case: id("case_id")?.map(CaseId::from_uuid),
    })
}

fn entry_of(row: &PgRow) -> Result<LogEntry, io::Error> {
    let place = place_of(row)?;
    Ok(LogEntry {
        id: row.got("id")?,
        at: row.got("at")?,
        actor: UserId::from_uuid(row.got("actor_id")?),
        actor_name: row.got("actor_name")?,
        via: row.got("via")?,
        via_name: row.got("via_name")?,
        action: row.got("action")?,
        subject_kind: row.got("subject_kind")?,
        subject_id: row.got("subject_id")?,
        title: row.got("subject_title")?,
        details: row.got::<Json<Value>>("details")?.0,
        case: place.case,
        canvas: place.canvas,
    })
}

impl PgAccounts {
    async fn log_where(
        &self,
        column: &'static str,
        id: Uuid,
        page: JournalPage,
    ) -> Result<Vec<LogEntry>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select * from activity_log where {column} = $1 and ($2::bigint is null or id < $2) \
             order by id desc limit $3"
        )))
        .bind(id)
        .bind(page.before)
        .bind(page.limit)
        .fetch_rows(self.pool(), entry_of)
        .await
    }
}

#[async_trait::async_trait]
impl JournalStore for PgAccounts {
    async fn snapshot(&self, kind: SubjectKind, id: &str) -> Result<Option<Snapshot>, io::Error> {
        let Ok(id) = Uuid::parse_str(id) else {
            return Ok(None);
        };
        sqlx::query(snapshot_sql(kind))
            .bind(id)
            .fetch_row(self.pool(), |row| {
                Ok(Snapshot {
                    title: row.got("title")?,
                    place: place_of(row)?,
                    fields: row.got::<Json<BTreeMap<String, Value>>>("fields")?.0,
                })
            })
            .await
    }

    async fn canvas_place(&self, canvas: CanvasId) -> Result<Option<Place>, io::Error> {
        sqlx::query(
            "select owner_user_id, owner_team_id, id as canvas_id, case_id from canvases where id = $1",
        )
        .bind(canvas.uuid())
        .fetch_row(self.pool(), place_of)
        .await
    }

    async fn label_places(&self, labels: &[LabelId]) -> Result<Vec<(LabelId, Place)>, io::Error> {
        let ids: Vec<Uuid> = labels.iter().map(LabelId::uuid).collect();
        sqlx::query(
            "select id, owner_user_id, owner_team_id, canvas_id, case_id \
             from labels where id = any($1)",
        )
        .bind(ids)
        .fetch_rows(self.pool(), |row| {
            Ok((LabelId::from_uuid(row.got("id")?), place_of(row)?))
        })
        .await
    }

    async fn member_role(&self, team: TeamId, user: UserId) -> Result<Option<String>, io::Error> {
        sqlx::query_scalar("select role from team_members where team_id = $1 and user_id = $2")
            .bind(team.uuid())
            .bind(user.uuid())
            .fetch_optional(self.pool())
            .await
            .pg()
    }

    async fn append(&self, entries: &[NewEntry]) -> Result<(), io::Error> {
        if entries.is_empty() {
            return Ok(());
        }
        let owner = |entry: &NewEntry| entry.place.owner.map_or((None, None), owner_columns);
        sqlx::query(
            "insert into activity_log (actor_id, actor_name, via, via_name, action, subject_kind, \
             subject_id, subject_title, details, owner_user_id, owner_team_id, case_id, canvas_id) \
             select t.actor_id, t.actor_name, t.via, t.via_name, t.action, t.subject_kind, \
             t.subject_id, t.subject_title, t.details, t.owner_user, t.owner_team, t.case_id, \
             t.canvas_id \
             from unnest($1::uuid[], $2::text[], $3::text[], $4::text[], $5::text[], $6::text[], \
             $7::text[], $8::text[], $9::jsonb[], $10::uuid[], $11::uuid[], $12::uuid[], \
             $13::uuid[]) with ordinality \
             as t (actor_id, actor_name, via, via_name, action, subject_kind, subject_id, \
             subject_title, details, owner_user, owner_team, case_id, canvas_id, nth) \
             order by t.nth",
        )
        .bind(column(entries, |entry| entry.actor.uuid()))
        .bind(column(entries, |entry| entry.actor_name.clone()))
        .bind(column(entries, |entry| entry.via.as_str()))
        .bind(column(entries, |entry| entry.via_name.clone()))
        .bind(column(entries, |entry| entry.action.clone()))
        .bind(column(entries, |entry| {
            entry.subject.as_ref().map(|(kind, _)| kind.as_str())
        }))
        .bind(column(entries, |entry| {
            entry.subject.as_ref().map(|(_, id)| id.clone())
        }))
        .bind(column(entries, |entry| entry.title.clone()))
        .bind(column(entries, |entry| Json(entry.details.clone())))
        .bind(column(entries, |entry| owner(entry).0))
        .bind(column(entries, |entry| owner(entry).1))
        .bind(column(entries, |entry| {
            entry.place.case.map(|case| case.uuid())
        }))
        .bind(column(entries, |entry| {
            entry.place.canvas.map(|canvas| canvas.uuid())
        }))
        .run(self.pool())
        .await?;
        Ok(())
    }

    async fn of_case(&self, case: CaseId, page: JournalPage) -> Result<Vec<LogEntry>, io::Error> {
        self.log_where("case_id", case.uuid(), page).await
    }

    async fn of_team(&self, team: TeamId, page: JournalPage) -> Result<Vec<LogEntry>, io::Error> {
        self.log_where("owner_team_id", team.uuid(), page).await
    }

    async fn of_actor(&self, actor: UserId, page: JournalPage) -> Result<Vec<LogEntry>, io::Error> {
        self.log_where("actor_id", actor.uuid(), page).await
    }
}

use std::{collections::BTreeMap, io, str::FromStr};

use application::account::{
    CanvasRecord, Case, CaseGuest, CaseRecord, CaseStore, Comment, CommentTarget, CommentVersion,
    JournalPage, JournalStore, LogEntry, NewEntry, Outline, Place, SharedAddress, Snapshot,
    StoreError, SubjectKind,
};
use domain::{
    account::{
        CanvasId, CaseId, CasePriority, CaseStatus, CheckState, CommentId, LabelId, Owner,
        ShareAccess, TeamId, UserId,
    },
    eth::EthAddress,
};
use serde_json::Value;
use sqlx::{AssertSqlSafe, Row, postgres::PgRow};
use uuid::Uuid;

use crate::account::{
    PgAccounts,
    postgres::{
        canvas_select, chain_param, corrupt, failed, owner_columns, owner_of, purge_layer,
        record_of, role_of, share_of, stored, user_of,
    },
};

const CASE_SELECT: &str = "select k.*, t.name as team_name, m.role as team_role, \
     g.access as guest, a.name as assignee_name, \
     (select count(*) from canvases c where c.case_id = k.id) as canvases, \
     (select count(*) from case_comments n where n.case_id = k.id and n.check_state = 'open') \
     as open_checks \
     from cases k \
     left join teams t on t.id = k.owner_team_id \
     left join team_members m on m.team_id = k.owner_team_id and m.user_id = $1 \
     left join case_guests g on g.case_id = k.id and g.user_id = $1 \
     left join users a on a.id = k.assignee_id";

const COMMENT_SELECT: &str = "select n.*, u.name as author_name, r.name as resolver_name \
     from case_comments n join users u on u.id = n.created_by \
     left join users r on r.id = n.resolved_by";

fn case_of(row: &PgRow) -> Result<CaseRecord, io::Error> {
    let word = |name: &str| row.try_get::<String, _>(name).map_err(failed);
    Ok(CaseRecord {
        case: Case {
            id: CaseId::from_uuid(row.try_get("id").map_err(failed)?),
            number: row.try_get("number").map_err(failed)?,
            owner: owner_of(row)?,
            title: word("title")?,
            description: word("description")?,
            status: CaseStatus::from_str(&word("status")?).map_err(corrupt)?,
            priority: CasePriority::from_str(&word("priority")?).map_err(corrupt)?,
            resolution: word("resolution")?,
            assignee: row
                .try_get::<Option<Uuid>, _>("assignee_id")
                .map_err(failed)?
                .map(UserId::from_uuid),
            due_on: row.try_get("due_on").map_err(failed)?,
            version: row.try_get("version").map_err(failed)?,
            created_by: UserId::from_uuid(row.try_get("created_by").map_err(failed)?),
            created_at: row.try_get("created_at").map_err(failed)?,
            updated_at: row.try_get("updated_at").map_err(failed)?,
            closed_at: row.try_get("closed_at").map_err(failed)?,
        },
        team_name: row.try_get("team_name").map_err(failed)?,
        team_role: role_of(row.try_get("team_role").map_err(failed)?)?,
        guest: share_of(row.try_get("guest").map_err(failed)?)?,
        assignee_name: row.try_get("assignee_name").map_err(failed)?,
        canvases: row.try_get("canvases").map_err(failed)?,
        open_checks: row.try_get("open_checks").map_err(failed)?,
    })
}

fn comment_of(row: &PgRow) -> Result<Comment, io::Error> {
    let address = row
        .try_get::<Option<Vec<u8>>, _>("address")
        .map_err(failed)?
        .map(|raw| EthAddress::try_from(raw).map_err(|_| corrupt("comment address")))
        .transpose()?;
    let tx_hash = row
        .try_get::<Option<Vec<u8>>, _>("tx_hash")
        .map_err(failed)?
        .map(|raw| <[u8; 32]>::try_from(raw).map_err(|_| corrupt("comment transaction")))
        .transpose()?;
    let chain_id = row
        .try_get::<Option<i64>, _>("chain_id")
        .map_err(failed)?
        .map(|raw| u64::try_from(raw).map_err(|_| corrupt("comment chain")))
        .transpose()?;
    Ok(Comment {
        id: CommentId::from_uuid(row.try_get("id").map_err(failed)?),
        case: CaseId::from_uuid(row.try_get("case_id").map_err(failed)?),
        target: CommentTarget {
            canvas: row
                .try_get::<Option<Uuid>, _>("canvas_id")
                .map_err(failed)?
                .map(CanvasId::from_uuid),
            chain_id,
            address,
            tx_hash,
        },
        body: row.try_get("body").map_err(failed)?,
        check: row
            .try_get::<Option<String>, _>("check_state")
            .map_err(failed)?
            .map(|raw| CheckState::from_str(&raw).map_err(corrupt))
            .transpose()?,
        resolved_by: row.try_get("resolver_name").map_err(failed)?,
        resolved_at: row.try_get("resolved_at").map_err(failed)?,
        author: UserId::from_uuid(row.try_get("created_by").map_err(failed)?),
        author_name: row.try_get("author_name").map_err(failed)?,
        created_at: row.try_get("created_at").map_err(failed)?,
        edited_at: row.try_get("edited_at").map_err(failed)?,
    })
}

#[async_trait::async_trait]
impl CaseStore for PgAccounts {
    async fn insert_case(&self, case: &Case) -> Result<(), StoreError> {
        let (user, team) = owner_columns(case.owner);
        sqlx::query(
            "with next as (insert into case_counters (space, last) values (coalesce($3, $2), 1) \
             on conflict (space) do update set last = case_counters.last + 1 returning last) \
             insert into cases (id, owner_user_id, owner_team_id, title, description, status, \
             priority, resolution, assignee_id, due_on, version, created_by, created_at, updated_at, \
             number) \
             select $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, last from next",
        )
        .bind(case.id.uuid())
        .bind(user)
        .bind(team)
        .bind(&case.title)
        .bind(&case.description)
        .bind(case.status.as_str())
        .bind(case.priority.as_str())
        .bind(&case.resolution)
        .bind(case.assignee.map(|user| user.uuid()))
        .bind(case.due_on)
        .bind(case.version)
        .bind(case.created_by.uuid())
        .bind(case.created_at)
        .bind(case.updated_at)
        .execute(self.pool())
        .await
        .map_err(|error| stored(error, "this case already exists"))?;
        Ok(())
    }

    async fn case(&self, id: CaseId, viewer: UserId) -> Result<Option<CaseRecord>, io::Error> {
        sqlx::query(AssertSqlSafe(format!("{CASE_SELECT} where k.id = $2")))
            .bind(viewer.uuid())
            .bind(id.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed)?
            .map(|row| case_of(&row))
            .transpose()
    }

    async fn cases(&self, viewer: UserId) -> Result<Vec<CaseRecord>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{CASE_SELECT} where k.owner_user_id = $1 or m.user_id is not null or g.user_id is not null \
             order by (k.status = 'closed'), k.updated_at desc"
        )))
        .bind(viewer.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed)?
        .iter()
        .map(case_of)
        .collect()
    }

    async fn save_case(&self, case: &Case) -> Result<bool, StoreError> {
        let done = sqlx::query(
            "update cases set title = $3, description = $4, status = $5, priority = $6, \
             resolution = $7, assignee_id = $8, due_on = $9, updated_at = $10, closed_at = $11, \
             version = version + 1 where id = $1 and version = $2",
        )
        .bind(case.id.uuid())
        .bind(case.version)
        .bind(&case.title)
        .bind(&case.description)
        .bind(case.status.as_str())
        .bind(case.priority.as_str())
        .bind(&case.resolution)
        .bind(case.assignee.map(|user| user.uuid()))
        .bind(case.due_on)
        .bind(case.updated_at)
        .bind(case.closed_at)
        .execute(self.pool())
        .await
        .map_err(failed)?;
        Ok(done.rows_affected() == 1)
    }

    async fn delete_case(&self, id: CaseId) -> Result<(), StoreError> {
        let mut tx = self.pool().begin().await.map_err(failed)?;
        purge_layer(&mut tx, "case_id", id.uuid()).await?;
        sqlx::query("delete from cases where id = $1")
            .bind(id.uuid())
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
        tx.commit().await.map_err(failed)?;
        Ok(())
    }

    async fn case_canvases(
        &self,
        id: CaseId,
        viewer: UserId,
    ) -> Result<Vec<CanvasRecord>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{} order by lower(c.title), c.id",
            canvas_select("c.case_id = $2")
        )))
        .bind(viewer.uuid())
        .bind(id.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed)?
        .iter()
        .map(record_of)
        .collect()
    }

    async fn place_canvas(
        &self,
        canvas: CanvasId,
        case: Option<CaseId>,
    ) -> Result<bool, StoreError> {
        let done = sqlx::query(
            "update canvases c set case_id = $2 where c.id = $1 and ($2::uuid is null \
             or exists (select 1 from cases k where k.id = $2 \
             and k.owner_user_id is not distinct from c.owner_user_id \
             and k.owner_team_id is not distinct from c.owner_team_id))",
        )
        .bind(canvas.uuid())
        .bind(case.map(|case| case.uuid()))
        .execute(self.pool())
        .await
        .map_err(failed)?;
        Ok(done.rows_affected() > 0)
    }

    async fn guests(&self, id: CaseId) -> Result<Vec<CaseGuest>, io::Error> {
        sqlx::query(
            "select u.id, u.email, u.name, u.created_at, g.access, g.created_at as invited_at \
             from case_guests g join users u on u.id = g.user_id where g.case_id = $1 \
             order by g.created_at, u.id",
        )
        .bind(id.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            Ok(CaseGuest {
                user: user_of(row, "")?,
                access: share_of(row.try_get("access").map_err(failed)?)?
                    .ok_or_else(|| corrupt("guest access"))?,
                created_at: row.try_get("invited_at").map_err(failed)?,
            })
        })
        .collect()
    }

    async fn put_guest(
        &self,
        id: CaseId,
        user: UserId,
        access: ShareAccess,
    ) -> Result<(), io::Error> {
        sqlx::query(
            "insert into case_guests (case_id, user_id, access) values ($1, $2, $3) \
             on conflict (case_id, user_id) do update set access = excluded.access",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .bind(access.as_str())
        .execute(self.pool())
        .await
        .map_err(failed)?;
        Ok(())
    }

    async fn remove_guest(&self, id: CaseId, user: UserId) -> Result<bool, io::Error> {
        Ok(
            sqlx::query("delete from case_guests where case_id = $1 and user_id = $2")
                .bind(id.uuid())
                .bind(user.uuid())
                .execute(self.pool())
                .await
                .map_err(failed)?
                .rows_affected()
                > 0,
        )
    }

    async fn shared_addresses(
        &self,
        id: CaseId,
        limit: usize,
    ) -> Result<Vec<SharedAddress>, io::Error> {
        sqlx::query(
            "select found.address, array_agg(distinct found.canvas_id) as canvases from ( \
                 select c.id as canvas_id, lower(node #>> '{}') as address from canvases c, \
                 jsonb_path_query(c.document, '$.*.nodes[*].address') node where c.case_id = $1 \
             ) found where found.address is not null group by found.address \
             having count(distinct found.canvas_id) > 1 \
             order by count(distinct found.canvas_id) desc, found.address limit $2",
        )
        .bind(id.uuid())
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(self.pool())
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            Ok(SharedAddress {
                address: row.try_get("address").map_err(failed)?,
                canvases: row
                    .try_get::<Vec<Uuid>, _>("canvases")
                    .map_err(failed)?
                    .into_iter()
                    .map(CanvasId::from_uuid)
                    .collect(),
            })
        })
        .collect()
    }

    async fn outlines(&self, id: CaseId) -> Result<Vec<(CanvasId, Outline)>, io::Error> {
        sqlx::query(
            "select c.id, coalesce((select jsonb_agg(jsonb_build_array(p.key, p.value -> 'x', \
             p.value -> 'y')) from jsonb_each(case when jsonb_typeof(c.document -> 'positions') \
             = 'object' then c.document -> 'positions' else '{}' end) p), '[]') as places, \
             coalesce((select jsonb_agg(jsonb_build_array(e.edge -> 'from', e.edge -> 'to')) \
             from (select edge from jsonb_path_query(c.document, '$.*.edges[*]') edge limit 300) \
             e), '[]') as links from canvases c where c.case_id = $1",
        )
        .bind(id.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            let list = |name: &str| {
                row.try_get::<sqlx::types::Json<Vec<Value>>, _>(name)
                    .map(|found| found.0)
                    .map_err(failed)
            };
            Ok((
                CanvasId::from_uuid(row.try_get("id").map_err(failed)?),
                Outline {
                    places: list("places")?
                        .iter()
                        .filter_map(|place| {
                            Some((
                                place[0].as_str()?.to_owned(),
                                place[1].as_f64()?,
                                place[2].as_f64()?,
                            ))
                        })
                        .collect(),
                    links: list("links")?
                        .iter()
                        .filter_map(|link| {
                            Some((link[0].as_str()?.to_owned(), link[1].as_str()?.to_owned()))
                        })
                        .collect(),
                },
            ))
        })
        .collect()
    }

    async fn comments(&self, id: CaseId) -> Result<Vec<Comment>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{COMMENT_SELECT} where n.case_id = $1 order by n.created_at desc, n.id"
        )))
        .bind(id.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed)?
        .iter()
        .map(comment_of)
        .collect()
    }

    async fn comment(&self, id: CommentId) -> Result<Option<Comment>, io::Error> {
        sqlx::query(AssertSqlSafe(format!("{COMMENT_SELECT} where n.id = $1")))
            .bind(id.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed)?
            .map(|row| comment_of(&row))
            .transpose()
    }

    async fn insert_comment(&self, comment: &Comment) -> Result<(), StoreError> {
        let target = &comment.target;
        let chain = target.chain_id.map(chain_param).transpose()?;
        sqlx::query(
            "insert into case_comments (id, case_id, canvas_id, chain_id, address, tx_hash, body, \
             check_state, created_by, created_at) values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(comment.id.uuid())
        .bind(comment.case.uuid())
        .bind(target.canvas.map(|canvas| canvas.uuid()))
        .bind(chain)
        .bind(target.address.map(|address| address.address().to_vec()))
        .bind(target.tx_hash.map(|hash| hash.to_vec()))
        .bind(&comment.body)
        .bind(comment.check.map(CheckState::as_str))
        .bind(comment.author.uuid())
        .bind(comment.created_at)
        .execute(self.pool())
        .await
        .map_err(failed)?;
        Ok(())
    }

    async fn rewrite_comment(&self, id: CommentId, body: &str) -> Result<(), StoreError> {
        let mut tx = self.pool().begin().await.map_err(failed)?;
        sqlx::query(
            "insert into case_comment_versions (comment_id, body) \
             select id, body from case_comments where id = $1",
        )
        .bind(id.uuid())
        .execute(&mut *tx)
        .await
        .map_err(failed)?;
        sqlx::query("update case_comments set body = $2, edited_at = now() where id = $1")
            .bind(id.uuid())
            .bind(body)
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
        tx.commit().await.map_err(failed)?;
        Ok(())
    }

    async fn settle_comment(
        &self,
        id: CommentId,
        check: Option<CheckState>,
        by: UserId,
    ) -> Result<(), StoreError> {
        let resolved = check == Some(CheckState::Resolved);
        sqlx::query(
            "update case_comments set check_state = $2, \
             resolved_by = case when $3 then $4::uuid end, \
             resolved_at = case when $3 then now() end where id = $1",
        )
        .bind(id.uuid())
        .bind(check.map(CheckState::as_str))
        .bind(resolved)
        .bind(by.uuid())
        .execute(self.pool())
        .await
        .map_err(failed)?;
        Ok(())
    }

    async fn delete_comment(&self, id: CommentId) -> Result<(), StoreError> {
        sqlx::query("delete from case_comments where id = $1")
            .bind(id.uuid())
            .execute(self.pool())
            .await
            .map_err(failed)?;
        Ok(())
    }

    async fn comment_versions(&self, id: CommentId) -> Result<Vec<CommentVersion>, io::Error> {
        sqlx::query(
            "select body, replaced_at from case_comment_versions where comment_id = $1 \
             order by replaced_at desc",
        )
        .bind(id.uuid())
        .fetch_all(self.pool())
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            Ok(CommentVersion {
                body: row.try_get("body").map_err(failed)?,
                replaced_at: row.try_get("replaced_at").map_err(failed)?,
            })
        })
        .collect()
    }
}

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
    let id = |name: &str| row.try_get::<Option<Uuid>, _>(name).map_err(failed);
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
        id: row.try_get("id").map_err(failed)?,
        at: row.try_get("at").map_err(failed)?,
        actor: UserId::from_uuid(row.try_get("actor_id").map_err(failed)?),
        actor_name: row.try_get("actor_name").map_err(failed)?,
        via: row.try_get("via").map_err(failed)?,
        via_name: row.try_get("via_name").map_err(failed)?,
        action: row.try_get("action").map_err(failed)?,
        subject_kind: row.try_get("subject_kind").map_err(failed)?,
        subject_id: row.try_get("subject_id").map_err(failed)?,
        title: row.try_get("subject_title").map_err(failed)?,
        details: row
            .try_get::<sqlx::types::Json<Value>, _>("details")
            .map_err(failed)?
            .0,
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
        .fetch_all(self.pool())
        .await
        .map_err(failed)?
        .iter()
        .map(entry_of)
        .collect()
    }
}

#[async_trait::async_trait]
impl JournalStore for PgAccounts {
    async fn snapshot(&self, kind: SubjectKind, id: &str) -> Result<Option<Snapshot>, io::Error> {
        let Ok(id) = Uuid::parse_str(id) else {
            return Ok(None);
        };
        let row = sqlx::query(snapshot_sql(kind))
            .bind(id)
            .fetch_optional(self.pool())
            .await
            .map_err(failed)?;
        row.map(|row| {
            Ok(Snapshot {
                title: row.try_get("title").map_err(failed)?,
                place: place_of(&row)?,
                fields: row
                    .try_get::<sqlx::types::Json<BTreeMap<String, Value>>, _>("fields")
                    .map_err(failed)?
                    .0,
            })
        })
        .transpose()
    }

    async fn canvas_place(&self, canvas: CanvasId) -> Result<Option<Place>, io::Error> {
        sqlx::query(
            "select owner_user_id, owner_team_id, id as canvas_id, case_id from canvases where id = $1",
        )
        .bind(canvas.uuid())
        .fetch_optional(self.pool())
        .await
        .map_err(failed)?
        .map(|row| place_of(&row))
        .transpose()
    }

    async fn label_places(&self, labels: &[LabelId]) -> Result<Vec<(LabelId, Place)>, io::Error> {
        let ids: Vec<Uuid> = labels.iter().map(LabelId::uuid).collect();
        sqlx::query(
            "select id, owner_user_id, owner_team_id, canvas_id, case_id \
             from labels where id = any($1)",
        )
        .bind(ids)
        .fetch_all(self.pool())
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            Ok((
                LabelId::from_uuid(row.try_get("id").map_err(failed)?),
                place_of(row)?,
            ))
        })
        .collect()
    }

    async fn member_role(&self, team: TeamId, user: UserId) -> Result<Option<String>, io::Error> {
        sqlx::query_scalar("select role from team_members where team_id = $1 and user_id = $2")
            .bind(team.uuid())
            .bind(user.uuid())
            .fetch_optional(self.pool())
            .await
            .map_err(failed)
    }

    async fn append(&self, entry: &NewEntry) -> Result<(), io::Error> {
        let (user, team) = entry.place.owner.map_or((None, None), owner_columns);
        sqlx::query(
            "insert into activity_log (actor_id, actor_name, via, via_name, action, subject_kind, \
             subject_id, subject_title, details, owner_user_id, owner_team_id, case_id, canvas_id) \
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
        )
        .bind(entry.actor.uuid())
        .bind(&entry.actor_name)
        .bind(entry.via.as_str())
        .bind(&entry.via_name)
        .bind(&entry.action)
        .bind(entry.subject.as_ref().map(|(kind, _)| kind.as_str()))
        .bind(entry.subject.as_ref().map(|(_, id)| id))
        .bind(&entry.title)
        .bind(sqlx::types::Json(&entry.details))
        .bind(user)
        .bind(team)
        .bind(entry.place.case.map(|case| case.uuid()))
        .bind(entry.place.canvas.map(|canvas| canvas.uuid()))
        .execute(self.pool())
        .await
        .map_err(failed)?;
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

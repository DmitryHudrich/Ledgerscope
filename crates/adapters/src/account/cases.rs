use std::{io, str::FromStr};

use application::account::{
    CanvasRecord, Case, CaseGuest, CaseRecord, CaseStore, Comment, CommentTarget, CommentVersion,
    Outline, SharedAddress, StoreError,
};
use domain::{
    account::{
        CanvasId, CaseId, CasePriority, CaseStatus, CheckState, CommentId, ShareAccess, UserId,
    },
    eth::EthAddress,
};
use serde_json::Value;
use sqlx::{AssertSqlSafe, postgres::PgRow, types::Json};
use uuid::Uuid;

use crate::{
    account::{
        PgAccounts,
        postgres::{
            canvases::{canvas_select, record_of, role_of, share_of},
            purge_layer,
            users::user_of,
        },
    },
    pg::{
        QueryExt, ResultExt, RowExt, chain_param, corrupt,
        scope::{owner_columns, owner_of},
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
    let word = |name: &str| row.got::<String>(name);
    Ok(CaseRecord {
        case: Case {
            id: CaseId::from_uuid(row.got("id")?),
            number: row.got("number")?,
            owner: owner_of(row)?,
            title: word("title")?,
            description: word("description")?,
            status: CaseStatus::from_str(&word("status")?).map_err(corrupt)?,
            priority: CasePriority::from_str(&word("priority")?).map_err(corrupt)?,
            resolution: word("resolution")?,
            assignee: row
                .got::<Option<Uuid>>("assignee_id")?
                .map(UserId::from_uuid),
            due_on: row.got("due_on")?,
            version: row.got("version")?,
            created_by: UserId::from_uuid(row.got("created_by")?),
            created_at: row.got("created_at")?,
            updated_at: row.got("updated_at")?,
            closed_at: row.got("closed_at")?,
        },
        team_name: row.got("team_name")?,
        team_role: role_of(row.got("team_role")?)?,
        guest: share_of(row.got("guest")?)?,
        assignee_name: row.got("assignee_name")?,
        canvases: row.got("canvases")?,
        open_checks: row.got("open_checks")?,
    })
}

fn comment_of(row: &PgRow) -> Result<Comment, io::Error> {
    let address = row
        .got::<Option<Vec<u8>>>("address")?
        .map(|raw| EthAddress::try_from(raw).map_err(|_| corrupt("comment address")))
        .transpose()?;
    let tx_hash = row
        .got::<Option<Vec<u8>>>("tx_hash")?
        .map(|raw| <[u8; 32]>::try_from(raw).map_err(|_| corrupt("comment transaction")))
        .transpose()?;
    let chain_id = row
        .got::<Option<i64>>("chain_id")?
        .map(|raw| u64::try_from(raw).map_err(|_| corrupt("comment chain")))
        .transpose()?;
    Ok(Comment {
        id: CommentId::from_uuid(row.got("id")?),
        case: CaseId::from_uuid(row.got("case_id")?),
        target: CommentTarget {
            canvas: row
                .got::<Option<Uuid>>("canvas_id")?
                .map(CanvasId::from_uuid),
            chain_id,
            address,
            tx_hash,
        },
        body: row.got("body")?,
        check: row
            .got::<Option<String>>("check_state")?
            .map(|raw| CheckState::from_str(&raw).map_err(corrupt))
            .transpose()?,
        resolved_by: row.got("resolver_name")?,
        resolved_at: row.got("resolved_at")?,
        author: UserId::from_uuid(row.got("created_by")?),
        author_name: row.got("author_name")?,
        created_at: row.got("created_at")?,
        edited_at: row.got("edited_at")?,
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
        .run_unique(self.pool(), "this case already exists")
        .await?;
        Ok(())
    }

    async fn case(&self, id: CaseId, viewer: UserId) -> Result<Option<CaseRecord>, io::Error> {
        sqlx::query(AssertSqlSafe(format!("{CASE_SELECT} where k.id = $2")))
            .bind(viewer.uuid())
            .bind(id.uuid())
            .fetch_row(self.pool(), case_of)
            .await
    }

    async fn cases(&self, viewer: UserId) -> Result<Vec<CaseRecord>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{CASE_SELECT} where k.owner_user_id = $1 or m.user_id is not null or g.user_id is not null \
             order by (k.status = 'closed'), k.updated_at desc"
        )))
        .bind(viewer.uuid())
        .fetch_rows(self.pool(), case_of)
        .await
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
        .run(self.pool())
        .await?;
        Ok(done == 1)
    }

    async fn delete_case(&self, id: CaseId) -> Result<(), StoreError> {
        let mut tx = self.pool().begin().await.pg()?;
        purge_layer(&mut tx, "case_id", id.uuid()).await?;
        sqlx::query("delete from cases where id = $1")
            .bind(id.uuid())
            .run(&mut *tx)
            .await?;
        tx.commit().await.pg()?;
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
        .fetch_rows(self.pool(), record_of)
        .await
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
        .run(self.pool())
        .await?;
        Ok(done > 0)
    }

    async fn guests(&self, id: CaseId) -> Result<Vec<CaseGuest>, io::Error> {
        sqlx::query(
            "select u.id, u.email, u.name, u.created_at, g.access, g.created_at as invited_at \
             from case_guests g join users u on u.id = g.user_id where g.case_id = $1 \
             order by g.created_at, u.id",
        )
        .bind(id.uuid())
        .fetch_rows(self.pool(), |row| {
            Ok(CaseGuest {
                user: user_of(row, "")?,
                access: share_of(row.got("access")?)?.ok_or_else(|| corrupt("guest access"))?,
                created_at: row.got("invited_at")?,
            })
        })
        .await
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
        .run(self.pool())
        .await?;
        Ok(())
    }

    async fn remove_guest(&self, id: CaseId, user: UserId) -> Result<bool, io::Error> {
        Ok(
            sqlx::query("delete from case_guests where case_id = $1 and user_id = $2")
                .bind(id.uuid())
                .bind(user.uuid())
                .run(self.pool())
                .await?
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
        .fetch_rows(self.pool(), |row| {
            Ok(SharedAddress {
                address: row.got("address")?,
                canvases: row
                    .got::<Vec<Uuid>>("canvases")?
                    .into_iter()
                    .map(CanvasId::from_uuid)
                    .collect(),
            })
        })
        .await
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
        .fetch_rows(self.pool(), |row| {
            let list = |name: &str| row.got::<Json<Vec<Value>>>(name).map(|found| found.0);
            Ok((
                CanvasId::from_uuid(row.got("id")?),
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
        .await
    }

    async fn comments(&self, id: CaseId) -> Result<Vec<Comment>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{COMMENT_SELECT} where n.case_id = $1 order by n.created_at desc, n.id"
        )))
        .bind(id.uuid())
        .fetch_rows(self.pool(), comment_of)
        .await
    }

    async fn comment(&self, id: CommentId) -> Result<Option<Comment>, io::Error> {
        sqlx::query(AssertSqlSafe(format!("{COMMENT_SELECT} where n.id = $1")))
            .bind(id.uuid())
            .fetch_row(self.pool(), comment_of)
            .await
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
        .run(self.pool())
        .await?;
        Ok(())
    }

    async fn rewrite_comment(&self, id: CommentId, body: &str) -> Result<(), StoreError> {
        let mut tx = self.pool().begin().await.pg()?;
        sqlx::query(
            "insert into case_comment_versions (comment_id, body) \
             select id, body from case_comments where id = $1",
        )
        .bind(id.uuid())
        .run(&mut *tx)
        .await?;
        sqlx::query("update case_comments set body = $2, edited_at = now() where id = $1")
            .bind(id.uuid())
            .bind(body)
            .run(&mut *tx)
            .await?;
        tx.commit().await.pg()?;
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
        .run(self.pool())
        .await?;
        Ok(())
    }

    async fn delete_comment(&self, id: CommentId) -> Result<(), StoreError> {
        sqlx::query("delete from case_comments where id = $1")
            .bind(id.uuid())
            .run(self.pool())
            .await?;
        Ok(())
    }

    async fn comment_versions(&self, id: CommentId) -> Result<Vec<CommentVersion>, io::Error> {
        sqlx::query(
            "select body, replaced_at from case_comment_versions where comment_id = $1 \
             order by replaced_at desc",
        )
        .bind(id.uuid())
        .fetch_rows(self.pool(), |row| {
            Ok(CommentVersion {
                body: row.got("body")?,
                replaced_at: row.got("replaced_at")?,
            })
        })
        .await
    }
}

use std::{io, str::FromStr};

use application::account::{
    Canvas, CanvasRecord, CanvasShare, CanvasStore, CanvasSummary, CanvasVersion, PublicLink,
    StoreError, ports::CanvasChange,
};
use domain::account::{
    CanvasId, CanvasOpening, CanvasTitle, CanvasVersionId, CaseId, LinkId, ShareAccess, TeamId,
    TeamRole, UserId, VersionKind,
};
use serde_json::Value;
use sqlx::{AssertSqlSafe, postgres::PgRow, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    account::{
        PgAccounts,
        postgres::{purge_layer, users::user_of},
    },
    pg::{
        QueryExt, ResultExt, RowExt, chain_of, chain_param, corrupt,
        scope::{owner_columns, owner_of},
    },
};

const CANVAS_COLUMNS: &str = "c.id, c.owner_user_id, c.owner_team_id, c.title, c.chain_id, c.version, \
     c.opening, c.case_id, c.created_by, c.updated_by, c.created_at, c.updated_at";

const VERSION_COLUMNS: &str = "v.id, v.canvas_id, v.kind, v.label, v.chain_id, v.canvas_version, \
     v.created_by, u.name as author, v.created_at";

pub(crate) fn role_of(raw: Option<String>) -> Result<Option<TeamRole>, io::Error> {
    raw.map(|raw| TeamRole::from_str(&raw).map_err(corrupt))
        .transpose()
}

pub(crate) fn share_of(raw: Option<String>) -> Result<Option<ShareAccess>, io::Error> {
    raw.map(|raw| ShareAccess::from_str(&raw).map_err(corrupt))
        .transpose()
}

fn summary_of(row: &PgRow) -> Result<CanvasSummary, io::Error> {
    let title: String = row.got("title")?;
    Ok(CanvasSummary {
        id: CanvasId::from_uuid(row.got("id")?),
        owner: owner_of(row)?,
        title: CanvasTitle::parse(&title).map_err(|_| corrupt("canvas title"))?,
        chain_id: chain_of(row, "chain_id")?,
        version: row.got("version")?,
        opening: CanvasOpening::from_str(&row.got::<String>("opening")?).map_err(corrupt)?,
        case: row.got::<Option<Uuid>>("case_id")?.map(CaseId::from_uuid),
        created_by: UserId::from_uuid(row.got("created_by")?),
        updated_by: UserId::from_uuid(row.got("updated_by")?),
        created_at: row.got("created_at")?,
        updated_at: row.got("updated_at")?,
    })
}

fn version_of(row: &PgRow) -> Result<CanvasVersion, io::Error> {
    Ok(CanvasVersion {
        id: CanvasVersionId::from_uuid(row.got("id")?),
        canvas: CanvasId::from_uuid(row.got("canvas_id")?),
        kind: VersionKind::from_str(&row.got::<String>("kind")?).map_err(corrupt)?,
        label: row.got("label")?,
        chain_id: chain_of(row, "chain_id")?,
        canvas_version: row.got("canvas_version")?,
        created_by: UserId::from_uuid(row.got("created_by")?),
        author: row.got("author")?,
        created_at: row.got("created_at")?,
    })
}

fn versioned_document(row: &PgRow) -> Result<(CanvasVersion, Value), io::Error> {
    Ok((version_of(row)?, row.got::<Json<Value>>("document")?.0))
}

pub(crate) fn record_of(row: &PgRow) -> Result<CanvasRecord, io::Error> {
    Ok(CanvasRecord {
        summary: summary_of(row)?,
        team_name: row.got("team_name")?,
        team_role: role_of(row.got("team_role")?)?,
        share: share_of(row.got("share")?)?,
        case_guest: share_of(row.got("case_guest")?)?,
        frozen: row.got("frozen")?,
    })
}

fn link_of(row: &PgRow) -> Result<PublicLink, io::Error> {
    Ok(PublicLink {
        id: LinkId::from_uuid(row.got("id")?),
        canvas: CanvasId::from_uuid(row.got("canvas_id")?),
        created_by: UserId::from_uuid(row.got("created_by")?),
        created_at: row.got("created_at")?,
        revoked_at: row.got("revoked_at")?,
    })
}

pub(crate) fn canvas_select(filter: &str) -> String {
    format!(
        "select {CANVAS_COLUMNS}, t.name as team_name, m.role as team_role, s.access as share, \
         g.access as case_guest, coalesce(k.status = 'closed', false) as frozen \
         from canvases c \
         left join teams t on t.id = c.owner_team_id \
         left join team_members m on m.team_id = c.owner_team_id and m.user_id = $1 \
         left join canvas_shares s on s.canvas_id = c.id and s.user_id = $1 \
         left join cases k on k.id = c.case_id \
         left join case_guests g on g.case_id = c.case_id and g.user_id = $1 \
         where {filter}"
    )
}

#[async_trait::async_trait]
impl CanvasStore for PgAccounts {
    async fn insert(&self, canvas: &Canvas) -> Result<(), StoreError> {
        let summary = &canvas.summary;
        let (owner_user, owner_team) = owner_columns(summary.owner);
        sqlx::query(
            "insert into canvases (id, owner_user_id, owner_team_id, title, chain_id, document, version, \
             created_by, updated_by, created_at, updated_at, opening) \
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(summary.id.uuid())
        .bind(owner_user)
        .bind(owner_team)
        .bind(summary.title.as_str())
        .bind(chain_param(summary.chain_id)?)
        .bind(Json(&canvas.document))
        .bind(summary.version)
        .bind(summary.created_by.uuid())
        .bind(summary.updated_by.uuid())
        .bind(summary.created_at)
        .bind(summary.updated_at)
        .bind(summary.opening.as_str())
        .run_unique(&self.pool, "this canvas already exists")
        .await?;
        Ok(())
    }

    async fn record(
        &self,
        id: CanvasId,
        viewer: UserId,
    ) -> Result<Option<CanvasRecord>, io::Error> {
        sqlx::query(AssertSqlSafe(canvas_select("c.id = $2")))
            .bind(viewer.uuid())
            .bind(id.uuid())
            .fetch_row(&self.pool, record_of)
            .await
    }

    async fn document(&self, id: CanvasId) -> Result<Option<Value>, io::Error> {
        sqlx::query("select document from canvases where id = $1")
            .bind(id.uuid())
            .fetch_row(&self.pool, |row| {
                row.got::<Json<Value>>("document")
                    .map(|document| document.0)
            })
            .await
    }

    async fn list(&self, viewer: UserId) -> Result<Vec<CanvasRecord>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{} order by c.updated_at desc",
            canvas_select(
                "c.owner_user_id = $1 or m.user_id is not null or s.user_id is not null \
                 or g.user_id is not null"
            )
        )))
        .bind(viewer.uuid())
        .fetch_rows(&self.pool, record_of)
        .await
    }

    async fn update(
        &self,
        id: CanvasId,
        change: &CanvasChange,
        expected_version: i64,
        by: UserId,
    ) -> Result<CanvasSummary, StoreError> {
        let chain = change.chain_id.map(chain_param).transpose()?;
        let row = sqlx::query(AssertSqlSafe(format!(
            "update canvases c set title = coalesce($3, c.title), chain_id = coalesce($4, c.chain_id), \
             document = coalesce($5, c.document), opening = coalesce($7, c.opening), \
             version = c.version + 1, updated_by = $6, updated_at = now() \
             where c.id = $1 and c.version = $2 returning {CANVAS_COLUMNS}"
        )))
        .bind(id.uuid())
        .bind(expected_version)
        .bind(change.title.as_ref().map(CanvasTitle::as_str))
        .bind(chain)
        .bind(change.document.as_ref().map(Json))
        .bind(by.uuid())
        .bind(change.opening.map(CanvasOpening::as_str))
        .fetch_optional(&self.pool)
        .await
        .pg()?;

        match row {
            Some(row) => Ok(summary_of(&row)?),
            None => {
                let current: Option<i64> =
                    sqlx::query_scalar("select version from canvases where id = $1")
                        .bind(id.uuid())
                        .fetch_optional(&self.pool)
                        .await
                        .pg()?;
                Err(StoreError::Conflict(match current {
                    Some(version) => format!(
                        "the canvas changed since version {expected_version}, it is at version {version} now"
                    ),
                    None => "the canvas is gone".to_owned(),
                }))
            }
        }
    }

    async fn delete(&self, id: CanvasId) -> Result<(), io::Error> {
        let mut tx = self.begin().await?;
        purge_layer(&mut tx, "canvas_id", id.uuid()).await?;
        sqlx::query("delete from canvases where id = $1")
            .bind(id.uuid())
            .run(&mut *tx)
            .await?;
        tx.commit().await.pg()?;
        Ok(())
    }

    async fn hand_over(&self, id: CanvasId, from: UserId, to: TeamId) -> Result<bool, io::Error> {
        Ok(sqlx::query(
            "update canvases set owner_user_id = null, owner_team_id = $3, updated_at = now() \
             where id = $1 and owner_user_id = $2 and case_id is null",
        )
        .bind(id.uuid())
        .bind(from.uuid())
        .bind(to.uuid())
        .run(&self.pool)
        .await?
            > 0)
    }

    async fn shares(&self, id: CanvasId) -> Result<Vec<CanvasShare>, io::Error> {
        sqlx::query(
            "select u.id, u.email, u.name, u.created_at, s.access, s.created_at as shared_at \
             from canvas_shares s join users u on u.id = s.user_id where s.canvas_id = $1 order by s.created_at",
        )
        .bind(id.uuid())
        .fetch_rows(&self.pool, |row| {
            Ok(CanvasShare {
                user: user_of(row, "")?,
                access: share_of(row.got("access")?)?.ok_or_else(|| corrupt("share"))?,
                created_at: row.got("shared_at")?,
            })
        })
        .await
    }

    async fn put_share(
        &self,
        id: CanvasId,
        user: UserId,
        access: ShareAccess,
    ) -> Result<(), io::Error> {
        sqlx::query(
            "insert into canvas_shares (canvas_id, user_id, access) values ($1, $2, $3) \
             on conflict (canvas_id, user_id) do update set access = excluded.access",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .bind(access.as_str())
        .run(&self.pool)
        .await?;
        Ok(())
    }

    async fn remove_share(&self, id: CanvasId, user: UserId) -> Result<bool, io::Error> {
        Ok(
            sqlx::query("delete from canvas_shares where canvas_id = $1 and user_id = $2")
                .bind(id.uuid())
                .bind(user.uuid())
                .run(&self.pool)
                .await?
                > 0,
        )
    }

    async fn insert_link(&self, link: &PublicLink, digest: &[u8]) -> Result<(), io::Error> {
        sqlx::query(
            "insert into canvas_links (id, canvas_id, digest, created_by, created_at) values ($1, $2, $3, $4, $5)",
        )
        .bind(link.id.uuid())
        .bind(link.canvas.uuid())
        .bind(digest)
        .bind(link.created_by.uuid())
        .bind(link.created_at)
        .run(&self.pool)
        .await?;
        Ok(())
    }

    async fn links(&self, id: CanvasId) -> Result<Vec<PublicLink>, io::Error> {
        sqlx::query(
            "select id, canvas_id, created_by, created_at, revoked_at from canvas_links \
             where canvas_id = $1 order by created_at desc",
        )
        .bind(id.uuid())
        .fetch_rows(&self.pool, link_of)
        .await
    }

    async fn revoke_link(
        &self,
        id: CanvasId,
        link: LinkId,
        now: OffsetDateTime,
    ) -> Result<bool, io::Error> {
        Ok(sqlx::query(
            "update canvas_links set revoked_at = $3 where id = $2 and canvas_id = $1 and revoked_at is null",
        )
        .bind(id.uuid())
        .bind(link.uuid())
        .bind(now)
        .run(&self.pool)
        .await?
            > 0)
    }

    async fn by_link(&self, digest: &[u8]) -> Result<Option<Canvas>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {CANVAS_COLUMNS}, c.document from canvas_links l join canvases c on c.id = l.canvas_id \
             where l.digest = $1 and l.revoked_at is null"
        )))
        .bind(digest)
        .fetch_row(&self.pool, |row| {
            Ok(Canvas {
                summary: summary_of(row)?,
                document: row.got::<Json<Value>>("document")?.0,
            })
        })
        .await
    }

    async fn insert_version(
        &self,
        version: &CanvasVersion,
        document: &Value,
    ) -> Result<(), io::Error> {
        sqlx::query(
            "insert into canvas_versions (id, canvas_id, kind, label, chain_id, canvas_version, document, \
             created_by, created_at) values ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(version.id.uuid())
        .bind(version.canvas.uuid())
        .bind(version.kind.as_str())
        .bind(&version.label)
        .bind(chain_param(version.chain_id)?)
        .bind(version.canvas_version)
        .bind(Json(document))
        .bind(version.created_by.uuid())
        .bind(version.created_at)
        .run(&self.pool)
        .await?;
        Ok(())
    }

    async fn versions(&self, canvas: CanvasId) -> Result<Vec<CanvasVersion>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {VERSION_COLUMNS} from canvas_versions v join users u on u.id = v.created_by \
             where v.canvas_id = $1 order by v.created_at desc"
        )))
        .bind(canvas.uuid())
        .fetch_rows(&self.pool, version_of)
        .await
    }

    async fn version(
        &self,
        canvas: CanvasId,
        id: CanvasVersionId,
    ) -> Result<Option<(CanvasVersion, Value)>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {VERSION_COLUMNS}, v.document from canvas_versions v join users u on u.id = v.created_by \
             where v.canvas_id = $1 and v.id = $2"
        )))
        .bind(canvas.uuid())
        .bind(id.uuid())
        .fetch_row(&self.pool, versioned_document)
        .await
    }

    async fn latest_version(
        &self,
        canvas: CanvasId,
        kind: VersionKind,
    ) -> Result<Option<(CanvasVersion, Value)>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {VERSION_COLUMNS}, v.document from canvas_versions v join users u on u.id = v.created_by \
             where v.canvas_id = $1 and v.kind = $2 order by v.created_at desc limit 1"
        )))
        .bind(canvas.uuid())
        .bind(kind.as_str())
        .fetch_row(&self.pool, versioned_document)
        .await
    }

    async fn prune_versions(
        &self,
        canvas: CanvasId,
        kind: VersionKind,
        keep: usize,
    ) -> Result<(), io::Error> {
        sqlx::query(
            "delete from canvas_versions where id in ( \
             select id from canvas_versions where canvas_id = $1 and kind = $2 \
             order by created_at desc offset $3)",
        )
        .bind(canvas.uuid())
        .bind(kind.as_str())
        .bind(i64::try_from(keep).unwrap_or(i64::MAX))
        .run(&self.pool)
        .await?;
        Ok(())
    }

    async fn delete_version(
        &self,
        canvas: CanvasId,
        id: CanvasVersionId,
    ) -> Result<bool, io::Error> {
        let done = sqlx::query("delete from canvas_versions where canvas_id = $1 and id = $2")
            .bind(canvas.uuid())
            .bind(id.uuid())
            .run(&self.pool)
            .await?;
        Ok(done > 0)
    }
}

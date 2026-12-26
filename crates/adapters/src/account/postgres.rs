use std::{io, str::FromStr, sync::Arc, time::Duration};

use crate::account::secrets::{SecretBox, is_sealed};

use application::account::{
    Canvas, CanvasRecord, CanvasShare, CanvasStore, CanvasSummary, CanvasVersion, Credentials,
    LabelMark, LabelMarkVersion, LabelSource, LabelStore, LabelVersion, Member, Membership,
    PublicLink, RpcHeader, RpcNode, RpcNodeStore, SessionStore, SharedRpcNode, SharedRpcStore,
    StoreError, Team, TeamStore, User, UserLabel, UserStore, VersionDeleted, ports::CanvasChange,
};
use domain::{
    account::{
        CanvasId, CanvasOpening, CanvasTitle, CanvasVersionId, CaseId, DisplayName, Email, LabelId,
        LabelValue, LabelVersionId, LinkId, Owner, RpcNodeId, ShareAccess, TeamId, TeamName,
        TeamRole, UserId, VersionKind,
    },
    eth::{Currency, EthAddress, SourceKind},
    registry::Scope,
};
use sqlx::{
    AssertSqlSafe, PgPool, Postgres, Row, Transaction,
    postgres::{PgPoolOptions, PgRow},
};
use time::OffsetDateTime;
use uuid::Uuid;

use application::registry::Visibility;

use crate::registry::{
    scope_columns, scope_of, seen_shared, share_ids, shared_teams, viewer_teams, viewer_user,
};

fn purge_statements(layer: &str) -> [String; 9] {
    let entities = format!("select id from registry_entities where {layer} = $1");
    let clusters = format!("select id from registry_clusters where {layer} = $1");
    let fields = format!("select id from identity_fields where {layer} = $1");
    [
        format!("delete from identity_claims where {layer} = $1"),
        format!(
            "delete from identity_facts where {layer} = $1 or entity_id in ({entities}) \
             or field_id in ({fields})"
        ),
        format!("delete from identity_relations where {layer} = $1"),
        format!(
            "delete from registry_attributions where {layer} = $1 or entity_id in ({entities}) \
             or cluster_id in ({clusters})"
        ),
        format!(
            "delete from registry_cluster_members where scope = $1 or cluster_id in ({clusters})"
        ),
        format!("delete from registry_clusters where {layer} = $1"),
        format!("delete from registry_entities where {layer} = $1"),
        format!("delete from registry_operations where {layer} = $1"),
        format!("delete from identity_fields where {layer} = $1"),
    ]
}

pub(crate) async fn purge_layer(
    tx: &mut Transaction<'static, Postgres>,
    layer: &'static str,
    id: Uuid,
) -> Result<(), io::Error> {
    for statement in purge_statements(layer) {
        sqlx::query(AssertSqlSafe(statement))
            .bind(id)
            .execute(&mut **tx)
            .await
            .map_err(failed)?;
    }
    Ok(())
}

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

const CANVAS_COLUMNS: &str = "c.id, c.owner_user_id, c.owner_team_id, c.title, c.chain_id, c.version, \
     c.opening, c.case_id, c.created_by, c.updated_by, c.created_at, c.updated_at";

const VERSION_COLUMNS: &str = "v.id, v.canvas_id, v.kind, v.label, v.chain_id, v.canvas_version, \
     v.created_by, u.name as author, v.created_at";

const LABEL_SELECT: &str = "select l.id, l.owner_user_id, l.owner_team_id, l.canvas_id, l.case_id, l.chain_id, \
     l.address, l.value, l.note, l.source_kind, l.source_name, l.source_ref, l.confidence, l.evidence, l.created_by, l.created_at, l.updated_at, t.name as team_name, \
     coalesce((select json_agg(json_build_object('id', s.id, 'name', s.name) order by lower(s.name)) \
     from teams s where s.id = any(l.shared_team_ids)), '[]'::json) as shared_teams \
     from labels l \
     left join teams t on t.id = l.owner_team_id";

#[derive(Clone)]
pub struct PgAccounts {
    pool: PgPool,
    secrets: Option<Arc<SecretBox>>,
}

impl PgAccounts {
    pub async fn connect(url: &str, max_connections: u32) -> Result<Self, io::Error> {
        let pool = PgPoolOptions::new()
            .max_connections(max_connections)
            .acquire_timeout(Duration::from_secs(5))
            .connect(url)
            .await
            .map_err(failed)?;
        Ok(Self {
            pool,
            secrets: None,
        })
    }

    pub async fn migrate(&self) -> Result<(), io::Error> {
        MIGRATOR
            .run(&self.pool)
            .await
            .map_err(|error| io::Error::other(format!("postgres migrations failed: {error}")))
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    async fn begin(&self) -> Result<Transaction<'static, Postgres>, io::Error> {
        self.pool.begin().await.map_err(failed)
    }
}

pub(crate) fn failed(error: sqlx::Error) -> io::Error {
    io::Error::other(format!("postgres: {error}"))
}

pub(crate) fn corrupt(what: impl std::fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("postgres holds a broken {what}"),
    )
}

pub(crate) fn stored(error: sqlx::Error, conflict: &str) -> StoreError {
    match &error {
        sqlx::Error::Database(database) if database.is_unique_violation() => {
            StoreError::Conflict(conflict.to_owned())
        }
        _ => StoreError::Io(failed(error)),
    }
}

pub(crate) fn chain_param(chain_id: u64) -> Result<i64, io::Error> {
    i64::try_from(chain_id)
        .map_err(|_| io::Error::other(format!("chain {chain_id} does not fit postgres")))
}

pub(crate) fn chain_of(row: &PgRow, column: &str) -> Result<u64, io::Error> {
    let raw: i64 = row.try_get(column).map_err(failed)?;
    u64::try_from(raw).map_err(|_| corrupt("chain id"))
}

pub(crate) fn address_bytes(address: &EthAddress) -> Vec<u8> {
    address.address().as_slice().to_vec()
}

pub(crate) fn owner_columns(owner: Owner) -> (Option<Uuid>, Option<Uuid>) {
    match owner {
        Owner::User(user) => (Some(user.uuid()), None),
        Owner::Team(team) => (None, Some(team.uuid())),
    }
}

pub(crate) fn owner_of(row: &PgRow) -> Result<Owner, io::Error> {
    let user: Option<Uuid> = row.try_get("owner_user_id").map_err(failed)?;
    let team: Option<Uuid> = row.try_get("owner_team_id").map_err(failed)?;
    match (user, team) {
        (Some(user), None) => Ok(Owner::User(UserId::from_uuid(user))),
        (None, Some(team)) => Ok(Owner::Team(TeamId::from_uuid(team))),
        _ => Err(corrupt("owner")),
    }
}

pub(crate) fn user_of(row: &PgRow, prefix: &str) -> Result<User, io::Error> {
    let column = |name: &str| format!("{prefix}{name}");
    let email: String = row.try_get(column("email").as_str()).map_err(failed)?;
    let name: String = row.try_get(column("name").as_str()).map_err(failed)?;
    Ok(User {
        id: UserId::from_uuid(row.try_get(column("id").as_str()).map_err(failed)?),
        email: Email::parse(&email).map_err(|_| corrupt("email"))?,
        name: DisplayName::parse(&name).map_err(|_| corrupt("user name"))?,
        created_at: row.try_get(column("created_at").as_str()).map_err(failed)?,
    })
}

pub(crate) fn role_of(raw: Option<String>) -> Result<Option<TeamRole>, io::Error> {
    raw.map(|raw| TeamRole::from_str(&raw).map_err(corrupt))
        .transpose()
}

pub(crate) fn share_of(raw: Option<String>) -> Result<Option<ShareAccess>, io::Error> {
    raw.map(|raw| ShareAccess::from_str(&raw).map_err(corrupt))
        .transpose()
}

fn team_of(row: &PgRow) -> Result<Team, io::Error> {
    let name: String = row.try_get("team_name").map_err(failed)?;
    Ok(Team {
        id: TeamId::from_uuid(row.try_get("team_id").map_err(failed)?),
        name: TeamName::parse(&name).map_err(|_| corrupt("team name"))?,
        created_at: row.try_get("team_created_at").map_err(failed)?,
    })
}

fn membership_of(row: &PgRow) -> Result<Membership, io::Error> {
    let role: String = row.try_get("role").map_err(failed)?;
    let members: i64 = row.try_get("members").map_err(failed)?;
    Ok(Membership {
        team: team_of(row)?,
        role: TeamRole::from_str(&role).map_err(corrupt)?,
        members: usize::try_from(members).unwrap_or_default(),
    })
}

fn summary_of(row: &PgRow) -> Result<CanvasSummary, io::Error> {
    let title: String = row.try_get("title").map_err(failed)?;
    Ok(CanvasSummary {
        id: CanvasId::from_uuid(row.try_get("id").map_err(failed)?),
        owner: owner_of(row)?,
        title: CanvasTitle::parse(&title).map_err(|_| corrupt("canvas title"))?,
        chain_id: chain_of(row, "chain_id")?,
        version: row.try_get("version").map_err(failed)?,
        opening: CanvasOpening::from_str(&row.try_get::<String, _>("opening").map_err(failed)?)
            .map_err(corrupt)?,
        case: row
            .try_get::<Option<Uuid>, _>("case_id")
            .map_err(failed)?
            .map(CaseId::from_uuid),
        created_by: UserId::from_uuid(row.try_get("created_by").map_err(failed)?),
        updated_by: UserId::from_uuid(row.try_get("updated_by").map_err(failed)?),
        created_at: row.try_get("created_at").map_err(failed)?,
        updated_at: row.try_get("updated_at").map_err(failed)?,
    })
}

fn version_of(row: &PgRow) -> Result<CanvasVersion, io::Error> {
    Ok(CanvasVersion {
        id: CanvasVersionId::from_uuid(row.try_get("id").map_err(failed)?),
        canvas: CanvasId::from_uuid(row.try_get("canvas_id").map_err(failed)?),
        kind: VersionKind::from_str(&row.try_get::<String, _>("kind").map_err(failed)?)
            .map_err(corrupt)?,
        label: row.try_get("label").map_err(failed)?,
        chain_id: chain_of(row, "chain_id")?,
        canvas_version: row.try_get("canvas_version").map_err(failed)?,
        created_by: UserId::from_uuid(row.try_get("created_by").map_err(failed)?),
        author: row.try_get("author").map_err(failed)?,
        created_at: row.try_get("created_at").map_err(failed)?,
    })
}

fn versioned_document(row: &PgRow) -> Result<(CanvasVersion, serde_json::Value), io::Error> {
    Ok((
        version_of(row)?,
        row.try_get::<sqlx::types::Json<serde_json::Value>, _>("document")
            .map_err(failed)?
            .0,
    ))
}

pub(crate) fn record_of(row: &PgRow) -> Result<CanvasRecord, io::Error> {
    Ok(CanvasRecord {
        summary: summary_of(row)?,
        team_name: row.try_get("team_name").map_err(failed)?,
        team_role: role_of(row.try_get("team_role").map_err(failed)?)?,
        share: share_of(row.try_get("share").map_err(failed)?)?,
        case_guest: share_of(row.try_get("case_guest").map_err(failed)?)?,
        frozen: row.try_get("frozen").map_err(failed)?,
    })
}

fn link_of(row: &PgRow) -> Result<PublicLink, io::Error> {
    Ok(PublicLink {
        id: LinkId::from_uuid(row.try_get("id").map_err(failed)?),
        canvas: CanvasId::from_uuid(row.try_get("canvas_id").map_err(failed)?),
        created_by: UserId::from_uuid(row.try_get("created_by").map_err(failed)?),
        created_at: row.try_get("created_at").map_err(failed)?,
        revoked_at: row.try_get("revoked_at").map_err(failed)?,
    })
}

fn label_of(row: &PgRow) -> Result<UserLabel, io::Error> {
    let address: Vec<u8> = row.try_get("address").map_err(failed)?;
    let value: String = row.try_get("value").map_err(failed)?;
    Ok(UserLabel {
        id: LabelId::from_uuid(row.try_get("id").map_err(failed)?),
        scope: scope_of(row)?,
        team_name: row.try_get("team_name").map_err(failed)?,
        shared_with: shared_teams(row)?,
        chain_id: chain_of(row, "chain_id")?,
        address: EthAddress::try_from(address).map_err(|_| corrupt("label address"))?,
        value: LabelValue::parse(&value).map_err(|_| corrupt("label"))?,
        note: row.try_get("note").map_err(failed)?,
        source: source_of(row)?,
        created_by: UserId::from_uuid(row.try_get("created_by").map_err(failed)?),
        created_at: row.try_get("created_at").map_err(failed)?,
        updated_at: row.try_get("updated_at").map_err(failed)?,
    })
}

fn percent(stored: i16) -> Result<u8, io::Error> {
    u8::try_from(stored).map_err(|_| corrupt("label confidence"))
}

fn source_of(row: &PgRow) -> Result<LabelSource, io::Error> {
    let kind: String = row.try_get("source_kind").map_err(failed)?;
    Ok(LabelSource {
        kind: SourceKind::parse(&kind).ok_or_else(|| corrupt("label source kind"))?,
        name: row.try_get("source_name").map_err(failed)?,
        reference: row.try_get("source_ref").map_err(failed)?,
        confidence: percent(row.try_get("confidence").map_err(failed)?)?,
        evidence: row.try_get("evidence").map_err(failed)?,
    })
}

fn label_version_of(row: &PgRow) -> Result<LabelVersion, io::Error> {
    let value: String = row.try_get("value").map_err(failed)?;
    Ok(LabelVersion {
        id: LabelVersionId::from_uuid(row.try_get("id").map_err(failed)?),
        label: LabelId::from_uuid(row.try_get("label_id").map_err(failed)?),
        value: LabelValue::parse(&value).map_err(|_| corrupt("label version"))?,
        note: row.try_get("note").map_err(failed)?,
        source: source_of(row)?,
        changed_by: UserId::from_uuid(row.try_get("changed_by").map_err(failed)?),
        changed_by_name: row.try_get("author").map_err(failed)?,
        created_at: row.try_get("created_at").map_err(failed)?,
    })
}

async fn record_label_version(
    tx: &mut Transaction<'static, Postgres>,
    label: &UserLabel,
    by: UserId,
) -> Result<(), StoreError> {
    sqlx::query(
        "insert into label_versions (id, label_id, value, note, source_kind, source_name, \
         source_ref, changed_by, created_at, confidence, evidence) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(LabelVersionId::new().uuid())
    .bind(label.id.uuid())
    .bind(label.value.as_str())
    .bind(&label.note)
    .bind(label.source.kind.as_str())
    .bind(&label.source.name)
    .bind(&label.source.reference)
    .bind(by.uuid())
    .bind(label.updated_at)
    .bind(i16::from(label.source.confidence))
    .bind(&label.source.evidence)
    .execute(&mut **tx)
    .await
    .map_err(failed)?;
    Ok(())
}

async fn lock_team(
    tx: &mut Transaction<'static, Postgres>,
    team: TeamId,
) -> Result<(), StoreError> {
    let found = sqlx::query("select id from teams where id = $1 for update")
        .bind(team.uuid())
        .fetch_optional(&mut **tx)
        .await
        .map_err(failed)?;
    if found.is_none() {
        return Err(StoreError::Conflict("the team is gone".to_owned()));
    }
    Ok(())
}

async fn keep_an_owner(
    tx: &mut Transaction<'static, Postgres>,
    team: TeamId,
) -> Result<(), StoreError> {
    let owners: i64 = sqlx::query_scalar(
        "select count(*) from team_members where team_id = $1 and role = 'owner'",
    )
    .bind(team.uuid())
    .fetch_one(&mut **tx)
    .await
    .map_err(failed)?;
    if owners == 0 {
        return Err(StoreError::Conflict(
            "the team needs at least one owner".to_owned(),
        ));
    }
    Ok(())
}

#[async_trait::async_trait]
impl UserStore for PgAccounts {
    async fn insert(&self, user: &User, password_hash: &str) -> Result<(), StoreError> {
        sqlx::query(
            "insert into users (id, email, name, password_hash, created_at) values ($1, $2, $3, $4, $5)",
        )
        .bind(user.id.uuid())
        .bind(user.email.as_str())
        .bind(user.name.as_str())
        .bind(password_hash)
        .bind(user.created_at)
        .execute(&self.pool)
        .await
        .map_err(|error| stored(error, "an account with this email already exists"))?;
        Ok(())
    }

    async fn credentials(&self, email: &Email) -> Result<Option<Credentials>, io::Error> {
        let row = sqlx::query(
            "select id, email, name, created_at, password_hash from users where email = $1",
        )
        .bind(email.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?;
        row.map(|row| {
            Ok(Credentials {
                user: user_of(&row, "")?,
                password_hash: row.try_get("password_hash").map_err(failed)?,
            })
        })
        .transpose()
    }

    async fn credentials_of(&self, id: UserId) -> Result<Option<Credentials>, io::Error> {
        let row = sqlx::query(
            "select id, email, name, created_at, password_hash from users where id = $1",
        )
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?;
        row.map(|row| {
            Ok(Credentials {
                user: user_of(&row, "")?,
                password_hash: row.try_get("password_hash").map_err(failed)?,
            })
        })
        .transpose()
    }

    async fn by_email(&self, email: &Email) -> Result<Option<User>, io::Error> {
        sqlx::query("select id, email, name, created_at from users where email = $1")
            .bind(email.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(failed)?
            .map(|row| user_of(&row, ""))
            .transpose()
    }

    async fn rename(&self, id: UserId, name: &DisplayName) -> Result<(), io::Error> {
        sqlx::query("update users set name = $2, updated_at = now() where id = $1")
            .bind(id.uuid())
            .bind(name.as_str())
            .execute(&self.pool)
            .await
            .map_err(failed)?;
        Ok(())
    }

    async fn currency(&self, id: UserId) -> Result<Option<Currency>, io::Error> {
        let row = sqlx::query("select currency from users where id = $1")
            .bind(id.uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(failed)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let code: Option<String> = row.try_get("currency").map_err(failed)?;
        code.map(|code| code.parse().map_err(io::Error::other))
            .transpose()
    }

    async fn set_currency(&self, id: UserId, currency: Option<Currency>) -> Result<(), io::Error> {
        sqlx::query("update users set currency = $2, updated_at = now() where id = $1")
            .bind(id.uuid())
            .bind(currency.map(|currency| currency.to_string()))
            .execute(&self.pool)
            .await
            .map_err(failed)?;
        Ok(())
    }

    async fn set_password_hash(&self, id: UserId, password_hash: &str) -> Result<(), io::Error> {
        sqlx::query("update users set password_hash = $2, updated_at = now() where id = $1")
            .bind(id.uuid())
            .bind(password_hash)
            .execute(&self.pool)
            .await
            .map_err(failed)?;
        Ok(())
    }
}

#[async_trait::async_trait]
impl SessionStore for PgAccounts {
    async fn insert(
        &self,
        digest: &[u8],
        user: UserId,
        expires_at: OffsetDateTime,
    ) -> Result<(), io::Error> {
        sqlx::query("insert into sessions (digest, user_id, expires_at) values ($1, $2, $3)")
            .bind(digest)
            .bind(user.uuid())
            .bind(expires_at)
            .execute(&self.pool)
            .await
            .map_err(failed)?;
        Ok(())
    }

    async fn user(&self, digest: &[u8], now: OffsetDateTime) -> Result<Option<User>, io::Error> {
        sqlx::query(
            "select u.id, u.email, u.name, u.created_at from sessions s \
             join users u on u.id = s.user_id where s.digest = $1 and s.expires_at > $2",
        )
        .bind(digest)
        .bind(now)
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .map(|row| user_of(&row, ""))
        .transpose()
    }

    async fn delete(&self, digest: &[u8]) -> Result<(), io::Error> {
        sqlx::query("delete from sessions where digest = $1")
            .bind(digest)
            .execute(&self.pool)
            .await
            .map_err(failed)?;
        Ok(())
    }

    async fn delete_all(&self, user: UserId) -> Result<(), io::Error> {
        sqlx::query("delete from sessions where user_id = $1")
            .bind(user.uuid())
            .execute(&self.pool)
            .await
            .map_err(failed)?;
        Ok(())
    }

    async fn purge_expired(&self, now: OffsetDateTime) -> Result<u64, io::Error> {
        Ok(sqlx::query("delete from sessions where expires_at <= $1")
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(failed)?
            .rows_affected())
    }
}

const MEMBERSHIP_SELECT: &str = "select t.id as team_id, t.name as team_name, t.created_at as team_created_at, m.role, \
     (select count(*) from team_members x where x.team_id = t.id) as members \
     from team_members m join teams t on t.id = m.team_id";

#[async_trait::async_trait]
impl TeamStore for PgAccounts {
    async fn insert(&self, team: &Team, owner: UserId) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        sqlx::query("insert into teams (id, name, created_at) values ($1, $2, $3)")
            .bind(team.id.uuid())
            .bind(team.name.as_str())
            .bind(team.created_at)
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
        sqlx::query("insert into team_members (team_id, user_id, role, joined_at) values ($1, $2, 'owner', $3)")
            .bind(team.id.uuid())
            .bind(owner.uuid())
            .bind(team.created_at)
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
        tx.commit().await.map_err(failed)?;
        Ok(())
    }

    async fn directory(&self) -> Result<Vec<Team>, io::Error> {
        sqlx::query(
            "select t.id as team_id, t.name as team_name, t.created_at as team_created_at \
             from teams t order by lower(t.name), t.id",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(team_of)
        .collect()
    }

    async fn memberships(&self, user: UserId) -> Result<Vec<Membership>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{MEMBERSHIP_SELECT} where m.user_id = $1 order by lower(t.name), t.id"
        )))
        .bind(user.uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(membership_of)
        .collect()
    }

    async fn membership(
        &self,
        team: TeamId,
        user: UserId,
    ) -> Result<Option<Membership>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{MEMBERSHIP_SELECT} where m.user_id = $1 and m.team_id = $2"
        )))
        .bind(user.uuid())
        .bind(team.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .map(|row| membership_of(&row))
        .transpose()
    }

    async fn members(&self, team: TeamId) -> Result<Vec<Member>, io::Error> {
        sqlx::query(
            "select u.id, u.email, u.name, u.created_at, m.role, m.joined_at \
             from team_members m join users u on u.id = m.user_id where m.team_id = $1 \
             order by case m.role when 'owner' then 0 when 'admin' then 1 when 'editor' then 2 else 3 end, lower(u.name)",
        )
        .bind(team.uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            let role: String = row.try_get("role").map_err(failed)?;
            Ok(Member {
                user: user_of(row, "")?,
                role: TeamRole::from_str(&role).map_err(corrupt)?,
                joined_at: row.try_get("joined_at").map_err(failed)?,
            })
        })
        .collect()
    }

    async fn add_member(
        &self,
        team: TeamId,
        user: UserId,
        role: TeamRole,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        sqlx::query("insert into team_members (team_id, user_id, role) values ($1, $2, $3)")
            .bind(team.uuid())
            .bind(user.uuid())
            .bind(role.as_str())
            .execute(&mut *tx)
            .await
            .map_err(|error| stored(error, "this user is already in the team"))?;
        sqlx::query(
            "delete from case_guests g using cases k \
             where k.id = g.case_id and k.owner_team_id = $1 and g.user_id = $2",
        )
        .bind(team.uuid())
        .bind(user.uuid())
        .execute(&mut *tx)
        .await
        .map_err(failed)?;
        tx.commit().await.map_err(failed)?;
        Ok(())
    }

    async fn set_role(&self, team: TeamId, user: UserId, role: TeamRole) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        lock_team(&mut tx, team).await?;
        let changed =
            sqlx::query("update team_members set role = $3 where team_id = $1 and user_id = $2")
                .bind(team.uuid())
                .bind(user.uuid())
                .bind(role.as_str())
                .execute(&mut *tx)
                .await
                .map_err(failed)?
                .rows_affected();
        if changed == 0 {
            return Err(StoreError::Conflict(
                "this user is not in the team".to_owned(),
            ));
        }
        keep_an_owner(&mut tx, team).await?;
        tx.commit().await.map_err(failed)?;
        Ok(())
    }

    async fn remove_member(&self, team: TeamId, user: UserId) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        lock_team(&mut tx, team).await?;
        let removed = sqlx::query("delete from team_members where team_id = $1 and user_id = $2")
            .bind(team.uuid())
            .bind(user.uuid())
            .execute(&mut *tx)
            .await
            .map_err(failed)?
            .rows_affected();
        if removed == 0 {
            return Err(StoreError::Conflict(
                "this user is not in the team".to_owned(),
            ));
        }
        keep_an_owner(&mut tx, team).await?;
        tx.commit().await.map_err(failed)?;
        Ok(())
    }

    async fn rename(&self, team: TeamId, name: &TeamName) -> Result<(), io::Error> {
        sqlx::query("update teams set name = $2 where id = $1")
            .bind(team.uuid())
            .bind(name.as_str())
            .execute(&self.pool)
            .await
            .map_err(failed)?;
        Ok(())
    }

    async fn delete(&self, team: TeamId) -> Result<(), io::Error> {
        sqlx::query("delete from teams where id = $1")
            .bind(team.uuid())
            .execute(&self.pool)
            .await
            .map_err(failed)?;
        Ok(())
    }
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
        .bind(sqlx::types::Json(&canvas.document))
        .bind(summary.version)
        .bind(summary.created_by.uuid())
        .bind(summary.updated_by.uuid())
        .bind(summary.created_at)
        .bind(summary.updated_at)
        .bind(summary.opening.as_str())
        .execute(&self.pool)
        .await
        .map_err(|error| stored(error, "this canvas already exists"))?;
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
            .fetch_optional(&self.pool)
            .await
            .map_err(failed)?
            .map(|row| record_of(&row))
            .transpose()
    }

    async fn document(&self, id: CanvasId) -> Result<Option<serde_json::Value>, io::Error> {
        let row = sqlx::query("select document from canvases where id = $1")
            .bind(id.uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(failed)?;
        row.map(|row| {
            row.try_get::<sqlx::types::Json<serde_json::Value>, _>("document")
                .map(|document| document.0)
                .map_err(failed)
        })
        .transpose()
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
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(record_of)
        .collect()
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
        .bind(change.document.as_ref().map(sqlx::types::Json))
        .bind(by.uuid())
        .bind(change.opening.map(CanvasOpening::as_str))
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?;

        match row {
            Some(row) => Ok(summary_of(&row)?),
            None => {
                let current: Option<i64> =
                    sqlx::query_scalar("select version from canvases where id = $1")
                        .bind(id.uuid())
                        .fetch_optional(&self.pool)
                        .await
                        .map_err(failed)?;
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
        let mut tx = self.pool.begin().await.map_err(failed)?;
        purge_layer(&mut tx, "canvas_id", id.uuid()).await?;
        sqlx::query("delete from canvases where id = $1")
            .bind(id.uuid())
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
        tx.commit().await.map_err(failed)?;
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
        .execute(&self.pool)
        .await
        .map_err(failed)?
        .rows_affected()
            > 0)
    }

    async fn shares(&self, id: CanvasId) -> Result<Vec<CanvasShare>, io::Error> {
        sqlx::query(
            "select u.id, u.email, u.name, u.created_at, s.access, s.created_at as shared_at \
             from canvas_shares s join users u on u.id = s.user_id where s.canvas_id = $1 order by s.created_at",
        )
        .bind(id.uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            Ok(CanvasShare {
                user: user_of(row, "")?,
                access: share_of(row.try_get("access").map_err(failed)?)?.ok_or_else(|| corrupt("share"))?,
                created_at: row.try_get("shared_at").map_err(failed)?,
            })
        })
        .collect()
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
        .execute(&self.pool)
        .await
        .map_err(failed)?;
        Ok(())
    }

    async fn remove_share(&self, id: CanvasId, user: UserId) -> Result<bool, io::Error> {
        Ok(
            sqlx::query("delete from canvas_shares where canvas_id = $1 and user_id = $2")
                .bind(id.uuid())
                .bind(user.uuid())
                .execute(&self.pool)
                .await
                .map_err(failed)?
                .rows_affected()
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
        .execute(&self.pool)
        .await
        .map_err(failed)?;
        Ok(())
    }

    async fn links(&self, id: CanvasId) -> Result<Vec<PublicLink>, io::Error> {
        sqlx::query(
            "select id, canvas_id, created_by, created_at, revoked_at from canvas_links \
             where canvas_id = $1 order by created_at desc",
        )
        .bind(id.uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(link_of)
        .collect()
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
        .execute(&self.pool)
        .await
        .map_err(failed)?
        .rows_affected()
            > 0)
    }

    async fn by_link(&self, digest: &[u8]) -> Result<Option<Canvas>, io::Error> {
        let row = sqlx::query(AssertSqlSafe(format!(
            "select {CANVAS_COLUMNS}, c.document from canvas_links l join canvases c on c.id = l.canvas_id \
             where l.digest = $1 and l.revoked_at is null"
        )))
        .bind(digest)
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?;
        row.map(|row| {
            Ok(Canvas {
                summary: summary_of(&row)?,
                document: row
                    .try_get::<sqlx::types::Json<serde_json::Value>, _>("document")
                    .map_err(failed)?
                    .0,
            })
        })
        .transpose()
    }

    async fn insert_version(
        &self,
        version: &CanvasVersion,
        document: &serde_json::Value,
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
        .bind(sqlx::types::Json(document))
        .bind(version.created_by.uuid())
        .bind(version.created_at)
        .execute(&self.pool)
        .await
        .map_err(failed)?;
        Ok(())
    }

    async fn versions(&self, canvas: CanvasId) -> Result<Vec<CanvasVersion>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {VERSION_COLUMNS} from canvas_versions v join users u on u.id = v.created_by \
             where v.canvas_id = $1 order by v.created_at desc"
        )))
        .bind(canvas.uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(version_of)
        .collect()
    }

    async fn version(
        &self,
        canvas: CanvasId,
        id: CanvasVersionId,
    ) -> Result<Option<(CanvasVersion, serde_json::Value)>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {VERSION_COLUMNS}, v.document from canvas_versions v join users u on u.id = v.created_by \
             where v.canvas_id = $1 and v.id = $2"
        )))
        .bind(canvas.uuid())
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .map(|row| versioned_document(&row))
        .transpose()
    }

    async fn latest_version(
        &self,
        canvas: CanvasId,
        kind: VersionKind,
    ) -> Result<Option<(CanvasVersion, serde_json::Value)>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {VERSION_COLUMNS}, v.document from canvas_versions v join users u on u.id = v.created_by \
             where v.canvas_id = $1 and v.kind = $2 order by v.created_at desc limit 1"
        )))
        .bind(canvas.uuid())
        .bind(kind.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .map(|row| versioned_document(&row))
        .transpose()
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
        .execute(&self.pool)
        .await
        .map_err(failed)?;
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
            .execute(&self.pool)
            .await
            .map_err(failed)?;
        Ok(done.rows_affected() > 0)
    }
}

#[async_trait::async_trait]
impl LabelStore for PgAccounts {
    async fn version_counts(&self, ids: &[LabelId]) -> Result<Vec<(LabelId, u32)>, io::Error> {
        let wanted: Vec<_> = ids.iter().map(|id| id.uuid()).collect();
        sqlx::query(
            "select label_id, count(*) as total from label_versions \
             where label_id = any($1) group by label_id",
        )
        .bind(wanted)
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            let total: i64 = row.try_get("total").map_err(failed)?;
            Ok((
                LabelId::from_uuid(row.try_get("label_id").map_err(failed)?),
                u32::try_from(total).map_err(|_| corrupt("label version count"))?,
            ))
        })
        .collect()
    }

    async fn mark_version_counts(
        &self,
        user: UserId,
    ) -> Result<Vec<(u64, EthAddress, String, u32)>, io::Error> {
        sqlx::query(
            "select chain_id, address, value, count(*) as total from label_mark_versions \
             where user_id = $1 group by chain_id, address, value",
        )
        .bind(user.uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            let chain_id: i64 = row.try_get("chain_id").map_err(failed)?;
            let address: Vec<u8> = row.try_get("address").map_err(failed)?;
            let total: i64 = row.try_get("total").map_err(failed)?;
            Ok((
                u64::try_from(chain_id).map_err(|_| corrupt("label version chain"))?,
                EthAddress::try_from(address).map_err(|_| corrupt("label version address"))?,
                row.try_get("value").map_err(failed)?,
                u32::try_from(total).map_err(|_| corrupt("label version count"))?,
            ))
        })
        .collect()
    }

    async fn mark_versions(
        &self,
        user: UserId,
        chain_id: u64,
        address: EthAddress,
        value: &str,
    ) -> Result<Vec<LabelMarkVersion>, io::Error> {
        sqlx::query(
            "select v.id, v.confidence, v.evidence, v.created_at, u.name as author \
             from label_mark_versions v join users u on u.id = v.user_id \
             where v.user_id = $1 and v.chain_id = $2 and v.address = $3 and v.value = $4 \
             order by v.created_at desc, v.id desc",
        )
        .bind(user.uuid())
        .bind(chain_param(chain_id)?)
        .bind(address_bytes(&address))
        .bind(value)
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            Ok(LabelMarkVersion {
                id: LabelVersionId::from_uuid(row.try_get("id").map_err(failed)?),
                confidence: row
                    .try_get::<Option<i16>, _>("confidence")
                    .map_err(failed)?
                    .map(percent)
                    .transpose()?,
                evidence: row.try_get("evidence").map_err(failed)?,
                changed_by_name: row.try_get("author").map_err(failed)?,
                created_at: row.try_get("created_at").map_err(failed)?,
            })
        })
        .collect()
    }

    async fn delete_mark_version(
        &self,
        user: UserId,
        version: LabelVersionId,
    ) -> Result<bool, io::Error> {
        let mut tx = self.begin().await?;
        let Some(removed) = sqlx::query(
            "delete from label_mark_versions where id = $1 and user_id = $2 \
             returning chain_id, address, value",
        )
        .bind(version.uuid())
        .bind(user.uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(failed)?
        else {
            return Ok(false);
        };
        let chain: i64 = removed.try_get("chain_id").map_err(failed)?;
        let address: Vec<u8> = removed.try_get("address").map_err(failed)?;
        let value: String = removed.try_get("value").map_err(failed)?;
        let latest = sqlx::query(
            "select confidence, evidence from label_mark_versions \
             where user_id = $1 and chain_id = $2 and address = $3 and value = $4 \
             order by created_at desc, id desc limit 1",
        )
        .bind(user.uuid())
        .bind(chain)
        .bind(&address)
        .bind(&value)
        .fetch_optional(&mut *tx)
        .await
        .map_err(failed)?;
        let (confidence, evidence): (Option<i16>, Option<String>) = match latest {
            Some(row) => (
                row.try_get("confidence").map_err(failed)?,
                row.try_get("evidence").map_err(failed)?,
            ),
            None => (None, None),
        };
        for statement in [
            "insert into label_marks (user_id, chain_id, address, value, confidence, evidence) \
             values ($1, $2, $3, $4, $5, $6) \
             on conflict (user_id, chain_id, address, value) do update set \
             confidence = excluded.confidence, evidence = excluded.evidence",
            "delete from label_marks \
             where user_id = $1 and chain_id = $2 and address = $3 and value = $4 \
             and not hidden and not main \
             and $5::smallint is null and $6::text is null",
        ] {
            sqlx::query(statement)
                .bind(user.uuid())
                .bind(chain)
                .bind(&address)
                .bind(&value)
                .bind(confidence)
                .bind(&evidence)
                .execute(&mut *tx)
                .await
                .map_err(failed)?;
        }
        tx.commit().await.map_err(failed)?;
        Ok(true)
    }

    async fn marks(&self, user: UserId) -> Result<Vec<LabelMark>, io::Error> {
        sqlx::query(
            "select chain_id, address, value, hidden, main, confidence, evidence \
             from label_marks where user_id = $1",
        )
        .bind(user.uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            let chain_id: i64 = row.try_get("chain_id").map_err(failed)?;
            let address: Vec<u8> = row.try_get("address").map_err(failed)?;
            Ok(LabelMark {
                chain_id: u64::try_from(chain_id).map_err(|_| corrupt("label mark chain"))?,
                address: EthAddress::try_from(address)
                    .map_err(|_| corrupt("label mark address"))?,
                value: row.try_get("value").map_err(failed)?,
                hidden: row.try_get("hidden").map_err(failed)?,
                main: row.try_get("main").map_err(failed)?,
                confidence: row
                    .try_get::<Option<i16>, _>("confidence")
                    .map_err(failed)?
                    .map(percent)
                    .transpose()?,
                evidence: row.try_get("evidence").map_err(failed)?,
            })
        })
        .collect()
    }

    async fn set_mark(&self, user: UserId, mark: &LabelMark) -> Result<(), io::Error> {
        let chain = chain_param(mark.chain_id)?;
        let address = address_bytes(&mark.address);
        let mut tx = self.begin().await?;
        let before = sqlx::query(
            "select confidence, evidence from label_marks \
             where user_id = $1 and chain_id = $2 and address = $3 and value = $4 for update",
        )
        .bind(user.uuid())
        .bind(chain)
        .bind(&address)
        .bind(&mark.value)
        .fetch_optional(&mut *tx)
        .await
        .map_err(failed)?;
        let before: (Option<i16>, Option<String>) = match before {
            Some(row) => (
                row.try_get("confidence").map_err(failed)?,
                row.try_get("evidence").map_err(failed)?,
            ),
            None => (None, None),
        };
        if before != (mark.confidence.map(i16::from), mark.evidence.clone()) {
            sqlx::query(
                "insert into label_mark_versions \
                 (id, user_id, chain_id, address, value, confidence, evidence, created_at) \
                 values ($1, $2, $3, $4, $5, $6, $7, $8)",
            )
            .bind(LabelVersionId::new().uuid())
            .bind(user.uuid())
            .bind(chain)
            .bind(&address)
            .bind(&mark.value)
            .bind(mark.confidence.map(i16::from))
            .bind(&mark.evidence)
            .bind(OffsetDateTime::now_utc())
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
        }
        if mark.main {
            for statement in [
                "update label_marks set main = false \
                 where user_id = $1 and chain_id = $2 and address = $3 and main",
                "delete from label_marks \
                 where user_id = $1 and chain_id = $2 and address = $3 \
                 and not hidden and not main and confidence is null and evidence is null",
            ] {
                sqlx::query(statement)
                    .bind(user.uuid())
                    .bind(chain)
                    .bind(&address)
                    .execute(&mut *tx)
                    .await
                    .map_err(failed)?;
            }
        }
        if mark.hidden || mark.main || mark.confidence.is_some() || mark.evidence.is_some() {
            sqlx::query(
                "insert into label_marks \
                 (user_id, chain_id, address, value, hidden, main, confidence, evidence) \
                 values ($1, $2, $3, $4, $5, $6, $7, $8) \
                 on conflict (user_id, chain_id, address, value) do update set \
                 hidden = excluded.hidden, main = excluded.main, \
                 confidence = excluded.confidence, evidence = excluded.evidence",
            )
            .bind(user.uuid())
            .bind(chain)
            .bind(&address)
            .bind(&mark.value)
            .bind(mark.hidden)
            .bind(mark.main)
            .bind(mark.confidence.map(i16::from))
            .bind(&mark.evidence)
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
        } else {
            sqlx::query(
                "delete from label_marks \
                 where user_id = $1 and chain_id = $2 and address = $3 and value = $4",
            )
            .bind(user.uuid())
            .bind(chain)
            .bind(&address)
            .bind(&mark.value)
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
        }
        tx.commit().await.map_err(failed)
    }

    async fn visible(
        &self,
        visible: &Visibility,
        chain_id: Option<u64>,
        addresses: Option<&[EthAddress]>,
    ) -> Result<Vec<UserLabel>, io::Error> {
        let chain = chain_id.map(chain_param).transpose()?;
        let addresses: Option<Vec<Vec<u8>>> =
            addresses.map(|addresses| addresses.iter().map(address_bytes).collect());
        sqlx::query(AssertSqlSafe(format!(
            "{LABEL_SELECT} where {} \
             and ($3::bigint is null or l.chain_id = $3) \
             and ($4::bytea[] is null or l.address = any($4)) \
             order by l.updated_at desc",
            seen_shared("l", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(chain)
        .bind(addresses)
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(label_of)
        .collect()
    }

    async fn label(
        &self,
        id: LabelId,
        visible: &Visibility,
    ) -> Result<Option<UserLabel>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{LABEL_SELECT} where l.id = $3 and {}",
            seen_shared("l", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .map(|row| label_of(&row))
        .transpose()
    }

    async fn team_name(&self, team: TeamId) -> Result<Option<String>, io::Error> {
        sqlx::query_scalar("select name from teams where id = $1")
            .bind(team.uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(failed)
    }

    async fn insert(&self, label: &UserLabel) -> Result<(), StoreError> {
        let columns = scope_columns(label.scope);
        let mut tx = self.begin().await?;
        sqlx::query(
            "insert into labels (id, owner_user_id, owner_team_id, canvas_id, chain_id, address, \
             value, note, source_kind, source_name, source_ref, created_by, created_at, updated_at, \
             shared_team_ids, confidence, evidence, case_id) \
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18)",
        )
        .bind(label.id.uuid())
        .bind(columns.user)
        .bind(columns.team)
        .bind(columns.canvas)
        .bind(chain_param(label.chain_id)?)
        .bind(address_bytes(&label.address))
        .bind(label.value.as_str())
        .bind(&label.note)
        .bind(label.source.kind.as_str())
        .bind(&label.source.name)
        .bind(&label.source.reference)
        .bind(label.created_by.uuid())
        .bind(label.created_at)
        .bind(label.updated_at)
        .bind(share_ids(&label.shared_with))
        .bind(i16::from(label.source.confidence))
        .bind(&label.source.evidence)
        .bind(columns.case)
        .execute(&mut *tx)
        .await
        .map_err(|error| stored(error, "this address already carries that label"))?;
        record_label_version(&mut tx, label, label.created_by).await?;
        tx.commit().await.map_err(failed)?;
        Ok(())
    }

    async fn update(
        &self,
        label: &UserLabel,
        new_version_by: Option<UserId>,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        sqlx::query(
            "update labels set value = $2, note = $3, source_kind = $4, source_name = $5, \
             source_ref = $6, updated_at = $7, shared_team_ids = $8, confidence = $9, evidence = $10 where id = $1",
        )
        .bind(label.id.uuid())
        .bind(label.value.as_str())
        .bind(&label.note)
        .bind(label.source.kind.as_str())
        .bind(&label.source.name)
        .bind(&label.source.reference)
        .bind(label.updated_at)
        .bind(share_ids(&label.shared_with))
        .bind(i16::from(label.source.confidence))
        .bind(&label.source.evidence)
        .execute(&mut *tx)
        .await
        .map_err(|error| stored(error, "this address already carries that label"))?;
        if let Some(by) = new_version_by {
            record_label_version(&mut tx, label, by).await?;
        }
        tx.commit().await.map_err(failed)?;
        Ok(())
    }

    async fn delete(&self, id: LabelId) -> Result<(), io::Error> {
        sqlx::query("delete from labels where id = $1")
            .bind(id.uuid())
            .execute(&self.pool)
            .await
            .map_err(failed)?;
        Ok(())
    }

    async fn move_scope(
        &self,
        id: LabelId,
        scope: Scope,
        at: OffsetDateTime,
    ) -> Result<(), StoreError> {
        let columns = scope_columns(scope);
        sqlx::query(
            "update labels set owner_user_id = $2, owner_team_id = $3, canvas_id = $4, \
             shared_team_ids = $5, updated_at = $6, case_id = $7 where id = $1",
        )
        .bind(id.uuid())
        .bind(columns.user)
        .bind(columns.team)
        .bind(columns.canvas)
        .bind(share_ids(&[]))
        .bind(at)
        .bind(columns.case)
        .execute(&self.pool)
        .await
        .map_err(|error| stored(error, "this address already carries that label there"))?;
        Ok(())
    }

    async fn user_names(&self, ids: &[UserId]) -> Result<Vec<(UserId, String)>, io::Error> {
        let wanted: Vec<_> = ids.iter().map(|id| id.uuid()).collect();
        sqlx::query("select id, name from users where id = any($1) order by name")
            .bind(wanted)
            .fetch_all(&self.pool)
            .await
            .map_err(failed)?
            .iter()
            .map(|row| {
                Ok((
                    UserId::from_uuid(row.try_get("id").map_err(failed)?),
                    row.try_get("name").map_err(failed)?,
                ))
            })
            .collect()
    }

    async fn versions(&self, id: LabelId) -> Result<Vec<LabelVersion>, io::Error> {
        sqlx::query(
            "select v.id, v.label_id, v.value, v.note, v.source_kind, v.source_name, v.source_ref, v.confidence, v.evidence, \
             v.changed_by, u.name as author, v.created_at \
             from label_versions v join users u on u.id = v.changed_by \
             where v.label_id = $1 order by v.created_at desc, v.id desc",
        )
        .bind(id.uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(label_version_of)
        .collect()
    }

    async fn delete_version(
        &self,
        label: LabelId,
        version: LabelVersionId,
    ) -> Result<VersionDeleted, StoreError> {
        let mut tx = self.begin().await?;
        let locked = sqlx::query("select id from labels where id = $1 for update")
            .bind(label.uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(failed)?;
        if locked.is_none() {
            return Ok(VersionDeleted::Missing);
        }
        let removed = sqlx::query("delete from label_versions where id = $1 and label_id = $2")
            .bind(version.uuid())
            .bind(label.uuid())
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
        if removed.rows_affected() == 0 {
            return Ok(VersionDeleted::Missing);
        }
        let latest = sqlx::query(
            "select value, note, source_kind, source_name, source_ref, confidence, evidence, created_at \
             from label_versions where label_id = $1 \
             order by created_at desc, id desc limit 1",
        )
        .bind(label.uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(failed)?;
        let outcome = match latest {
            None => {
                sqlx::query("delete from labels where id = $1")
                    .bind(label.uuid())
                    .execute(&mut *tx)
                    .await
                    .map_err(failed)?;
                VersionDeleted::LabelGone
            }
            Some(row) => {
                let value: String = row.try_get("value").map_err(failed)?;
                let note: String = row.try_get("note").map_err(failed)?;
                let kind: String = row.try_get("source_kind").map_err(failed)?;
                let name: String = row.try_get("source_name").map_err(failed)?;
                let reference: String = row.try_get("source_ref").map_err(failed)?;
                let at: OffsetDateTime = row.try_get("created_at").map_err(failed)?;
                let confidence: i16 = row.try_get("confidence").map_err(failed)?;
                let evidence: String = row.try_get("evidence").map_err(failed)?;
                sqlx::query(
                    "update labels set value = $2, note = $3, source_kind = $4, source_name = $5, \
                     source_ref = $6, updated_at = $7, confidence = $8, evidence = $9 where id = $1",
                )
                .bind(label.uuid())
                .bind(value)
                .bind(note)
                .bind(kind)
                .bind(name)
                .bind(reference)
                .bind(at)
                .bind(confidence)
                .bind(evidence)
                .execute(&mut *tx)
                .await
                .map_err(|error| {
                    stored(
                        error,
                        "the address already carries the label this version would restore",
                    )
                })?;
                VersionDeleted::Kept
            }
        };
        tx.commit().await.map_err(failed)?;
        Ok(outcome)
    }
}

impl PgAccounts {
    pub fn with_secrets(mut self, secrets: Option<SecretBox>) -> Self {
        self.secrets = secrets.map(Arc::new);
        self
    }

    fn url_context(id: Uuid) -> String {
        format!("rpc:{id}:url")
    }

    fn header_context(id: Uuid, name: &str) -> String {
        format!("rpc:{id}:header:{}", name.to_ascii_lowercase())
    }

    fn seal_url(&self, id: Uuid, url: &str) -> Result<(String, Option<String>), io::Error> {
        match &self.secrets {
            Some(secrets) => Ok((
                secrets.seal(url, &Self::url_context(id))?,
                Some(secrets.fingerprint(url)),
            )),
            None => Ok((url.to_owned(), None)),
        }
    }

    fn open_url(&self, id: Uuid, stored: &str) -> Result<String, io::Error> {
        if !is_sealed(stored) {
            return Ok(stored.to_owned());
        }
        self.secrets
            .as_ref()
            .ok_or_else(|| io::Error::other("RPC_SECRETS_KEY is not set"))?
            .open(stored, &Self::url_context(id))
    }

    fn seal_headers(
        &self,
        id: Uuid,
        headers: &[RpcHeader],
    ) -> Result<sqlx::types::Json<Vec<(String, String)>>, io::Error> {
        if headers.is_empty() {
            return Ok(sqlx::types::Json(Vec::new()));
        }
        let secrets = self
            .secrets
            .as_ref()
            .ok_or_else(|| io::Error::other("RPC_SECRETS_KEY is not set"))?;
        headers
            .iter()
            .map(|header| {
                Ok((
                    header.name.clone(),
                    secrets.seal(&header.value, &Self::header_context(id, &header.name))?,
                ))
            })
            .collect::<Result<Vec<_>, io::Error>>()
            .map(sqlx::types::Json)
    }

    fn open_headers(&self, id: Uuid, row: &PgRow) -> Result<Vec<RpcHeader>, io::Error> {
        let stored: sqlx::types::Json<Vec<(String, String)>> =
            row.try_get("headers").map_err(failed)?;
        if stored.0.is_empty() {
            return Ok(Vec::new());
        }
        let secrets = self
            .secrets
            .as_ref()
            .ok_or_else(|| io::Error::other("RPC_SECRETS_KEY is not set"))?;
        stored
            .0
            .into_iter()
            .map(|(name, sealed)| {
                let value = secrets.open(&sealed, &Self::header_context(id, &name))?;
                Ok(RpcHeader { name, value })
            })
            .collect()
    }

    fn rpc_node(&self, row: &PgRow) -> Result<RpcNode, io::Error> {
        let id: Uuid = row.try_get("id").map_err(failed)?;
        let stored: String = row.try_get("url").map_err(failed)?;
        Ok(RpcNode {
            id: RpcNodeId::from_uuid(id),
            user_id: UserId::from_uuid(row.try_get("user_id").map_err(failed)?),
            chain_id: chain_of(row, "chain_id")?,
            url: self.open_url(id, &stored)?,
            headers: self.open_headers(id, row)?,
            enabled: row.try_get("enabled").map_err(failed)?,
            created_at: row.try_get("created_at").map_err(failed)?,
        })
    }

    fn shared_rpc_node(&self, row: &PgRow) -> Result<SharedRpcNode, io::Error> {
        let id: Uuid = row.try_get("id").map_err(failed)?;
        let stored: String = row.try_get("url").map_err(failed)?;
        Ok(SharedRpcNode {
            id: RpcNodeId::from_uuid(id),
            chain_id: chain_of(row, "chain_id")?,
            url: self.open_url(id, &stored)?,
            headers: self.open_headers(id, row)?,
            enabled: row.try_get("enabled").map_err(failed)?,
            source: row.try_get("source").map_err(failed)?,
            created_at: row.try_get("created_at").map_err(failed)?,
        })
    }

    fn readable<T>(
        &self,
        rows: &[PgRow],
        read: impl Fn(&Self, &PgRow) -> Result<T, io::Error>,
    ) -> Vec<T> {
        rows.iter()
            .filter_map(|row| match read(self, row) {
                Ok(node) => Some(node),
                Err(error) => {
                    let id = row.try_get::<Uuid, _>("id").map(|id| id.to_string());
                    tracing::warn!(
                        "skipping the stored rpc node {}: {error}",
                        id.as_deref().unwrap_or("?")
                    );
                    None
                }
            })
            .collect()
    }

    pub async fn seal_existing(&self) -> Result<usize, io::Error> {
        let Some(secrets) = &self.secrets else {
            return Ok(0);
        };
        let mut sealed = 0;
        const TABLES: [(&str, &str, &str); 2] = [
            (
                "select id, url from rpc_nodes where url not like 'v1:%'",
                "update rpc_nodes set url = $2, url_hash = $3 where id = $1",
                "rpc_nodes",
            ),
            (
                "select id, url from shared_rpc_nodes where url not like 'v1:%'",
                "update shared_rpc_nodes set url = $2, url_hash = $3 where id = $1",
                "shared_rpc_nodes",
            ),
        ];
        for (select, update, _) in TABLES {
            let rows = sqlx::query(select)
                .fetch_all(&self.pool)
                .await
                .map_err(failed)?;
            for row in rows {
                let id: Uuid = row.try_get("id").map_err(failed)?;
                let url: String = row.try_get("url").map_err(failed)?;
                sqlx::query(update)
                    .bind(id)
                    .bind(secrets.seal(&url, &Self::url_context(id))?)
                    .bind(secrets.fingerprint(&url))
                    .execute(&self.pool)
                    .await
                    .map_err(failed)?;
                sealed += 1;
            }
        }
        Ok(sealed)
    }
}

#[async_trait::async_trait]
impl RpcNodeStore for PgAccounts {
    fn encrypts(&self) -> bool {
        self.secrets.is_some()
    }

    async fn list(&self, user: UserId, chain_id: Option<u64>) -> Result<Vec<RpcNode>, io::Error> {
        let chain = chain_id.map(chain_param).transpose()?;
        let rows = sqlx::query(
            "select id, user_id, chain_id, url, headers, enabled, created_at from rpc_nodes \
             where user_id = $1 and ($2::bigint is null or chain_id = $2) \
             order by chain_id, created_at",
        )
        .bind(user.uuid())
        .bind(chain)
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?;
        Ok(self.readable(&rows, Self::rpc_node))
    }

    async fn get(&self, id: RpcNodeId, user: UserId) -> Result<Option<RpcNode>, io::Error> {
        sqlx::query(
            "select id, user_id, chain_id, url, headers, enabled, created_at from rpc_nodes \
             where id = $1 and user_id = $2",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .as_ref()
        .map(|row| self.rpc_node(row))
        .transpose()
    }

    async fn update(&self, node: &RpcNode) -> Result<bool, StoreError> {
        let id = node.id.uuid();
        let (url, hash) = self.seal_url(id, &node.url)?;
        let updated = sqlx::query(
            "update rpc_nodes set url = $3, url_hash = $4, headers = $5, enabled = $6 \
             where id = $1 and user_id = $2",
        )
        .bind(id)
        .bind(node.user_id.uuid())
        .bind(url)
        .bind(hash)
        .bind(self.seal_headers(id, &node.headers)?)
        .bind(node.enabled)
        .execute(&self.pool)
        .await
        .map_err(|error| stored(error, "you already have this node on that chain"))?;
        Ok(updated.rows_affected() > 0)
    }

    async fn insert(&self, node: &RpcNode) -> Result<(), StoreError> {
        let id = node.id.uuid();
        let (url, hash) = self.seal_url(id, &node.url)?;
        sqlx::query(
            "insert into rpc_nodes (id, user_id, chain_id, url, url_hash, headers, enabled, created_at) \
             values ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(id)
        .bind(node.user_id.uuid())
        .bind(chain_param(node.chain_id)?)
        .bind(url)
        .bind(hash)
        .bind(self.seal_headers(id, &node.headers)?)
        .bind(node.enabled)
        .bind(node.created_at)
        .execute(&self.pool)
        .await
        .map_err(|error| stored(error, "you already have this node on that chain"))?;
        Ok(())
    }

    async fn delete(&self, id: RpcNodeId, user: UserId) -> Result<bool, io::Error> {
        let deleted = sqlx::query("delete from rpc_nodes where id = $1 and user_id = $2")
            .bind(id.uuid())
            .bind(user.uuid())
            .execute(&self.pool)
            .await
            .map_err(failed)?;
        Ok(deleted.rows_affected() > 0)
    }
}

#[async_trait::async_trait]
impl SharedRpcStore for PgAccounts {
    fn encrypts(&self) -> bool {
        self.secrets.is_some()
    }

    async fn list(&self, chain_id: Option<u64>) -> Result<Vec<SharedRpcNode>, io::Error> {
        let chain = chain_id.map(chain_param).transpose()?;
        let rows = sqlx::query(
            "select id, chain_id, url, headers, enabled, source, created_at from shared_rpc_nodes \
             where ($1::bigint is null or chain_id = $1) order by chain_id, created_at, id",
        )
        .bind(chain)
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?;
        Ok(self.readable(&rows, Self::shared_rpc_node))
    }

    async fn get(&self, id: RpcNodeId) -> Result<Option<SharedRpcNode>, io::Error> {
        sqlx::query(
            "select id, chain_id, url, headers, enabled, source, created_at from shared_rpc_nodes \
             where id = $1",
        )
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .as_ref()
        .map(|row| self.shared_rpc_node(row))
        .transpose()
    }

    async fn insert(&self, node: &SharedRpcNode) -> Result<(), StoreError> {
        let id = node.id.uuid();
        let (url, hash) = self.seal_url(id, &node.url)?;
        sqlx::query(
            "insert into shared_rpc_nodes \
             (id, chain_id, url, url_hash, headers, enabled, source, created_at) \
             values ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(id)
        .bind(chain_param(node.chain_id)?)
        .bind(url)
        .bind(hash)
        .bind(self.seal_headers(id, &node.headers)?)
        .bind(node.enabled)
        .bind(&node.source)
        .bind(node.created_at)
        .execute(&self.pool)
        .await
        .map_err(|error| stored(error, "the pool already has this node on that chain"))?;
        Ok(())
    }

    async fn update(&self, node: &SharedRpcNode) -> Result<bool, StoreError> {
        let id = node.id.uuid();
        let (url, hash) = self.seal_url(id, &node.url)?;
        let updated = sqlx::query(
            "update shared_rpc_nodes set url = $2, url_hash = $3, headers = $4, enabled = $5 \
             where id = $1",
        )
        .bind(id)
        .bind(url)
        .bind(hash)
        .bind(self.seal_headers(id, &node.headers)?)
        .bind(node.enabled)
        .execute(&self.pool)
        .await
        .map_err(|error| stored(error, "the pool already has this node on that chain"))?;
        Ok(updated.rows_affected() > 0)
    }

    async fn discovered(&self) -> Result<Vec<u64>, io::Error> {
        sqlx::query("select chain_id from rpc_discovered")
            .fetch_all(&self.pool)
            .await
            .map_err(failed)?
            .iter()
            .map(|row| chain_of(row, "chain_id"))
            .collect()
    }

    async fn mark_discovered(&self, chain_id: u64) -> Result<(), io::Error> {
        sqlx::query(
            "insert into rpc_discovered (chain_id, discovered_at) values ($1, now()) \
             on conflict (chain_id) do nothing",
        )
        .bind(chain_param(chain_id)?)
        .execute(&self.pool)
        .await
        .map_err(failed)?;
        Ok(())
    }

    async fn delete(&self, id: RpcNodeId) -> Result<Option<u64>, io::Error> {
        let row = sqlx::query("delete from shared_rpc_nodes where id = $1 returning chain_id")
            .bind(id.uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(failed)?;
        row.as_ref()
            .map(|row| chain_of(row, "chain_id"))
            .transpose()
    }
}

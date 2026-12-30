use std::io;

use application::{
    account::{
        LabelMark, LabelMarkVersion, LabelSource, LabelStore, LabelVersion, StoreError, UserLabel,
        VersionDeleted,
    },
    registry::Visibility,
};
use domain::{
    account::{LabelId, LabelValue, LabelVersionId, TeamId, UserId},
    eth::{EthAddress, SourceKind},
    registry::Scope,
};
use sqlx::{AssertSqlSafe, Postgres, Transaction, postgres::PgRow};
use time::OffsetDateTime;

use crate::{
    account::PgAccounts,
    pg::{
        QueryExt, ResultExt, RowExt, address_bytes, chain_of, chain_param, corrupt,
        scope::{
            scope_columns, scope_of, seen_shared, share_ids, shared_teams, viewer_teams,
            viewer_user,
        },
    },
};

const LABEL_SELECT: &str = "select l.id, l.owner_user_id, l.owner_team_id, l.canvas_id, l.case_id, l.chain_id, \
     l.address, l.value, l.note, l.source_kind, l.source_name, l.source_ref, l.confidence, l.evidence, l.created_by, l.created_at, l.updated_at, t.name as team_name, \
     coalesce((select json_agg(json_build_object('id', s.id, 'name', s.name) order by lower(s.name)) \
     from teams s where s.id = any(l.shared_team_ids)), '[]'::json) as shared_teams \
     from labels l \
     left join teams t on t.id = l.owner_team_id";

fn label_of(row: &PgRow) -> Result<UserLabel, io::Error> {
    let address: Vec<u8> = row.got("address")?;
    let value: String = row.got("value")?;
    Ok(UserLabel {
        id: LabelId::from_uuid(row.got("id")?),
        scope: scope_of(row)?,
        team_name: row.got("team_name")?,
        shared_with: shared_teams(row)?,
        chain_id: chain_of(row, "chain_id")?,
        address: EthAddress::try_from(address).map_err(|_| corrupt("label address"))?,
        value: LabelValue::parse(&value).map_err(|_| corrupt("label"))?,
        note: row.got("note")?,
        source: source_of(row)?,
        created_by: UserId::from_uuid(row.got("created_by")?),
        created_at: row.got("created_at")?,
        updated_at: row.got("updated_at")?,
    })
}

fn percent(stored: i16) -> Result<u8, io::Error> {
    u8::try_from(stored).map_err(|_| corrupt("label confidence"))
}

fn source_of(row: &PgRow) -> Result<LabelSource, io::Error> {
    let kind: String = row.got("source_kind")?;
    Ok(LabelSource {
        kind: SourceKind::parse(&kind).ok_or_else(|| corrupt("label source kind"))?,
        name: row.got("source_name")?,
        reference: row.got("source_ref")?,
        confidence: percent(row.got("confidence")?)?,
        evidence: row.got("evidence")?,
    })
}

fn label_version_of(row: &PgRow) -> Result<LabelVersion, io::Error> {
    let value: String = row.got("value")?;
    Ok(LabelVersion {
        id: LabelVersionId::from_uuid(row.got("id")?),
        label: LabelId::from_uuid(row.got("label_id")?),
        value: LabelValue::parse(&value).map_err(|_| corrupt("label version"))?,
        note: row.got("note")?,
        source: source_of(row)?,
        changed_by: UserId::from_uuid(row.got("changed_by")?),
        changed_by_name: row.got("author")?,
        created_at: row.got("created_at")?,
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
    .run(&mut **tx)
    .await?;
    Ok(())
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
        .fetch_rows(&self.pool, |row| {
            let total: i64 = row.got("total")?;
            Ok((
                LabelId::from_uuid(row.got("label_id")?),
                u32::try_from(total).map_err(|_| corrupt("label version count"))?,
            ))
        })
        .await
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
        .fetch_rows(&self.pool, |row| {
            let chain_id: i64 = row.got("chain_id")?;
            let address: Vec<u8> = row.got("address")?;
            let total: i64 = row.got("total")?;
            Ok((
                u64::try_from(chain_id).map_err(|_| corrupt("label version chain"))?,
                EthAddress::try_from(address).map_err(|_| corrupt("label version address"))?,
                row.got("value")?,
                u32::try_from(total).map_err(|_| corrupt("label version count"))?,
            ))
        })
        .await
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
        .fetch_rows(&self.pool, |row| {
            Ok(LabelMarkVersion {
                id: LabelVersionId::from_uuid(row.got("id")?),
                confidence: row
                    .got::<Option<i16>>("confidence")?
                    .map(percent)
                    .transpose()?,
                evidence: row.got("evidence")?,
                changed_by_name: row.got("author")?,
                created_at: row.got("created_at")?,
            })
        })
        .await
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
        .pg()?
        else {
            return Ok(false);
        };
        let chain: i64 = removed.got("chain_id")?;
        let address: Vec<u8> = removed.got("address")?;
        let value: String = removed.got("value")?;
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
        .pg()?;
        let (confidence, evidence): (Option<i16>, Option<String>) = match latest {
            Some(row) => (row.got("confidence")?, row.got("evidence")?),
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
                .run(&mut *tx)
                .await?;
        }
        tx.commit().await.pg()?;
        Ok(true)
    }

    async fn marks(&self, user: UserId) -> Result<Vec<LabelMark>, io::Error> {
        sqlx::query(
            "select chain_id, address, value, hidden, main, confidence, evidence \
             from label_marks where user_id = $1",
        )
        .bind(user.uuid())
        .fetch_rows(&self.pool, |row| {
            let chain_id: i64 = row.got("chain_id")?;
            let address: Vec<u8> = row.got("address")?;
            Ok(LabelMark {
                chain_id: u64::try_from(chain_id).map_err(|_| corrupt("label mark chain"))?,
                address: EthAddress::try_from(address)
                    .map_err(|_| corrupt("label mark address"))?,
                value: row.got("value")?,
                hidden: row.got("hidden")?,
                main: row.got("main")?,
                confidence: row
                    .got::<Option<i16>>("confidence")?
                    .map(percent)
                    .transpose()?,
                evidence: row.got("evidence")?,
            })
        })
        .await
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
        .pg()?;
        let before: (Option<i16>, Option<String>) = match before {
            Some(row) => (row.got("confidence")?, row.got("evidence")?),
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
            .run(&mut *tx)
            .await?;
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
                    .run(&mut *tx)
                    .await?;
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
            .run(&mut *tx)
            .await?;
        } else {
            sqlx::query(
                "delete from label_marks \
                 where user_id = $1 and chain_id = $2 and address = $3 and value = $4",
            )
            .bind(user.uuid())
            .bind(chain)
            .bind(&address)
            .bind(&mark.value)
            .run(&mut *tx)
            .await?;
        }
        tx.commit().await.pg()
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
        .fetch_rows(&self.pool, label_of)
        .await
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
        .fetch_row(&self.pool, label_of)
        .await
    }

    async fn team_name(&self, team: TeamId) -> Result<Option<String>, io::Error> {
        sqlx::query_scalar("select name from teams where id = $1")
            .bind(team.uuid())
            .fetch_optional(&self.pool)
            .await
            .pg()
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
        .run_unique(&mut *tx, "this address already carries that label")
        .await?;
        record_label_version(&mut tx, label, label.created_by).await?;
        tx.commit().await.pg()?;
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
        .run_unique(&mut *tx, "this address already carries that label")
        .await?;
        if let Some(by) = new_version_by {
            record_label_version(&mut tx, label, by).await?;
        }
        tx.commit().await.pg()?;
        Ok(())
    }

    async fn delete(&self, id: LabelId) -> Result<(), io::Error> {
        sqlx::query("delete from labels where id = $1")
            .bind(id.uuid())
            .run(&self.pool)
            .await?;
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
        .run_unique(&self.pool, "this address already carries that label there")
        .await?;
        Ok(())
    }

    async fn user_names(&self, ids: &[UserId]) -> Result<Vec<(UserId, String)>, io::Error> {
        let wanted: Vec<_> = ids.iter().map(|id| id.uuid()).collect();
        sqlx::query("select id, name from users where id = any($1) order by name")
            .bind(wanted)
            .fetch_rows(&self.pool, |row| {
                Ok((UserId::from_uuid(row.got("id")?), row.got("name")?))
            })
            .await
    }

    async fn versions(&self, id: LabelId) -> Result<Vec<LabelVersion>, io::Error> {
        sqlx::query(
            "select v.id, v.label_id, v.value, v.note, v.source_kind, v.source_name, v.source_ref, v.confidence, v.evidence, \
             v.changed_by, u.name as author, v.created_at \
             from label_versions v join users u on u.id = v.changed_by \
             where v.label_id = $1 order by v.created_at desc, v.id desc",
        )
        .bind(id.uuid())
        .fetch_rows(&self.pool, label_version_of)
        .await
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
            .pg()?;
        if locked.is_none() {
            return Ok(VersionDeleted::Missing);
        }
        let removed = sqlx::query("delete from label_versions where id = $1 and label_id = $2")
            .bind(version.uuid())
            .bind(label.uuid())
            .run(&mut *tx)
            .await?;
        if removed == 0 {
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
        .pg()?;
        let outcome = match latest {
            None => {
                sqlx::query("delete from labels where id = $1")
                    .bind(label.uuid())
                    .run(&mut *tx)
                    .await?;
                VersionDeleted::LabelGone
            }
            Some(row) => {
                let value: String = row.got("value")?;
                let note: String = row.got("note")?;
                let kind: String = row.got("source_kind")?;
                let name: String = row.got("source_name")?;
                let reference: String = row.got("source_ref")?;
                let at: OffsetDateTime = row.got("created_at")?;
                let confidence: i16 = row.got("confidence")?;
                let evidence: String = row.got("evidence")?;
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
                .run_unique(&mut *tx, "the address already carries the label this version would restore")
                .await?;
                VersionDeleted::Kept
            }
        };
        tx.commit().await.pg()?;
        Ok(outcome)
    }
}

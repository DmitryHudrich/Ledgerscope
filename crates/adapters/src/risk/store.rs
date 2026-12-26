use std::{io, str::FromStr};

use alloy_primitives::{TxHash, U256};
use application::{
    account::StoreError,
    eth::rules::RuleSet,
    registry::Visibility,
    risk::{
        DueWatch, FeedState, FreezeEvent, Listing, ListingStore, RuleSetStore, Snapshot,
        StoredRuleSet, Watch, WatchEvent, WatchKind, WatchPlace, WatchStore,
    },
};
use domain::{
    account::{CaseId, Owner, UserId},
    eth::{EthAddress, SourceKind, TagSource},
    registry::{RuleSetId, WatchEventId, WatchId},
};
use sqlx::{AssertSqlSafe, PgPool, Row, postgres::PgRow, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::account::postgres::{
    address_bytes, chain_of, chain_param, corrupt, failed, owner_columns, owner_of, stored,
};

#[derive(Clone)]
pub struct PgRisk {
    pool: PgPool,
}

impl PgRisk {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn got<'r, T>(row: &'r PgRow, column: &str) -> Result<T, io::Error>
where
    T: sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>,
{
    row.try_get(column).map_err(failed)
}

type Postgres = sqlx::Postgres;

fn address_from(raw: &[u8]) -> Result<EthAddress, io::Error> {
    <[u8; 20]>::try_from(raw)
        .map(EthAddress::from)
        .map_err(|_| corrupt("address"))
}

fn listing_of(row: &PgRow) -> Result<Listing, io::Error> {
    Ok(Listing {
        list: got(row, "list")?,
        chain_id: chain_of(row, "chain_id")?,
        address: address_from(&got::<Vec<u8>>(row, "address")?)?,
        name: got(row, "name")?,
        evidence: got(row, "evidence")?,
        since: got(row, "since")?,
        until: got(row, "until")?,
        first_seen: got(row, "first_seen")?,
    })
}

#[async_trait::async_trait]
impl ListingStore for PgRisk {
    async fn listed(
        &self,
        chains: &[u64],
        addresses: &[EthAddress],
    ) -> Result<Vec<Listing>, io::Error> {
        if addresses.is_empty() {
            return Ok(Vec::new());
        }
        let chains = chains
            .iter()
            .map(|chain| chain_param(*chain))
            .collect::<Result<Vec<i64>, _>>()?;
        let addresses: Vec<Vec<u8>> = addresses.iter().map(address_bytes).collect();
        sqlx::query(
            "select list, chain_id, address, name, evidence, since, until, first_seen \
             from risk_listings where address = any($1) and chain_id = any($2) \
             order by list, first_seen",
        )
        .bind(addresses)
        .bind(chains)
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(listing_of)
        .collect()
    }

    async fn open_count(&self, list: &str) -> Result<u64, io::Error> {
        let count: i64 = sqlx::query_scalar(
            "select count(*) from risk_listings where list = $1 and until is null",
        )
        .bind(list)
        .fetch_one(&self.pool)
        .await
        .map_err(failed)?;
        Ok(u64::try_from(count).unwrap_or_default())
    }

    async fn replace(
        &self,
        list: &str,
        snapshot: &Snapshot,
        now: OffsetDateTime,
    ) -> Result<(), io::Error> {
        let mut ids = Vec::with_capacity(snapshot.listings.len());
        let mut chains = Vec::with_capacity(ids.capacity());
        let mut addresses = Vec::with_capacity(ids.capacity());
        let mut names = Vec::with_capacity(ids.capacity());
        let mut evidence = Vec::with_capacity(ids.capacity());
        for listing in &snapshot.listings {
            ids.push(Uuid::now_v7());
            chains.push(chain_param(listing.chain_id)?);
            addresses.push(address_bytes(&listing.address));
            names.push(listing.name.clone());
            evidence.push(listing.evidence.clone());
        }
        let mut tx = self.pool.begin().await.map_err(failed)?;
        sqlx::query(
            "insert into risk_listings \
             (id, list, chain_id, address, name, evidence, first_seen, last_seen) \
             select t.id, $1, t.chain_id, t.address, t.name, t.evidence, $7, $7 \
             from unnest($2::uuid[], $3::bigint[], $4::bytea[], $5::text[], $6::text[]) \
             as t (id, chain_id, address, name, evidence) \
             on conflict (list, chain_id, address) where until is null \
             do update set name = excluded.name, evidence = excluded.evidence, \
             last_seen = excluded.last_seen",
        )
        .bind(list)
        .bind(ids)
        .bind(chains)
        .bind(addresses)
        .bind(names)
        .bind(evidence)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(failed)?;
        sqlx::query(
            "update risk_listings set until = $2 \
             where list = $1 and until is null and last_seen < $2",
        )
        .bind(list)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(failed)?;
        sqlx::query(
            "insert into risk_feeds (name, edition, entries, refreshed_at) \
             values ($1, $2, $3, $4) on conflict (name) do update \
             set edition = excluded.edition, entries = excluded.entries, \
             refreshed_at = excluded.refreshed_at, error = null",
        )
        .bind(list)
        .bind(&snapshot.edition)
        .bind(i64::try_from(snapshot.listings.len()).unwrap_or(i64::MAX))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(failed)?;
        tx.commit().await.map_err(failed)
    }

    async fn apply(
        &self,
        feed: &str,
        events: &[FreezeEvent],
        cursor: &str,
        now: OffsetDateTime,
    ) -> Result<(), io::Error> {
        let mut tx = self.pool.begin().await.map_err(failed)?;
        let mut added = 0i64;
        for event in events {
            let chain = chain_param(event.chain_id)?;
            let address = address_bytes(&event.address);
            if event.frozen {
                let done = sqlx::query(
                    "insert into risk_listings \
                     (id, list, chain_id, address, name, evidence, since, first_seen, last_seen) \
                     select $1, $2, $3, $4, $5, $6, $7, $8, $8 \
                     where not exists (select 1 from risk_listings \
                     where list = $2 and chain_id = $3 and address = $4 \
                     and (until is null or since = $7)) on conflict do nothing",
                )
                .bind(Uuid::now_v7())
                .bind(&event.list)
                .bind(chain)
                .bind(address)
                .bind(&event.name)
                .bind(&event.evidence)
                .bind(event.at)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(failed)?;
                added += i64::try_from(done.rows_affected()).unwrap_or_default();
            } else {
                sqlx::query(
                    "update risk_listings set until = $4 where list = $1 and chain_id = $2 \
                     and address = $3 and until is null and since <= $4",
                )
                .bind(&event.list)
                .bind(chain)
                .bind(address)
                .bind(event.at)
                .execute(&mut *tx)
                .await
                .map_err(failed)?;
            }
        }
        sqlx::query(
            "insert into risk_feeds (name, cursor, entries, refreshed_at) \
             values ($1, $2, $3, $4) on conflict (name) do update \
             set cursor = excluded.cursor, entries = risk_feeds.entries + excluded.entries, \
             refreshed_at = excluded.refreshed_at, error = null",
        )
        .bind(feed)
        .bind(cursor)
        .bind(added)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(failed)?;
        tx.commit().await.map_err(failed)
    }

    async fn feeds(&self) -> Result<Vec<FeedState>, io::Error> {
        sqlx::query(
            "select name, cursor, edition, entries, refreshed_at, error \
             from risk_feeds order by name",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            Ok(FeedState {
                name: got(row, "name")?,
                cursor: got(row, "cursor")?,
                edition: got(row, "edition")?,
                entries: u64::try_from(got::<i64>(row, "entries")?).unwrap_or_default(),
                refreshed_at: got(row, "refreshed_at")?,
                error: got(row, "error")?,
            })
        })
        .collect()
    }

    async fn failed(&self, feed: &str, error: &str) -> Result<(), io::Error> {
        sqlx::query(
            "insert into risk_feeds (name, error) values ($1, $2) \
             on conflict (name) do update set error = excluded.error",
        )
        .bind(feed)
        .bind(error)
        .execute(&self.pool)
        .await
        .map_err(failed)?;
        Ok(())
    }
}

fn rule_set_of(row: &PgRow) -> Result<StoredRuleSet, io::Error> {
    let Json(rules) = got(row, "rules")?;
    Ok(StoredRuleSet {
        id: RuleSetId::from_uuid(got(row, "id")?),
        owner: owner_of(row)?,
        set: RuleSet {
            name: got(row, "name")?,
            version: u32::try_from(got::<i32>(row, "version")?)
                .map_err(|_| corrupt("rule set version"))?,
            rules,
        },
        created_by: UserId::from_uuid(got(row, "created_by")?),
        created_at: got(row, "created_at")?,
    })
}

fn teams_of(visible: &Visibility) -> Vec<Uuid> {
    visible.teams.iter().map(|team| team.uuid()).collect()
}

#[async_trait::async_trait]
impl RuleSetStore for PgRisk {
    async fn latest(&self, visible: &Visibility) -> Result<Vec<StoredRuleSet>, io::Error> {
        sqlx::query(
            "select distinct on (coalesce(owner_team_id, owner_user_id), name) * \
             from risk_rule_sets where owner_user_id = $1 or owner_team_id = any($2) \
             order by coalesce(owner_team_id, owner_user_id), name, version desc",
        )
        .bind(visible.user.map(|user| user.uuid()))
        .bind(teams_of(visible))
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(rule_set_of)
        .collect()
    }

    async fn rule_set(
        &self,
        visible: &Visibility,
        id: RuleSetId,
    ) -> Result<Option<StoredRuleSet>, io::Error> {
        sqlx::query(
            "select * from risk_rule_sets where id = $3 \
             and (owner_user_id = $1 or owner_team_id = any($2))",
        )
        .bind(visible.user.map(|user| user.uuid()))
        .bind(teams_of(visible))
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .as_ref()
        .map(rule_set_of)
        .transpose()
    }

    async fn version(&self, owner: Owner, name: &str) -> Result<u32, io::Error> {
        let (user, team) = owner_columns(owner);
        let version: Option<i32> = sqlx::query_scalar(
            "select max(version) from risk_rule_sets \
             where coalesce(owner_team_id, owner_user_id) = $1 and name = $2",
        )
        .bind(team.or(user))
        .bind(name)
        .fetch_one(&self.pool)
        .await
        .map_err(failed)?;
        Ok(version
            .and_then(|version| u32::try_from(version).ok())
            .unwrap_or_default())
    }

    async fn insert(&self, set: &StoredRuleSet) -> Result<(), StoreError> {
        let (user, team) = owner_columns(set.owner);
        let version = i32::try_from(set.set.version).map_err(|_| corrupt("rule set version"))?;
        sqlx::query(
            "insert into risk_rule_sets \
             (id, owner_user_id, owner_team_id, name, version, rules, created_by, created_at) \
             values ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(set.id.uuid())
        .bind(user)
        .bind(team)
        .bind(&set.set.name)
        .bind(version)
        .bind(Json(&set.set.rules))
        .bind(set.created_by.uuid())
        .bind(set.created_at)
        .execute(&self.pool)
        .await
        .map_err(|error| stored(error, "somebody just saved this rule set, try again"))?;
        Ok(())
    }
}

const WATCH_COLUMNS: &str = "w.id, w.owner_user_id, w.case_id, w.chain_id, w.address, w.note, \
     w.created_by, w.created_at, w.checked_at, w.error, w.seen_until";

fn watch_of(row: &PgRow) -> Result<Watch, io::Error> {
    let user: Option<Uuid> = got(row, "owner_user_id")?;
    let case: Option<Uuid> = got(row, "case_id")?;
    Ok(Watch {
        id: WatchId::from_uuid(got(row, "id")?),
        place: match (user, case) {
            (Some(user), None) => WatchPlace::User(UserId::from_uuid(user)),
            (None, Some(case)) => WatchPlace::Case(CaseId::from_uuid(case)),
            _ => return Err(corrupt("watch owner")),
        },
        chain_id: chain_of(row, "chain_id")?,
        address: address_from(&got::<Vec<u8>>(row, "address")?)?,
        note: got(row, "note")?,
        created_by: UserId::from_uuid(got(row, "created_by")?),
        created_at: got(row, "created_at")?,
        checked_at: got(row, "checked_at")?,
        error: got(row, "error")?,
    })
}

fn place_columns(place: WatchPlace) -> (Option<Uuid>, Option<Uuid>) {
    match place {
        WatchPlace::User(user) => (Some(user.uuid()), None),
        WatchPlace::Case(case) => (None, Some(case.uuid())),
    }
}

fn event_of(row: &PgRow) -> Result<WatchEvent, io::Error> {
    let kind: String = got(row, "kind")?;
    let source: String = got(row, "source_kind")?;
    let amount: String = got(row, "amount")?;
    Ok(WatchEvent {
        id: WatchEventId::from_uuid(got(row, "id")?),
        watch: WatchId::from_uuid(got(row, "watch_id")?),
        fingerprint: got(row, "fingerprint")?,
        kind: WatchKind::parse(&kind).ok_or_else(|| corrupt("watch event"))?,
        tx_hash: got::<Option<Vec<u8>>>(row, "tx_hash")?
            .map(|raw| TxHash::try_from(raw.as_slice()).map_err(|_| corrupt("transaction hash")))
            .transpose()?,
        counterparty: got::<Option<Vec<u8>>>(row, "counterparty")?
            .map(|raw| address_from(&raw))
            .transpose()?,
        amount: (!amount.is_empty())
            .then(|| U256::from_str(&amount).map_err(|_| corrupt("amount")))
            .transpose()?,
        symbol: got(row, "symbol")?,
        decimals: got::<Option<i16>>(row, "decimals")?
            .map(|decimals| u8::try_from(decimals).map_err(|_| corrupt("decimals")))
            .transpose()?,
        category: got(row, "category")?,
        note: got(row, "note")?,
        source: TagSource::new(
            SourceKind::parse(&source).ok_or_else(|| corrupt("source"))?,
            got::<String>(row, "source_name")?,
            1,
        ),
        at: got(row, "happened_at")?,
    })
}

#[async_trait::async_trait]
impl WatchStore for PgRisk {
    async fn watches(&self, place: WatchPlace) -> Result<Vec<Watch>, io::Error> {
        let (user, case) = place_columns(place);
        sqlx::query(AssertSqlSafe(format!(
            "select {WATCH_COLUMNS} from address_watches w \
             where w.owner_user_id = $1 or w.case_id = $2 order by w.created_at desc, w.id"
        )))
        .bind(user)
        .bind(case)
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(watch_of)
        .collect()
    }

    async fn watch(&self, id: WatchId) -> Result<Option<Watch>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {WATCH_COLUMNS} from address_watches w where w.id = $1"
        )))
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .as_ref()
        .map(watch_of)
        .transpose()
    }

    async fn add(&self, watches: &[Watch]) -> Result<usize, StoreError> {
        let mut tx = self.pool.begin().await.map_err(failed)?;
        let mut added = 0;
        for watch in watches {
            let (user, case) = place_columns(watch.place);
            let done = sqlx::query(
                "insert into address_watches (id, owner_user_id, case_id, chain_id, address, \
                 note, created_by, created_at, seen_until) \
                 values ($1, $2, $3, $4, $5, $6, $7, $8, $8) on conflict do nothing",
            )
            .bind(watch.id.uuid())
            .bind(user)
            .bind(case)
            .bind(chain_param(watch.chain_id)?)
            .bind(address_bytes(&watch.address))
            .bind(&watch.note)
            .bind(watch.created_by.uuid())
            .bind(watch.created_at)
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
            added += usize::try_from(done.rows_affected()).unwrap_or_default();
        }
        tx.commit().await.map_err(failed)?;
        Ok(added)
    }

    async fn remove(&self, id: WatchId) -> Result<bool, io::Error> {
        let done = sqlx::query("delete from address_watches where id = $1")
            .bind(id.uuid())
            .execute(&self.pool)
            .await
            .map_err(failed)?;
        Ok(done.rows_affected() > 0)
    }

    async fn events(&self, place: WatchPlace, limit: usize) -> Result<Vec<WatchEvent>, io::Error> {
        let (user, case) = place_columns(place);
        sqlx::query(
            "select e.* from watch_events e join address_watches w on w.id = e.watch_id \
             where w.owner_user_id = $1 or w.case_id = $2 \
             order by e.happened_at desc, e.id desc limit $3",
        )
        .bind(user)
        .bind(case)
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(event_of)
        .collect()
    }

    async fn due(&self, before: OffsetDateTime, limit: usize) -> Result<Vec<DueWatch>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {WATCH_COLUMNS} from address_watches w \
             where w.checked_at is null or w.checked_at < $1 \
             order by w.checked_at nulls first, w.id limit $2"
        )))
        .bind(before)
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            Ok(DueWatch {
                watch: watch_of(row)?,
                seen_until: got(row, "seen_until")?,
            })
        })
        .collect()
    }

    async fn checked(
        &self,
        id: WatchId,
        seen_until: OffsetDateTime,
        error: Option<&str>,
        events: &[WatchEvent],
    ) -> Result<(), io::Error> {
        let mut tx = self.pool.begin().await.map_err(failed)?;
        let now = OffsetDateTime::now_utc();
        let kept = sqlx::query(
            "update address_watches set checked_at = $2, error = $3, \
             seen_until = greatest(seen_until, $4) where id = $1",
        )
        .bind(id.uuid())
        .bind(now)
        .bind(error)
        .bind(seen_until)
        .execute(&mut *tx)
        .await
        .map_err(failed)?;
        if kept.rows_affected() == 0 {
            return Ok(());
        }
        for event in events {
            sqlx::query(
                "insert into watch_events (id, watch_id, fingerprint, kind, tx_hash, \
                 counterparty, amount, symbol, decimals, category, note, source_kind, \
                 source_name, happened_at, created_at) \
                 values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15) \
                 on conflict do nothing",
            )
            .bind(event.id.uuid())
            .bind(id.uuid())
            .bind(&event.fingerprint)
            .bind(event.kind.as_str())
            .bind(event.tx_hash.map(|hash| hash.as_slice().to_vec()))
            .bind(event.counterparty.as_ref().map(address_bytes))
            .bind(
                event
                    .amount
                    .map(|amount| amount.to_string())
                    .unwrap_or_default(),
            )
            .bind(&event.symbol)
            .bind(event.decimals.map(i16::from))
            .bind(&event.category)
            .bind(&event.note)
            .bind(event.source.kind().as_str())
            .bind(event.source.name())
            .bind(event.at)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
        }
        tx.commit().await.map_err(failed)
    }
}

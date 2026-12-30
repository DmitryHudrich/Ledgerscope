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
use sqlx::{AssertSqlSafe, PgPool, postgres::PgRow, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::pg::{
    QueryExt, ResultExt, RowExt, address_bytes, chain_of, chain_param, column, corrupt,
    scope::{owner_columns, owner_of},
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

fn address_from(raw: &[u8]) -> Result<EthAddress, io::Error> {
    <[u8; 20]>::try_from(raw)
        .map(EthAddress::from)
        .map_err(|_| corrupt("address"))
}

fn listing_of(row: &PgRow) -> Result<Listing, io::Error> {
    Ok(Listing {
        list: row.got("list")?,
        chain_id: chain_of(row, "chain_id")?,
        address: address_from(&row.got::<Vec<u8>>("address")?)?,
        name: row.got("name")?,
        evidence: row.got("evidence")?,
        since: row.got("since")?,
        until: row.got("until")?,
        first_seen: row.got("first_seen")?,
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
        .fetch_rows(&self.pool, listing_of)
        .await
    }

    async fn open_count(&self, list: &str) -> Result<u64, io::Error> {
        let count: i64 = sqlx::query_scalar(
            "select count(*) from risk_listings where list = $1 and until is null",
        )
        .bind(list)
        .fetch_one(&self.pool)
        .await
        .pg()?;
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
        let mut tx = self.pool.begin().await.pg()?;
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
        .run(&mut *tx)
        .await?;
        sqlx::query(
            "update risk_listings set until = $2 \
             where list = $1 and until is null and last_seen < $2",
        )
        .bind(list)
        .bind(now)
        .run(&mut *tx)
        .await?;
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
        .run(&mut *tx)
        .await?;
        tx.commit().await.pg()
    }

    async fn apply(
        &self,
        feed: &str,
        events: &[FreezeEvent],
        cursor: &str,
        now: OffsetDateTime,
    ) -> Result<(), io::Error> {
        let mut tx = self.pool.begin().await.pg()?;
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
                .run(&mut *tx)
                .await?;
                added += i64::try_from(done).unwrap_or_default();
            } else {
                sqlx::query(
                    "update risk_listings set until = $4 where list = $1 and chain_id = $2 \
                     and address = $3 and until is null and since <= $4",
                )
                .bind(&event.list)
                .bind(chain)
                .bind(address)
                .bind(event.at)
                .run(&mut *tx)
                .await?;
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
        .run(&mut *tx)
        .await?;
        tx.commit().await.pg()
    }

    async fn feeds(&self) -> Result<Vec<FeedState>, io::Error> {
        sqlx::query(
            "select name, cursor, edition, entries, refreshed_at, error \
             from risk_feeds order by name",
        )
        .fetch_rows(&self.pool, |row| {
            Ok(FeedState {
                name: row.got("name")?,
                cursor: row.got("cursor")?,
                edition: row.got("edition")?,
                entries: u64::try_from(row.got::<i64>("entries")?).unwrap_or_default(),
                refreshed_at: row.got("refreshed_at")?,
                error: row.got("error")?,
            })
        })
        .await
    }

    async fn failed(&self, feed: &str, error: &str) -> Result<(), io::Error> {
        sqlx::query(
            "insert into risk_feeds (name, error) values ($1, $2) \
             on conflict (name) do update set error = excluded.error",
        )
        .bind(feed)
        .bind(error)
        .run(&self.pool)
        .await?;
        Ok(())
    }
}

fn rule_set_of(row: &PgRow) -> Result<StoredRuleSet, io::Error> {
    let Json(rules) = row.got("rules")?;
    Ok(StoredRuleSet {
        id: RuleSetId::from_uuid(row.got("id")?),
        owner: owner_of(row)?,
        set: RuleSet {
            name: row.got("name")?,
            version: u32::try_from(row.got::<i32>("version")?)
                .map_err(|_| corrupt("rule set version"))?,
            rules,
        },
        created_by: UserId::from_uuid(row.got("created_by")?),
        created_at: row.got("created_at")?,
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
        .fetch_rows(&self.pool, rule_set_of)
        .await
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
        .fetch_row(&self.pool, rule_set_of)
        .await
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
        .pg()?;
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
        .run_unique(&self.pool, "somebody just saved this rule set, try again")
        .await?;
        Ok(())
    }
}

const WATCH_COLUMNS: &str = "w.id, w.owner_user_id, w.case_id, w.chain_id, w.address, w.note, \
     w.created_by, w.created_at, w.checked_at, w.error, w.seen_until";

fn watch_of(row: &PgRow) -> Result<Watch, io::Error> {
    let user: Option<Uuid> = row.got("owner_user_id")?;
    let case: Option<Uuid> = row.got("case_id")?;
    Ok(Watch {
        id: WatchId::from_uuid(row.got("id")?),
        place: match (user, case) {
            (Some(user), None) => WatchPlace::User(UserId::from_uuid(user)),
            (None, Some(case)) => WatchPlace::Case(CaseId::from_uuid(case)),
            _ => return Err(corrupt("watch owner")),
        },
        chain_id: chain_of(row, "chain_id")?,
        address: address_from(&row.got::<Vec<u8>>("address")?)?,
        note: row.got("note")?,
        created_by: UserId::from_uuid(row.got("created_by")?),
        created_at: row.got("created_at")?,
        checked_at: row.got("checked_at")?,
        error: row.got("error")?,
    })
}

fn place_columns(place: WatchPlace) -> (Option<Uuid>, Option<Uuid>) {
    match place {
        WatchPlace::User(user) => (Some(user.uuid()), None),
        WatchPlace::Case(case) => (None, Some(case.uuid())),
    }
}

fn event_of(row: &PgRow) -> Result<WatchEvent, io::Error> {
    let kind: String = row.got("kind")?;
    let source: String = row.got("source_kind")?;
    let amount: String = row.got("amount")?;
    Ok(WatchEvent {
        id: WatchEventId::from_uuid(row.got("id")?),
        watch: WatchId::from_uuid(row.got("watch_id")?),
        fingerprint: row.got("fingerprint")?,
        kind: WatchKind::parse(&kind).ok_or_else(|| corrupt("watch event"))?,
        tx_hash: row
            .got::<Option<Vec<u8>>>("tx_hash")?
            .map(|raw| TxHash::try_from(raw.as_slice()).map_err(|_| corrupt("transaction hash")))
            .transpose()?,
        counterparty: row
            .got::<Option<Vec<u8>>>("counterparty")?
            .map(|raw| address_from(&raw))
            .transpose()?,
        amount: (!amount.is_empty())
            .then(|| U256::from_str(&amount).map_err(|_| corrupt("amount")))
            .transpose()?,
        symbol: row.got("symbol")?,
        decimals: row
            .got::<Option<i16>>("decimals")?
            .map(|decimals| u8::try_from(decimals).map_err(|_| corrupt("decimals")))
            .transpose()?,
        category: row.got("category")?,
        note: row.got("note")?,
        source: TagSource::new(
            SourceKind::parse(&source).ok_or_else(|| corrupt("source"))?,
            row.got::<String>("source_name")?,
            1,
        ),
        at: row.got("happened_at")?,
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
        .fetch_rows(&self.pool, watch_of)
        .await
    }

    async fn watch(&self, id: WatchId) -> Result<Option<Watch>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {WATCH_COLUMNS} from address_watches w where w.id = $1"
        )))
        .bind(id.uuid())
        .fetch_row(&self.pool, watch_of)
        .await
    }

    async fn add(&self, watches: &[Watch]) -> Result<usize, StoreError> {
        let chains = watches
            .iter()
            .map(|watch| chain_param(watch.chain_id))
            .collect::<Result<Vec<_>, _>>()?;
        let added = sqlx::query(
            "insert into address_watches (id, owner_user_id, case_id, chain_id, address, \
             note, created_by, created_at, seen_until) \
             select t.id, t.owner_user, t.case_id, t.chain_id, t.address, t.note, t.created_by, \
             t.created_at, t.created_at \
             from unnest($1::uuid[], $2::uuid[], $3::uuid[], $4::bigint[], $5::bytea[], \
             $6::text[], $7::uuid[], $8::timestamptz[]) \
             as t (id, owner_user, case_id, chain_id, address, note, created_by, created_at) \
             on conflict do nothing",
        )
        .bind(column(watches, |watch| watch.id.uuid()))
        .bind(column(watches, |watch| place_columns(watch.place).0))
        .bind(column(watches, |watch| place_columns(watch.place).1))
        .bind(chains)
        .bind(column(watches, |watch| address_bytes(&watch.address)))
        .bind(column(watches, |watch| watch.note.clone()))
        .bind(column(watches, |watch| watch.created_by.uuid()))
        .bind(column(watches, |watch| watch.created_at))
        .run(&self.pool)
        .await?;
        Ok(usize::try_from(added).unwrap_or_default())
    }

    async fn remove(&self, id: WatchId) -> Result<bool, io::Error> {
        let done = sqlx::query("delete from address_watches where id = $1")
            .bind(id.uuid())
            .run(&self.pool)
            .await?;
        Ok(done > 0)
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
        .fetch_rows(&self.pool, event_of)
        .await
    }

    async fn due(&self, before: OffsetDateTime, limit: usize) -> Result<Vec<DueWatch>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {WATCH_COLUMNS} from address_watches w \
             where w.checked_at is null or w.checked_at < $1 \
             order by w.checked_at nulls first, w.id limit $2"
        )))
        .bind(before)
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_rows(&self.pool, |row| {
            Ok(DueWatch {
                watch: watch_of(row)?,
                seen_until: row.got("seen_until")?,
            })
        })
        .await
    }

    async fn checked(
        &self,
        id: WatchId,
        seen_until: OffsetDateTime,
        error: Option<&str>,
        events: &[WatchEvent],
    ) -> Result<(), io::Error> {
        let mut tx = self.pool.begin().await.pg()?;
        let now = OffsetDateTime::now_utc();
        let kept = sqlx::query(
            "update address_watches set checked_at = $2, error = $3, \
             seen_until = greatest(seen_until, $4) where id = $1",
        )
        .bind(id.uuid())
        .bind(now)
        .bind(error)
        .bind(seen_until)
        .run(&mut *tx)
        .await?;
        if kept == 0 {
            return Ok(());
        }
        sqlx::query(
            "insert into watch_events (id, watch_id, fingerprint, kind, tx_hash, counterparty, \
             amount, symbol, decimals, category, note, source_kind, source_name, happened_at, \
             created_at) \
             select t.id, $1, t.fingerprint, t.kind, t.tx_hash, t.counterparty, t.amount, \
             t.symbol, t.decimals, t.category, t.note, t.source_kind, t.source_name, \
             t.happened_at, $2 \
             from unnest($3::uuid[], $4::text[], $5::text[], $6::bytea[], $7::bytea[], \
             $8::text[], $9::text[], $10::smallint[], $11::text[], $12::text[], $13::text[], \
             $14::text[], $15::timestamptz[]) \
             as t (id, fingerprint, kind, tx_hash, counterparty, amount, symbol, decimals, \
             category, note, source_kind, source_name, happened_at) \
             on conflict do nothing",
        )
        .bind(id.uuid())
        .bind(now)
        .bind(column(events, |event| event.id.uuid()))
        .bind(column(events, |event| event.fingerprint.clone()))
        .bind(column(events, |event| event.kind.as_str()))
        .bind(column(events, |event| {
            event.tx_hash.map(|hash| hash.as_slice().to_vec())
        }))
        .bind(column(events, |event| {
            event.counterparty.as_ref().map(address_bytes)
        }))
        .bind(column(events, |event| {
            event
                .amount
                .map(|amount| amount.to_string())
                .unwrap_or_default()
        }))
        .bind(column(events, |event| event.symbol.clone()))
        .bind(column(events, |event| event.decimals.map(i16::from)))
        .bind(column(events, |event| event.category.clone()))
        .bind(column(events, |event| event.note.clone()))
        .bind(column(events, |event| {
            event.source.kind().as_str().to_owned()
        }))
        .bind(column(events, |event| event.source.name().to_owned()))
        .bind(column(events, |event| event.at))
        .run(&mut *tx)
        .await?;
        tx.commit().await.pg()
    }
}

use std::{collections::HashSet, io, sync::Arc};

use alloy_primitives::{TxHash, U256};
use time::OffsetDateTime;

use domain::{
    account::{CanvasAccess, CaseId, UserId},
    eth::{ActivityDirection, ActivityEvent, EthAddress, SourceKind, TagSource},
    registry::{WatchEventId, WatchId},
};

use crate::{
    account::{AccountError, CaseService, StoreError},
    eth::marks::{Mark, Marks, leading},
    registry::Actor,
    risk::listings::{Listing, mark_of},
};

const MAX_WATCHES: usize = 200;
const MAX_NOTE: usize = 500;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WatchPlace {
    User(UserId),
    Case(CaseId),
}

#[derive(Clone, Debug)]
pub struct Watch {
    pub id: WatchId,
    pub place: WatchPlace,
    pub chain_id: u64,
    pub address: EthAddress,
    pub note: String,
    pub created_by: UserId,
    pub created_at: OffsetDateTime,
    pub checked_at: Option<OffsetDateTime>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct DueWatch {
    pub watch: Watch,
    pub seen_until: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct NewWatch {
    pub case: Option<CaseId>,
    pub chain_id: u64,
    pub addresses: Vec<EthAddress>,
    pub note: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WatchKind {
    MovedOut,
    MovedIn,
    ReachedService,
    Listed,
}

impl WatchKind {
    pub fn as_str(self) -> &'static str {
        match self {
            WatchKind::MovedOut => "moved_out",
            WatchKind::MovedIn => "moved_in",
            WatchKind::ReachedService => "reached_service",
            WatchKind::Listed => "listed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [
            WatchKind::MovedOut,
            WatchKind::MovedIn,
            WatchKind::ReachedService,
            WatchKind::Listed,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == value)
    }
}

#[derive(Clone, Debug)]
pub struct WatchEvent {
    pub id: WatchEventId,
    pub watch: WatchId,
    pub fingerprint: String,
    pub kind: WatchKind,
    pub tx_hash: Option<TxHash>,
    pub counterparty: Option<EthAddress>,
    pub amount: Option<U256>,
    pub symbol: String,
    pub decimals: Option<u8>,
    pub category: Option<String>,
    pub note: String,
    pub source: TagSource,
    pub at: OffsetDateTime,
}

#[async_trait::async_trait]
pub trait WatchStore: Send + Sync {
    async fn watches(&self, place: WatchPlace) -> Result<Vec<Watch>, io::Error>;

    async fn watch(&self, id: WatchId) -> Result<Option<Watch>, io::Error>;

    async fn add(&self, watches: &[Watch]) -> Result<usize, StoreError>;

    async fn remove(&self, id: WatchId) -> Result<bool, io::Error>;

    async fn events(&self, place: WatchPlace, limit: usize) -> Result<Vec<WatchEvent>, io::Error>;

    async fn due(&self, before: OffsetDateTime, limit: usize) -> Result<Vec<DueWatch>, io::Error>;

    async fn checked(
        &self,
        id: WatchId,
        seen_until: OffsetDateTime,
        error: Option<&str>,
        events: &[WatchEvent],
    ) -> Result<(), io::Error>;
}

pub struct WatchService {
    store: Arc<dyn WatchStore>,
}

impl WatchService {
    pub fn new(store: Arc<dyn WatchStore>) -> Self {
        Self { store }
    }

    async fn place(
        &self,
        cases: &CaseService,
        actor: &Actor,
        case: Option<CaseId>,
        needed: CanvasAccess,
    ) -> Result<WatchPlace, AccountError> {
        let Some(case) = case else {
            return Ok(WatchPlace::User(actor.user.id));
        };
        let found = cases.open(&actor.user, case).await?;
        if needed != CanvasAccess::View && !found.access.can_edit() {
            return Err(AccountError::forbidden("you can only view this case"));
        }
        Ok(WatchPlace::Case(case))
    }

    pub async fn list(
        &self,
        cases: &CaseService,
        actor: &Actor,
        case: Option<CaseId>,
    ) -> Result<Vec<Watch>, AccountError> {
        let place = self.place(cases, actor, case, CanvasAccess::View).await?;
        Ok(self.store.watches(place).await?)
    }

    pub async fn events(
        &self,
        cases: &CaseService,
        actor: &Actor,
        case: Option<CaseId>,
        limit: usize,
    ) -> Result<Vec<WatchEvent>, AccountError> {
        let place = self.place(cases, actor, case, CanvasAccess::View).await?;
        Ok(self.store.events(place, limit.clamp(1, 500)).await?)
    }

    pub async fn add(
        &self,
        cases: &CaseService,
        actor: &Actor,
        new: NewWatch,
    ) -> Result<usize, AccountError> {
        let place = self
            .place(cases, actor, new.case, CanvasAccess::Edit)
            .await?;
        let note = new.note.trim().to_owned();
        if note.chars().count() > MAX_NOTE {
            return Err(AccountError::invalid(format!(
                "a note takes at most {MAX_NOTE} characters"
            )));
        }
        let known: HashSet<(u64, EthAddress)> = self
            .store
            .watches(place)
            .await?
            .into_iter()
            .map(|watch| (watch.chain_id, watch.address))
            .collect();
        let mut fresh = HashSet::new();
        let now = OffsetDateTime::now_utc();
        let watches: Vec<Watch> = new
            .addresses
            .into_iter()
            .filter(|address| !known.contains(&(new.chain_id, *address)) && fresh.insert(*address))
            .map(|address| Watch {
                id: WatchId::new(),
                place,
                chain_id: new.chain_id,
                address,
                note: note.clone(),
                created_by: actor.user.id,
                created_at: now,
                checked_at: None,
                error: None,
            })
            .collect();
        if known.len().saturating_add(watches.len()) > MAX_WATCHES {
            return Err(AccountError::invalid(format!(
                "at most {MAX_WATCHES} addresses are watched in one place"
            )));
        }
        if watches.is_empty() {
            return Ok(0);
        }
        Ok(self.store.add(&watches).await?)
    }

    pub async fn remove(
        &self,
        cases: &CaseService,
        actor: &Actor,
        case: Option<CaseId>,
        id: WatchId,
    ) -> Result<(), AccountError> {
        let place = self.place(cases, actor, case, CanvasAccess::Edit).await?;
        let found = self.store.watch(id).await?;
        if found.is_none_or(|watch| watch.place != place) {
            return Err(AccountError::NotFound("watch"));
        }
        self.store.remove(id).await?;
        Ok(())
    }
}

fn moment(timestamp_ms: u64) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(timestamp_ms) * 1_000_000).ok()
}

pub fn observe(
    due: &DueWatch,
    screener: &str,
    activity: &[ActivityEvent],
    marks: &Marks,
    listings: &[Listing],
) -> Vec<WatchEvent> {
    let mut found: Vec<WatchEvent> = Vec::new();
    for event in activity {
        let Some(at) = moment(event.timestamp_ms).filter(|at| *at > due.seen_until) else {
            continue;
        };
        if event.amount.is_zero() {
            continue;
        }
        let service: Option<&Mark> = event
            .counterparty
            .and_then(|address| marks.get(&address))
            .and_then(|marks| leading(marks))
            .filter(|mark| mark.pooled());
        let kind = match event.direction {
            ActivityDirection::Out if service.is_some() => WatchKind::ReachedService,
            ActivityDirection::Out => WatchKind::MovedOut,
            ActivityDirection::In => WatchKind::MovedIn,
            ActivityDirection::Within => continue,
        };
        let token = event.token.as_ref();
        found.push(WatchEvent {
            id: WatchEventId::new(),
            watch: due.watch.id,
            fingerprint: format!(
                "{}:{}:{}:{}:{}",
                event.tx_hash,
                kind.as_str(),
                event
                    .counterparty
                    .map(|address| address.hex())
                    .unwrap_or_default(),
                token
                    .and_then(|token| token.contract)
                    .map(|address| address.hex())
                    .unwrap_or_default(),
                event.amount
            ),
            kind,
            tx_hash: Some(event.tx_hash),
            counterparty: event.counterparty,
            amount: Some(event.amount),
            symbol: token.map(|token| token.symbol.clone()).unwrap_or_default(),
            decimals: token.map(|token| token.decimals),
            category: service.map(|mark| mark.category.clone()),
            note: service
                .map(|mark| {
                    format!(
                        "{} ({}:{})",
                        mark.name,
                        mark.source.kind().as_str(),
                        mark.source.name()
                    )
                })
                .unwrap_or_default(),
            source: TagSource::new(SourceKind::Provider, screener, 1),
            at,
        });
    }
    for listing in listings {
        let listed = listing.since.unwrap_or(listing.first_seen);
        if listing.address != due.watch.address
            || listing.until.is_some()
            || listed <= due.watch.created_at
        {
            continue;
        }
        let mark = mark_of(listing);
        found.push(WatchEvent {
            id: WatchEventId::new(),
            watch: due.watch.id,
            fingerprint: format!("listed:{}:{}", mark.source.name(), listed.unix_timestamp()),
            kind: WatchKind::Listed,
            tx_hash: None,
            counterparty: None,
            amount: None,
            symbol: String::new(),
            decimals: None,
            category: Some(mark.category.clone()),
            note: mark.note.clone(),
            source: mark.source.clone(),
            at: listed,
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use domain::registry::Risk;

    use super::*;

    fn due() -> DueWatch {
        DueWatch {
            watch: Watch {
                id: WatchId::new(),
                place: WatchPlace::User(UserId::new()),
                chain_id: 1,
                address: EthAddress::from([1; 20]),
                note: String::new(),
                created_by: UserId::new(),
                created_at: OffsetDateTime::UNIX_EPOCH,
                checked_at: None,
                error: None,
            },
            seen_until: OffsetDateTime::from_unix_timestamp(100).unwrap(),
        }
    }

    fn sent(at: u64, to: u8) -> ActivityEvent {
        ActivityEvent {
            tx_hash: TxHash::repeat_byte(9),
            block: None,
            timestamp_ms: at * 1_000,
            direction: ActivityDirection::Out,
            counterparty: Some(EthAddress::from([to; 20])),
            amount: U256::from(5),
            token: None,
            action: "Transfer".to_owned(),
        }
    }

    fn mark(category: &str, since: Option<u64>) -> Mark {
        Mark {
            category: category.to_owned(),
            name: "Binance".to_owned(),
            risk: Risk::Low,
            confidence: 1.0,
            source: TagSource::new(SourceKind::Provider, "test", 1),
            note: String::new(),
            since,
            until: None,
        }
    }

    #[test]
    fn only_new_movement_is_reported_and_an_exchange_is_named() {
        let marks = Marks::from([(EthAddress::from([7; 20]), vec![mark("exchange", None)])]);
        let events = observe(
            &due(),
            "TronGrid",
            &[sent(99, 2), sent(101, 2), sent(102, 7)],
            &marks,
            &[],
        );
        let kinds: Vec<WatchKind> = events.iter().map(|event| event.kind).collect();
        assert_eq!(kinds, vec![WatchKind::MovedOut, WatchKind::ReachedService]);
        assert_eq!(events[1].category.as_deref(), Some("exchange"));
        assert_ne!(events[0].fingerprint, events[1].fingerprint);
    }

    #[test]
    fn a_fresh_freeze_of_the_watched_address_is_reported_once() {
        let at = |seconds| OffsetDateTime::from_unix_timestamp(seconds).unwrap();
        let mut due = due();
        due.watch.created_at = at(100);
        let listing = |since: Option<i64>, first_seen: i64| Listing {
            list: "usdt_blacklist".to_owned(),
            chain_id: 1,
            address: EthAddress::from([1; 20]),
            name: "Frozen".to_owned(),
            evidence: String::new(),
            since: since.map(at),
            until: None,
            first_seen: at(first_seen),
        };
        let seen = |listing| observe(&due, "x", &[], &Marks::new(), &[listing]);
        assert_eq!(seen(listing(Some(150), 160))[0].kind, WatchKind::Listed);
        assert_eq!(seen(listing(None, 160))[0].at, at(160));
        assert!(seen(listing(Some(50), 160)).is_empty());
        assert!(seen(listing(None, 60)).is_empty());
    }
}

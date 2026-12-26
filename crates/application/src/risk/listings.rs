use std::{collections::HashSet, io, sync::Arc};

use time::OffsetDateTime;

use domain::eth::{EthAddress, SourceKind, TagSource};

use crate::eth::marks::{FROZEN, Mark, Marker, Marks, SANCTIONED, default_risk};

pub const OFAC: &str = "ofac_sdn";
pub const ISSUER_LISTS: &[&str] = &["usdt_blacklist", "usdc_blacklist"];
pub const ANY_EVM: u64 = 0;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Listing {
    pub list: String,
    pub chain_id: u64,
    pub address: EthAddress,
    pub name: String,
    pub evidence: String,
    pub since: Option<OffsetDateTime>,
    pub until: Option<OffsetDateTime>,
    pub first_seen: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct NewListing {
    pub chain_id: u64,
    pub address: EthAddress,
    pub name: String,
    pub evidence: String,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub edition: String,
    pub listings: Vec<NewListing>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FreezeEvent {
    pub list: String,
    pub chain_id: u64,
    pub address: EthAddress,
    pub frozen: bool,
    pub at: OffsetDateTime,
    pub name: String,
    pub evidence: String,
}

#[derive(Clone, Debug, Default)]
pub struct FeedState {
    pub name: String,
    pub cursor: String,
    pub edition: String,
    pub entries: u64,
    pub refreshed_at: Option<OffsetDateTime>,
    pub error: Option<String>,
}

#[async_trait::async_trait]
pub trait ListingStore: Send + Sync {
    async fn listed(
        &self,
        chains: &[u64],
        addresses: &[EthAddress],
    ) -> Result<Vec<Listing>, io::Error>;

    async fn open_count(&self, list: &str) -> Result<u64, io::Error>;

    async fn replace(
        &self,
        list: &str,
        snapshot: &Snapshot,
        now: OffsetDateTime,
    ) -> Result<(), io::Error>;

    async fn apply(
        &self,
        feed: &str,
        events: &[FreezeEvent],
        cursor: &str,
        now: OffsetDateTime,
    ) -> Result<(), io::Error>;

    async fn feeds(&self) -> Result<Vec<FeedState>, io::Error>;

    async fn failed(&self, feed: &str, error: &str) -> Result<(), io::Error>;
}

#[async_trait::async_trait]
pub trait SanctionsSource: Send + Sync {
    async fn snapshot(&self) -> Result<Snapshot, io::Error>;
}

pub struct FreezePage {
    pub events: Vec<FreezeEvent>,
    pub cursor: String,
    pub more: bool,
}

#[async_trait::async_trait]
pub trait FreezeSource: Send + Sync {
    fn name(&self) -> &str;

    async fn page(&self, cursor: &str) -> Result<FreezePage, io::Error>;
}

pub async fn refresh_sanctions(
    source: &dyn SanctionsSource,
    store: &dyn ListingStore,
    now: OffsetDateTime,
) -> Result<usize, io::Error> {
    let outcome = async {
        let mut snapshot = source.snapshot().await?;
        let mut seen = HashSet::new();
        snapshot
            .listings
            .retain(|listing| seen.insert((listing.chain_id, listing.address)));
        let known = store.open_count(OFAC).await?;
        let found = snapshot.listings.len() as u64;
        if found == 0 || found.saturating_mul(2) < known {
            return Err(io::Error::other(format!(
                "the new edition holds {found} addresses against {known} known ones, keeping the old one"
            )));
        }
        store.replace(OFAC, &snapshot, now).await?;
        Ok(snapshot.listings.len())
    }
    .await;
    if let Err(error) = &outcome {
        store.failed(OFAC, &error.to_string()).await?;
    }
    outcome
}

pub async fn refresh_freezes(
    source: &dyn FreezeSource,
    store: &dyn ListingStore,
    pages: usize,
) -> Result<bool, io::Error> {
    let mut cursor = store
        .feeds()
        .await?
        .into_iter()
        .find(|feed| feed.name == source.name())
        .map(|feed| feed.cursor)
        .unwrap_or_default();
    for _ in 0..pages {
        let mut page = match source.page(&cursor).await {
            Ok(page) => page,
            Err(error) => {
                store.failed(source.name(), &error.to_string()).await?;
                return Err(error);
            }
        };
        page.events.sort_by_key(|event| event.at);
        store
            .apply(
                source.name(),
                &page.events,
                &page.cursor,
                OffsetDateTime::now_utc(),
            )
            .await?;
        if !page.more {
            return Ok(false);
        }
        cursor = page.cursor;
    }
    Ok(true)
}

pub struct ListingMarker {
    store: Arc<dyn ListingStore>,
    chains: Vec<u64>,
}

impl ListingMarker {
    pub fn new(store: Arc<dyn ListingStore>, chain_id: u64, evm: bool) -> Self {
        let mut chains = vec![chain_id];
        if evm {
            chains.push(ANY_EVM);
        }
        Self { store, chains }
    }
}

fn seconds(at: OffsetDateTime) -> Option<u64> {
    u64::try_from(at.unix_timestamp()).ok()
}

pub fn mark_of(listing: &Listing) -> Mark {
    let category = if listing.list == OFAC {
        SANCTIONED
    } else {
        FROZEN
    };
    Mark {
        category: category.to_owned(),
        name: listing.name.clone(),
        risk: default_risk(category),
        confidence: 1.0,
        source: TagSource::new(SourceKind::Provider, listing.list.clone(), 1),
        note: listing.evidence.clone(),
        since: listing.since.and_then(seconds),
        until: listing.until.and_then(seconds),
    }
}

#[async_trait::async_trait]
impl Marker for ListingMarker {
    async fn marks(&self, addresses: &[EthAddress]) -> Result<Marks, io::Error> {
        let mut marks = Marks::new();
        for listing in self.store.listed(&self.chains, addresses).await? {
            marks
                .entry(listing.address)
                .or_default()
                .push(mark_of(&listing));
        }
        Ok(marks)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct Shelf {
        known: u64,
        replaced: Mutex<usize>,
        errors: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl ListingStore for Shelf {
        async fn listed(&self, _: &[u64], _: &[EthAddress]) -> Result<Vec<Listing>, io::Error> {
            Ok(Vec::new())
        }

        async fn open_count(&self, _: &str) -> Result<u64, io::Error> {
            Ok(self.known)
        }

        async fn replace(
            &self,
            _: &str,
            snapshot: &Snapshot,
            _: OffsetDateTime,
        ) -> Result<(), io::Error> {
            *self.replaced.lock().unwrap() = snapshot.listings.len();
            Ok(())
        }

        async fn apply(
            &self,
            _: &str,
            _: &[FreezeEvent],
            _: &str,
            _: OffsetDateTime,
        ) -> Result<(), io::Error> {
            Ok(())
        }

        async fn feeds(&self) -> Result<Vec<FeedState>, io::Error> {
            Ok(Vec::new())
        }

        async fn failed(&self, _: &str, error: &str) -> Result<(), io::Error> {
            self.errors.lock().unwrap().push(error.to_owned());
            Ok(())
        }
    }

    struct Edition(Vec<u8>);

    #[async_trait::async_trait]
    impl SanctionsSource for Edition {
        async fn snapshot(&self) -> Result<Snapshot, io::Error> {
            Ok(Snapshot {
                edition: "today".to_owned(),
                listings: self
                    .0
                    .iter()
                    .map(|byte| NewListing {
                        chain_id: ANY_EVM,
                        address: EthAddress::from([*byte; 20]),
                        name: "x".to_owned(),
                        evidence: String::new(),
                    })
                    .collect(),
            })
        }
    }

    #[tokio::test]
    async fn a_shrunken_edition_does_not_lift_the_sanctions() {
        let shelf = Shelf {
            known: 10,
            ..Shelf::default()
        };
        let now = OffsetDateTime::UNIX_EPOCH;
        assert!(
            refresh_sanctions(&Edition(vec![1, 2]), &shelf, now)
                .await
                .is_err()
        );
        assert_eq!(*shelf.replaced.lock().unwrap(), 0);
        assert_eq!(shelf.errors.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn an_address_named_twice_is_kept_once() {
        let shelf = Shelf::default();
        let kept = refresh_sanctions(&Edition(vec![1, 1, 2]), &shelf, OffsetDateTime::UNIX_EPOCH)
            .await
            .unwrap();
        assert_eq!(kept, 2);
    }
}
